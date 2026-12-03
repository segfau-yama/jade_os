# 端末の入出力（C1）

QEMU のシリアル端末から入力した文字列が、PID 1 の `jade-runtime` を経て WASI 0.3 アプリの `wasi:cli/stdin` に届き、アプリの `wasi:cli/stdout` がシリアルに出ることを調べた結果。確認用アプリは `apps/line-echo`、自動テストは `INIT=runtime APP=line-echo make image && make test`（PASS）。ランタイム（`runtime/`）は変更していない。

## 1. fd 0/1/2 の接続先（ソース調査 + 実測）
| 項目 | 内容 | 根拠 |
| :-- | :-- | :-- |
| PID 1 の fd 0/1/2 | カーネルが `/dev/console` を O_RDONLY で 1 回、O_WRONLY で 2 回開いて割り当てる（`kernel/core/src/fs/mod.rs` の `init_in_first_process`） | ソース |
| `/dev/console` の実体 | 起動引数の `console=` の先頭。`console=ttyS0` なら `ttyS0`（シリアルの tty）。未指定なら `tty0` | ソース。`scripts/lib.sh` は `console=ttyS0` を渡す |
| `/dev/console` の作成 | initramfs の展開後、無ければカーネルが作る（`ensure_dev_console`） | ソース |
| 結論 | `jade-runtime` は fd を開き直さなくてよい。`inherit_stdio()` のまま動く | 実測（line-echo が PASS） |

## 2. line discipline（tty の挙動）
`kernel/core/src/device/tty/line_discipline.rs` と、実機相当の QEMU（シリアルを unix ソケットにつなぎ、バイト列を送って応答を見た）で確認した。

| 項目 | 挙動 | 根拠 |
| :-- | :-- | :-- |
| 既定のモード | canonical（ICANON）、ECHO、ISIG、ECHOE、ECHOK、ECHOCTL、ECHOKE、IEXTEN。出力は OPOST + ONLCR | ソース（`termio.rs`） |
| エコー | カーネルの line discipline がする。アプリは何もしなくてよい（アプリが書くのは `echo: ...` だけで、入力した文字はカーネルが先に返す） | 実測 |
| 入力の改行 | 端末が送る CR（`\r`）をカーネルが LF に変える（ICRNL）。アプリは LF の行を受け取る | 実測（テストは CR で送信） |
| 出力の改行 | アプリの LF は `\r\n` で出る（ONLCR） | 実測（シリアルログの `^M$`） |
| 行の渡し方 | canonical: 改行が来るまで読み手に渡さない。`read` は 1 行（改行まで）ずつ返す | ソース、実測 |
| 行編集 | Backspace（0x7f）、Ctrl-U（行の消去）はカーネルが行う。Backspace のエコーは `\x08` だけで、画面上の文字は消えない（`\b \b` ではない） | 実測 |
| Ctrl-C | ISIG によりカーネルが SIGINT を送り、未読の入力を捨て、`^C` をエコーする。`^C` 自体はアプリに届かない。PID 1 の `jade-runtime` は終了せず、続きの入力（`tial`）を受け取り続けた | 実測。SIGINT がプロセスに実際に届いたか（無視されたか）は未確認 |
| Ctrl-D | VEOF として扱い、`^D` をエコーする。空行での Ctrl-D は read の戻り値 0（EOF）になるはず。line-echo は EOF で `line-echo: eof` を出して終わる実装 | ソース。ゲスト上で EOF まで動かしたことは未確認 |
| termios の ioctl | TCGETS / TCSETS / TCSETSW / TCSETSF、TCGETS2 系、TIOCGWINSZ / TIOCSWINSZ がある（`ioctl_defs.rs`） | ソース。`isatty`（TCGETS）が成功することは実測 |
| VTIME（非 0） | 未対応（警告を出す） | ソース |
| 満杯 | 入力バッファが一杯だと文字を捨てる（EAGAIN） | ソース |

## 3. stdin が jade-runtime でどう読まれるか
| 項目 | 内容 | 根拠 |
| :-- | :-- | :-- |
| 実装 | wasmtime-wasi 51.0.0 の `cli/worker_thread_stdin.rs`。専用のスレッドを 1 つ起こし、`read(0, ...)` をブロッキングで呼ぶ。tokio の非同期 fd ではない | ソース |
| 読む契機 | ゲストが `stdin.read-via-stream` の読みを要求したとき。起動しただけでは fd 0 を消費しない | ソース |
| EOF | `read` が 0 を返すと、スレッドは終了し、以後は閉じた stdin になる（再開しない） | ソース |
| Asterinas での動作 | 動く。スレッド作成（`clone`）で `CLONE_DETACHED` と `CLONE_SYSVSEM` が未対応という警告が出るが、読みは成功する | 実測 |
| 観測した syscall（loglevel=info） | 端末判定の `ioctl`（1 回）、`clone`（読みのスレッド）、スレッド（tid=2）からの `read`、`futex`、`epoll_pwait` | 実測。hello との差分を網羅的に取ったわけではない |
| 権限 | stdin / stdout / stderr は全アプリに常に与える（現状どおり）。`Permission` と `ValidCwasm` / `ValidComponent` / `Executor` の設計は変えていない | コード |

## 4. WASI 0.3 の端末インターフェース
| 項目 | 内容 | 根拠 |
| :-- | :-- | :-- |
| 定義（0.3.2） | `terminal-input`、`terminal-output` はリソースの名前だけ（メソッドなし）。`terminal-stdin` / `terminal-stdout` / `terminal-stderr` は `get-terminal-*: func() -> option<...>` のみ。「端末か」を知らせるだけで、端末サイズ、raw モード、エコーの切り替えは標準にない | `wasmtime-wasi` の `p3/wit` |
| ホストの実装 | stdin が端末（`isatty`）なら `some(terminal-input)`、そうでなければ `none` | ソース |
| 実測 | `apps/line-echo` は起動時に `line-echo: stdin is a terminal` を出す。シリアルでは端末と判定された | 実測 |
| 未確認 | stdin が端末でないとき（パイプ）の `none` の動き（ホスト実行では未実施） | 未確認 |

## 5. テスト方式
| 項目 | 内容 |
| :-- | :-- |
| 経路 | ホスト（`scripts/serial-chat.py`）→ unix ソケット `build/serial.sock`（QEMU の chardev、`server=on,wait=on`）→ ゲストの ttyS0 → `/dev/console` → jade-runtime → line-echo |
| 手順 | 起動出力（`line-echo: stdin is a terminal`）を待つ → `hello jade` と Enter（CR）を送る → `echo: hello jade` を待つ → `quit` を送る → `line-echo: bye` を待つ → `again` を送り、`echo: again` が 3 秒間出ないことを確認する |
| 接続方式 | `wait=on`: クライアントが接続するまで QEMU はゲストを起動しない。接続前のゲスト出力（バナー）を取り逃して偽の FAIL になることがない。`wait=off` だと、接続前の出力を QEMU が捨てる |
| ログ | QEMU の chardev の `logfile` が、ゲストの出力を `build/logs/test-*-serial.log` に残す。`serial-chat.py` のエラー出力は `build/logs/test-*-chat.log`。他のテストの `build/logs/test-*.log` と同じ場所 |
| 失敗時 | `serial-chat.py` は引数のステップを最初に全件検証し、失敗したステップ（番号、種類、文字列）を標準エラーに出す。`test.sh` はそれを `*-chat.log` に残し、FAIL のときに表示する（続けて `*-serial.log` の末尾 20 行）。ソケットに接続できない（終了コード 3）間は 1 秒ごとにやり直す（接続の待ちは 1 回 2 秒まで）。QEMU が死んでいれば、次のループの `kill -0` で FAIL になる。接続後の失敗は、入力がゲストに消費済みでやり直せないので、すぐ QEMU を止めて FAIL にする |
| quit 後の終了 | アプリが本当に終了したことは、直接は確認できない（`jade-runtime` は PID 1 のため、アプリの終了後も何も出さずに待つ。`runtime/` は変更していない）。代わりに、`quit` 後に送った入力に応答しない（`echo: again` が出ない）ことを確認する。プロセスの終了そのものは未検証 |
| 他のテストへの影響 | 他のテストは今までどおり `-serial stdio`（QEMU の標準出力をログへ）。`scripts/lib.sh` の `serial_opts`（readonly）はそのままで、`scripts/test.sh` が `APP=line-echo` のときだけソケットの設定を使う。`make run` は常に `stdio` |
| 注意 | 入力は 1 回だけ送る（失敗時は QEMU を止めて待たずに失敗にする） |

## 5.1 line-echo の入力の扱い
| 項目 | 内容 |
| :-- | :-- |
| 行の処理 | 純粋関数 `feed(pending, chunk)` が、完成した行への返答と、未完成の残りを返す。可変なのは未完成の行を持つ入出力のバッファ（`session` の `pending`）だけ |
| 上限 | 改行なしの残りが 4096 バイト（`MAX_LINE`）に達したら、そこで行として切って返答する（バッファは無制限に伸びない） |
| EOF | 改行なしの残りがあれば最後の行として処理し、`line-echo: eof` を出して終わる |
| 読み取りエラー | stdin のストリームが閉じたあと、結果の future がエラーなら `line-echo: stdin read error` を出す |
| 未検証 | EOF と読み取りエラーの経路は、ゲスト上では実行していない（テストは quit の経路のみ。上限と EOF の単体テストもない） |

## 6. C2（シェル）への示唆
| 論点 | 示唆 | 根拠 |
| :-- | :-- | :-- |
| 行編集 | 当面は canonical のままでよい。Backspace、Ctrl-U、改行、エコーはカーネルがする。シェルは「1 行を読んで実行」だけで足りる | 実測 |
| raw モード | 履歴、タブ補完、カーソル移動、ANSI の色や画面制御の入力には raw モード（ICANON と ECHO を切る）が要る。WASI 0.3.2 には termios 相当がなく、アプリからは切り替えられない。必要になったら、ホスト側（jade-runtime が fd 0 に `tcsetattr`）か独自の WIT で提供する（C2 の決定事項）。カーネルは TCSETS を持つので技術的には可能 | WIT、ソース |
| Backspace の見た目 | エコーが `\x08` だけなので、シリアル端末では文字が消えて見えない。端末エミュレータによっては残る。C5（自前の画面）では描画側で `\x08` を処理する | 実測 |
| Ctrl-C | 今はカーネルが SIGINT を送るだけで、アプリを止める経路がない。シェルがアプリを子として動かすなら、ランタイムが SIGINT を受けてアプリを止める設計が要る（PID 1 の扱いと合わせて C2 で決める） | 実測 + 未確認 |
| stdin の共有 | stdin は全体で 1 つのスレッドが読む。シェルと子アプリが同時に読むと入力を奪い合う（wasmtime-wasi の注意書き）。シェルが子を起動する間は、シェルが読まない設計にする | ソース |
| EOF | Ctrl-D で EOF になると、ホスト側の stdin は再開しない。シェルは EOF で終了しない（無視する）か、ランタイムが fd 0 を開き直す必要がある | ソース、未確認 |
| 起動時の警告 | `CLONE_DETACHED` と `CLONE_SYSVSEM` の警告が出る。動作に影響はないが、C4（カーネル削減）で `clone` のフラグを確認する | 実測 |
