# jade_os のアーキテクチャ

CPU + WASI 0.3 + CUI の OS（ADR-020）の全体像。実線は実装済み、点線は計画（docs/PLAN.md §0 の C1〜C5）を表す。

## 1. 全体構成

```mermaid
flowchart TB
    subgraph host["ホスト（開発機）"]
        serial["シリアル端末"]
        fwd["ポート転送 7000→7, 8080→80"]
    end

    subgraph qemu["QEMU x86_64（TCG / KVM）"]
        subgraph kernel["Asterinas v0.19.0（Rust 製カーネル、kernel/patches で変更）"]
            tty["tty / シリアル"]
            net["virtio-net + smoltcp（10.0.2.15 固定）"]
            fs["initramfs（/init, /app.cwasm, /app.caps）"]
        end

        subgraph user["ユーザー空間（PID 1 のみ）"]
            runtime["jade-runtime（Wasmtime 51、AOT の .cwasm を実行）"]
            subgraph apps["WASI 0.3 コンポーネント（サンドボックス）"]
                hello["hello（wasi:cli）"]
                echo["tcp-echo（wasi:sockets）"]
                web["web-api（wasi:http）"]
                shell["shell（C2）"]
                cui["CUI アプリ（C3）"]
            end
        end
    end

    serial <--> tty
    fwd <--> net
    fs --> runtime
    tty <--> runtime
    net <--> runtime
    runtime --> hello
    runtime --> echo
    runtime --> web
    runtime -.-> shell
    shell -.-> cui
```

## 2. jade-runtime の内部（型と処理の流れ）

検証済みの値だけが次の段階へ進む。各型はフィールドが非公開で、検証するコンストラクタからしか作れない。

```mermaid
flowchart LR
    main["main.rs<br/>引数の解釈、エラーログ、PID 1 の待機"]
    launcher["launcher::run"]
    cwasm["ValidCwasm::read<br/>ファイルを読み、.cwasm か判定"]
    exec["Executor::new<br/>Engine と Linker（p3, http p3）"]
    load["Executor::load<br/>deserialize + p3 の検証"]
    comp["ValidComponent<br/>Kind = Command / Service"]
    perm["Permission::load<br/>/app.caps → 権限"]
    run["Executor::run"]
    cmd["Command<br/>wasi:cli/run を呼ぶ"]
    svc["Service<br/>server::serve（hyper）"]

    main --> launcher
    launcher --> cwasm --> load
    launcher --> exec --> load
    load --> comp --> run
    launcher --> perm --> run
    run --> cmd
    run --> svc
```

```mermaid
classDiagram
    class ValidCwasm {
        -Vec~u8~ bytes
        +read(path) Result~ValidCwasm~
    }
    class ValidComponent {
        -Component component
        -Kind kind
        ~deserialize(engine, ValidCwasm) Result~ValidComponent~
        +kind() Kind
    }
    class Kind {
        <<enumeration>>
        Command
        Service
    }
    class Permission {
        -bool net
        +GUEST_BIND_IP
        +load(app_path) Permission
        +allows_socket(kind, ip, use) bool
        ~to_wasi_ctx(kind) WasiCtx
    }
    class Executor {
        -Engine engine
        -Linker linker
        +DEFAULT_APP
        +new() Result~Executor~
        +with_target(Target) Result~Executor~
        +load(ValidCwasm) Result~ValidComponent~
        +run(ValidComponent, Permission) Result
    }
    Executor ..> ValidCwasm : 消費する
    Executor ..> ValidComponent : 生成する
    ValidComponent --> Kind
    Executor ..> Permission : 参照する
    Permission ..> Kind
```

## 3. 起動の流れ

```mermaid
sequenceDiagram
    participant Q as QEMU
    participant K as Asterinas
    participant R as jade-runtime（PID 1）
    participant A as アプリ（.cwasm）

    Q->>K: カーネルと initramfs を読み込む（PVH または UEFI）
    K->>K: initramfs を展開、virtio-net を 10.0.2.15 で初期化
    K->>R: /init を PID 1 として実行
    R->>R: /app.cwasm を読み検証（ValidCwasm → ValidComponent）
    R->>R: /app.caps から権限を作る（Permission）
    alt Command
        R->>A: wasi:cli/run を呼ぶ
        A-->>R: 終了
    else Service
        R->>R: 10.0.2.15:80 で HTTP を待ち受ける
        R->>A: リクエストごとに wasi:http/handler を呼ぶ
    end
    R->>R: PID 1 は終了せずに待機する
```

## 4. ビルドとテストの流れ

```mermaid
flowchart LR
    src["apps/*（Rust、wasip3 crate）"] --> wasm["cargo build<br/>wasm32-unknown-unknown"]
    wasm --> comp["wasm-tools component new"]
    comp --> pre["jade-precompile<br/>→ app.cwasm"]
    rt["runtime/jade-runtime"] --> musl["cargo build<br/>x86_64 musl 静的"]
    caps["APP ごとの app.caps"] --> initrd
    pre --> initrd["mkinitramfs<br/>→ initramfs.cpio.gz"]
    musl --> initrd
    ast["kernel/asterinas（submodule）"] --> wt["build/asterinas-src<br/>+ kernel/patches"]
    wt --> kern["cargo osdk build<br/>→ kernel.elf / bzImage"]
    initrd --> test["scripts/test.sh<br/>QEMU を起動して検査"]
    kern --> test
```

## 5. CUI（C1 実装済み、C2 以降は計画中）

アプリの起動方法は、シェルが独自の WIT `jade:process` でホストに頼む方式に決めた（C2 の設計は docs/SHELL.md）。実線は実装済み（C1。`apps/line-echo` で確認。docs/CONSOLE.md）、点線は計画中。

```mermaid
flowchart LR
    term["シリアル端末 / キーボード（C5）"] --> stdin["wasi:cli/stdin"]
    stdin -.-> sh["shell（WASI 0.3）"]
    sh -.-> stdout["wasi:cli/stdout"]
    stdout --> term
    sh -.->|"jade:process/launcher.run（C2）"| rt["jade-runtime"]
    rt -.->|"権限付きで起動"| app["CUI アプリ"]
    app -.-> stdout
```
