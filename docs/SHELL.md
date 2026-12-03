# C2 シェルの設計

状態: 設計（未実装）。決定事項はユーザーの回答（2026-12-03）に基づく。推測や未確認の点は明記する。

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

## 3. WIT: `jade:process@0.1.0`（草案）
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
- 前面での実行（`run`）だけを提供する。裏での実行（ジョブ）は後で `spawn` と `child` リソースを足して拡張できる形にしておく。
- 子アプリは Command のみ（Service は対象外）。

## 4. ホスト側の型（`docs/CODING_GUIDELINES.md` に従う）
| 型 | 責務 | 可変性 |
| :-- | :-- | :-- |
| `Console` | 端末を読む唯一のスレッドを持ち、バイト列を前面のアプリへ送る。`0x03` で中断を通知する。起動時に termios の ISIG を切る | 前面の切り替え（`watch` チャネル）だけ。I/O の境界に閉じ込める |
| `ConsoleStdin` | 各インスタンスに渡す stdin。前面のときだけ入力を受け取る | なし（チャネルの受信側を持つだけ） |
| `AppCatalog` | `/apps/` の一覧と、名前から `ValidCwasm` と `Permission` を読む | なし（起動時に一覧を確定させる） |
| `Launcher` | `jade:process` のホスト実装。`AppCatalog` で検証し、`Executor` で子を実行し、前面を切り替え、終了か中断を `exit-status` にする | なし（`Console` と `Executor` を参照するだけ） |
| `Permission` | 既存。`spawn` の行を追加する | なし |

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
- `Launcher` の権限の判定と `AppCatalog` の名前の検証（`../` などを拒否）は、`runtime/jade-runtime/tests/` で単体テストする。

## 8. 未確認とリスク
- wasmtime-wasi 51 の p3 で、独自の stdin（`ConsoleStdin`）をインスタンスに渡す API の形（`WasiCtxBuilder::stdin` が p3 でも使えるか）。
- 1 つのプロセスで複数の `Store` を同時に動かすときの、`run_concurrent` と tokio の current_thread との組み合わせ。
- epoch 割り込みの性能への影響と、Asterinas 上のタイマースレッドの動作。
- Asterinas の termios（TCSETS で ISIG を切る）が期待どおり効くか（docs/CONSOLE.md では TCSETS の存在のみ確認）。
