# C2 シェルの設計

状態: 実装済み（2026-12-03）。決定事項はユーザーの回答（2026-12-03）に基づく。設計から変えた点は §9、未確認の点は §8。

## 1. 決定事項
| 項目 | 決定 | 理由 |
| :-- | :-- | :-- |
| アプリの起動 | 独自の WIT `jade:process` を、シェル（WASI 0.3 のアプリ）が import してホストに起動を頼む | シェルは普通のアプリのままで、ホストは汎用の実行器のまま。起動の口が WIT の型として明示され、読みやすい。権限（`spawn`）を持つアプリなら、シェル以外も同じ口を使える |
| stdin の読み手 | ホストの `Console` だけが端末を読み、入力を「前面のアプリ」1 つにだけ渡す | 読み手が 1 人なので、入力の取り合いが起きない |
| Ctrl-C | カーネルの ISIG を切り、`Console` が `0x03` を受けたら前面のアプリを中断する | PID 1 へのシグナルに頼らず、決定的にテストできる（serial-chat から `\x03` を送れる） |
| 行の入力 | カーネルの canonical モード（エコー、Backspace、Ctrl-U）のまま | 履歴と補完は後回し |

WASI 0.3 に「プロセスの起動」の標準はないため（`wasi:cli` には起動の口がない）、どちらの方式でも独自の仕組みは必要。

## 2. 全体像

```mermaid
flowchart LR
    term["シリアル端末"] -->|"read(0) 1 スレッド"| console["Console（ホスト）<br/>読み手は 1 人"]
    console -->|"前面のアプリにだけ渡す"| fg{"前面"}
    fg --> shstdin["shell の stdin"]
    fg -.->|"run の間"| appstdin["子アプリの stdin"]
    console -->|"0x03 = Ctrl-C"| cancel["前面のアプリを中断"]
    sh["shell（WASI 0.3）"] -->|"jade:process/launcher.run"| launcher["Launcher（ホスト）"]
    launcher -->|"/apps/name.cwasm を検証して起動"| app["子アプリ（別の Store）"]
    sh --> out["stdout（共有）"]
    app --> out
    out --> term
```

子アプリは、同じ `jade-runtime` のプロセスの中で、別の `Store`（別のインスタンス、別の権限）として動く。OS のプロセスは増やさない。

## 3. WIT: `jade:process@0.1.0`（`wit/jade-process/`）
```wit
package jade:process@0.1.0;

interface launcher {
  /// 起動に失敗した理由。
  enum error-code {
    /// spawn の権限がない。
    denied,
    /// その名前のアプリがない。
    not-found,
    /// アプリの検証（.cwasm、p3、Kind）に失敗した。
    invalid,
    /// 呼び出し元の `run` がすでに実行中（`run` は async なので、同じアプリが並行に 2 回呼べる）。
    busy,
    /// spawn を持つアプリの入れ子が深すぎる（シェルの下に 4 段まで）。
    too-deep,
  }

  /// 子アプリの終わり方。
  variant exit-status {
    /// wasi:cli/run が ok を返した。
    success,
    /// wasi:cli/run が err を返したか、trap した。
    failure,
    /// Ctrl-C で中断された。
    interrupted,
  }

  /// 起動できるアプリの名前（/apps/*.cwasm）。
  apps: func() -> list<string>;

  /// アプリを前面で実行し、終わるまで待つ。実行中は端末の入力が子アプリに渡る。
  run: async func(name: string, args: list<string>) -> result<exit-status, error-code>;
}

world shell {
  import launcher;
  export wasi:cli/run@0.3.2;
}
```
- 並行する 2 回目の `run` は `busy`、入れ子の深さの上限（§4）を超えたら `too-deep` で拒否する。別の error-code にしたのは、アプリが原因を区別できるようにするため（`busy` は待てば直り、`too-deep` は直らない）。
- 前面での実行（`run`）だけを提供する。裏での実行（ジョブ）は後で `spawn` と `child` リソースを足して拡張できる形にしておく。
- 子アプリは Command のみ（Service は対象外）。

## 4. ホスト側の型（`docs/CODING_GUIDELINES.md` に従う）
| 型 | 責務 | 可変性 |
| :-- | :-- | :-- |
| `Console` | 端末を読む唯一のスレッドを持ち、バイト列を前面のアプリへ送る。`0x03` で中断を通知する。起動時に termios の ISIG を切り、戻すための `TerminalMode` を返す | 前面（`Foreground`、値）を入れた `Mutex` だけ。I/O の境界に閉じ込める |
| `ConsoleStdin` | 各インスタンスに渡す stdin。前面のときだけ入力を受け取る | 読み残しのバッファだけ（I/O のバッファ） |
| `AppCatalog` | `/apps/` の一覧と、名前から `ValidCwasm` と `Permission` を読む | なし（起動時に一覧を確定させる） |
| `Launcher` | `jade:process` のホスト実装。`AppCatalog` で検証し、`Executor` で子を実行し、前面を切り替え、終了か中断を `exit-status` にする | なし（`Console` と `Executor` を参照するだけ） |
| `Link`、`Spawner` | `Link` は「Launcher と、呼び出し元の入れ子の深さ」。`Spawner` はアプリごとの呼び出し口で、`spawn` が無ければ `denied`、`run` の実行中なら `busy` | `busy` の印（`AtomicBool`）だけ。`run` の future はいつでも捨てられるので、印を戻す `Drop` を持つ型で原子的に扱う |
| `Permission` | 既存。`spawn` の行を追加する | なし |

### 入れ子の深さ
- 子が `spawn` を持つと、さらに子を起動できる。無限に入れ子になるのを防ぐため、シェルを 0 として、`Link::MAX_DEPTH`（4）の深さのアプリから `run` すると `too-deep` を返す（シェルの下に 4 段まで）。`busy` ではなく別の error-code にした（WIT に `too-deep` を追加）。理由は上の WIT の節。

### 前面と termios
- 前面（`Foreground`）の各要素には一意な ID があり、アプリは自分の ID だけを外す（並行する 2 回の `run` が互いを外さない）。
- 端末が EOF になったら `Console` は「閉じた」状態になり、全ての前面を捨てる。その後に起動した子には、最初から EOF の `ConsoleStdin` を渡す（stdin を永久に待たない）。
- `Console::start` は、端末（`isatty(0)`）のときだけ termios の ISIG を切り `VEOL` を `0x03` にする。元の termios を `TerminalMode` が保持し、ドロップ（シェルの終了）で戻す。`tcgetattr` / `tcsetattr` の失敗は stderr に記録して続行する（PID 1 は panic しない）。

### epoch の時計
- epoch を進めるスレッド（`Ticker`、10 ms ごと）は、`spawn` を持つアプリを動かす経路（`Launcher` を作るとき、`Executor::with_ticker`）だけで起動する。それ以外（hello、tcp-echo、web-api など）は起動しない。
- `Engine` の `epoch_interruption` は `.cwasm` の互換性のため常に有効。時計が無い `Store` は、既定の deadline が「すでに過ぎている」ので、そのままだとゲストが即 trap する（試して確認した）。そのため時計が無いときは deadline を `u64::MAX`（届かない値）にし、時計があるときは 1 エポックごとに executor へ制御を返す。
- `Ticker` は `JoinHandle` を持ち、`is_running()` で終了が分かる（`Engine` が無くなるとスレッドが終わる）。

### 中断（Ctrl-C）の仕組み
- 子アプリが計算で止まらない場合も中断できるように、Wasmtime の epoch 割り込み（`Config::epoch_interruption`）を使う。`jade-engine` の設定に加えるので、`.cwasm` は全て作り直しになる（ビルドで自動）。
- `Console` が `0x03` を受けたら、前面のインスタンスの実行を取り消し（future を捨て、`Store` を破棄）、`run` は `interrupted` を返す。シェルには戻る。

```mermaid
sequenceDiagram
    participant T as 端末
    participant C as Console
    participant S as shell
    participant L as Launcher
    participant A as 子アプリ

    S->>L: run("line-echo", [])
    L->>L: AppCatalog で検証、Permission を読む
    L->>C: 前面 = 子アプリ
    L->>A: wasi:cli/run
    T->>C: "hello\n"
    C->>A: stdin に渡す
    A->>T: "echo: hello"
    T->>C: 0x03（Ctrl-C）
    C->>L: 中断を通知
    L->>A: 実行を取り消す（Store を破棄）
    L->>C: 前面 = shell
    L-->>S: Ok(interrupted)
    S->>T: "^C" とプロンプト
```

## 5. イメージの構成
| パス | 内容 |
| :-- | :-- |
| `/app.cwasm`、`/app.caps` | 最初に動くアプリ（シェル）。`spawn` の権限を持つ |
| `/apps/<name>.cwasm`、`/apps/<name>.caps` | シェルから起動できるアプリ（hello、line-echo など） |

## 6. シェルの最小機能
- プロンプト `jade> `、1 行を空白で分割する（引用符は後回し）。
- 組み込みコマンド: `help`、`apps`（起動できるアプリの一覧）。
- それ以外は `run(name, args)` で起動し、`failure` と `interrupted` を表示する。

## 7. テスト
- serial-chat で `apps` を送ってアプリの一覧が出ること、`line-echo` を起動して `hello` に `echo: hello` が返ること、`quit` でシェルのプロンプトに戻ること、`\x03` で子アプリが中断されてプロンプトに戻ること、計算で止まらないテスト用アプリ（`spin`）も Ctrl-C で中断できることを検査する。
- `Permission` の `spawn`、`AppCatalog` の名前の検証（`../` などを拒否）、`Console` の前面の切り替えと `0x03` の扱いは、`runtime/jade-runtime/tests/`（`permission.rs`、`catalog.rs`、`console.rs`）で単体テストする。
- 実行器の結合テスト（`tests/executor.rs`）は、Pulley でその場で作った小さなコンポーネント（無限ループ、stdin 待ち）を `run` の future ごと捨てて中断し、`Store` の破棄で panic しないこと、中断後に次の実行ができることを検査する。ticker が無くても Command が動くことも検査する。
- `ConsoleStdin`（分割読み、EOF）、`Foreground`（ID での取り外し、中断済み、閉じた状態）は `tests/console.rs`、`Spawner`（真理値表、`denied`、`busy`、`too-deep`）と `Ticker` はクレート内の単体テスト（`Launcher` が非公開のため）で検査する。
- 結合テストは `INIT=runtime APP=shell make image && make test`（`scripts/test.sh` の `check_shell`、`scripts/serial-chat.py` の `ctrl:c`）。

## 8. 未確認とリスク（実装後）
手順 0 の 4 点は全て確認できた。

| 項目 | 結果 | 根拠 |
| :-- | :-- | :-- |
| 独自の stdin | 可。`WasiCtxBuilder::stdin(impl StdinStream)` が p3 の `wasi:cli/stdin` に効く。実装するのは `StdinStream`（`async_stream` が `AsyncRead` を返す）と `IsTerminal` | ホストで実行、QEMU で実行 |
| 親の `run` の中で子の `Store` を動かす | 可。`HostWithStore::run` が `Accessor` 越しに子を `Store::run_concurrent` で実行して待てる。tokio は current_thread のまま | ホスト（Pulley）と QEMU（native） |
| epoch 割り込み | 可。`Config::epoch_interruption`、専用スレッド（`spawn` を持つアプリの経路だけ）で `Engine::increment_epoch`（10 ms）、ストアに `epoch_deadline_async_yield_and_update(1)`。計算だけの `spin` が executor に制御を返し、future を捨てて止められる | ホストと QEMU |
| ISIG を切った Ctrl-C | 可。ただし canonical モードのままだと `0x03` は改行まで `read` に届かないので、`VEOL` を `0x03` にして、`0x03` で行を確定させる（カーネルの `is_line_terminator` が `VEOL` を見る） | カーネルのソースと QEMU |

- 未確認: 実機（KVM と TCG 以外）での epoch の周期の影響、epoch 割り込みによる性能の低下の測定。
- 未確認: 子アプリの stdout の順序。シェルと子が別々に tokio の stdout を持つ。子の実行中にシェルは書かないので、テストでは崩れなかったが、保証はない。
- 中断は future を捨てることで行う。子が `wasi:cli/run` の外で開いた資源（ソケットなど）は `Store` と一緒に破棄される。子が `spawn` を持ち孫を実行中の中断（入れ子）は、単体テストでは前面の切り替えだけを確認し、実機では試していない。
- 入力を `read` が返すのは行ごと（canonical）。行の途中の Ctrl-C は、その行の入力を捨てる。シェルのプロンプトでの Ctrl-C は何もしない（カーネルの `^C` のエコーだけが出る）。
- 1 回の `read` に `\x03` とその後ろの行が入っていたら、`\x03` の後ろの行は、中断された子ではなく 1 つ下の前面（シェル）に届く（中断を通知した時点で、その子に「中断済み」の印を付ける）。

### 既知の制限
- 二重の Ctrl-C: 最初の中断で子がまだ前面から外れる前に 2 回目の `\x03` が来ると、入れ子（シェル、子 A、孫 B）では B の次に A も中断される。子 1 つだけなら、2 回目はシェルなので無視される。
- `busy` の判定は、アプリごと（`Spawner` ごと）。入れ子の子は自分の `Spawner` を持つので、親の `run` の実行中でも、子の `run` は `busy` にならない。
- 引用符、履歴、補完、リダイレクト、パイプ、裏での実行は未実装。

## 9. 設計から変えた点
| 設計 | 実装 |
| :-- | :-- |
| ISIG を切るだけ | ISIG を切り、`VEOL` を `0x03` にする（canonical モードで Ctrl-C を即座に届けるため）。元の termios は `TerminalMode` が保持して戻す。termios の設定は `libc` の `tcgetattr` と `tcsetattr`（`console.rs` の `TerminalMode` の周辺、`unsafe` はここだけ） |
| `Console` が watch チャネルで前面を切り替える | 前面のアプリの並びを値（`Foreground<T>`）にし、変更のたびに作り直して `Mutex` に入れる。入力のルーティング（`route`）と `0x03` の分割（`split_input`）は純粋な関数で、`tests/console.rs` で検査する |
| 中断した子の `Store` を破棄 | `Launcher::run_app` が `tokio::select!` で子の実行と `Attachment::interrupted` を競わせ、負けた側の future を捨てる |
| `Launcher` は `Console` と `Executor` を参照するだけ | `Launcher` が `Executor`、`AppCatalog`、`Console` を持ち、`Executor::run_with` の状態（`State::spawner`）から `Arc` で参照される。`spawn` を持つアプリが最初のアプリのとき（`/app.caps` に `spawn`）だけ作られる |
| world `shell` の `wasi:cli/run` | ゲストの `generate!` では `wasi:cli/run` の export を `wasip3` のものに差し替え（`with`）、import だけ生成する。`ValidComponent` は変更なし（`wasi:` 以外の import は元から検証の対象外で、`tests/valid_component.rs` に `jade:process` を許す検査を足した） |
| `/apps` のパス | `JADE_APPS_DIR` で変えられる（開発機での確認用） |
| イメージ | `mkinitramfs.sh` の追加ファイルに `dest::file` の形（`apps/a.cwasm::build/apps/a.cwasm`）を足した（`=` は通常のパスに含まれうるので `::`） |
