# jade_os

**WASI 0.3 のアプリだけが動く、CPU + CUI の自作 OS**（仕様は ADR-020）。

- カーネル: Asterinas（Rust 製）。自作カーネルは作らず、WASI ランタイムが使う機能に向けて削る（ADR-012）
- ユーザー空間: PID1 の `jade-runtime`（Wasmtime、AOT の `.cwasm`）が、WASI 0.3 のコンポーネントだけを動かす。サンドボックスは `/app.caps` の権限で行う
- UI: CUI（文字の入出力）。標準の `wasi:cli`（stdin、stdout、terminal）を使う。GPU と GUI は扱わない
- 実行環境は QEMU（x86_64）。実機対応は後回し

全体像は [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)（mermaid の図）、コーディング規約は [docs/CODING_GUIDELINES.md](docs/CODING_GUIDELINES.md)、計画の詳細は [docs/PLAN.md](docs/PLAN.md)、設計判断は [docs/DECISIONS.md](docs/DECISIONS.md)、AI エージェントの作業ルールは [AGENTS.md](AGENTS.md) を参照。GPU と GUI の調査（docs/GPU_*.md、docs/UI_ABI.md、docs/UEFI_FB.md、docs/INPUT.md）は記録として残している。

## ビルドと起動
前提: docker（dockerd 起動済み）、ホストの Rust と `x86_64-unknown-linux-musl`・`wasm32-unknown-unknown` ターゲット、C コンパイラ（`cc`）、`wasm-tools`（`cargo install wasm-tools`、`INIT=runtime` のとき app のビルドに使用）。バージョンは [versions.env](versions.env) で固定。

```sh
git submodule update --init
make image      # build/kernel.elf と build/initramfs.cpio.gz を生成
make run        # QEMU で起動（シリアルは stdout、RUN_TIMEOUT=秒 で停止）
make test       # 期待文字列がシリアルに出るまで待つ（EXPECT / TIMEOUT で変更、ログは build/logs/）
make lint       # cargo fmt --check と clippy -D warnings
```

`INIT=runtime make image && INIT=runtime make test` で PID1 を `runtime/`（jade-runtime）に切り替え、`APP`（`hello` 既定 | `tcp-echo` | `web-api`）のコンポーネントを事前コンパイル（`runtime/jade-precompile`）して `/app.cwasm` として同梱し実行する（`CWASM_TARGET=native` 既定 | `pulley`、ADR-014）。

| APP | 内容 | `make test` の確認 |
| :-- | :-- | :-- |
| hello | `Hello, WASI 0.3!` を出力 | シリアルに文字列が出る |
| tcp-echo | `wasi:sockets` でゲスト 10.0.2.15:7 を listen しエコー | `127.0.0.1:7000` に送った文字列が返る |
| web-api | `wasi:http/handler`（`GET /health`、`GET /time`、`POST /echo`）。ランタイムが 10.0.2.15:80 で HTTP を受け付けゲストに渡す | `127.0.0.1:8080` に curl（`curl` が必要） |

例: `INIT=runtime APP=web-api make image && INIT=runtime APP=web-api make test`。QEMU は virtio-net（user モード、ゲスト IP は Asterinas が固定で 10.0.2.15）にホストの 7000→7、8080→80 を転送する。Asterinas v0.19.0 は 0.0.0.0 への bind ができないため、アプリは 10.0.2.15 に bind する。

ホストでは `apps/build.sh hello && cd runtime && cargo run --release -p jade-precompile -- native ../build/hello.wasm ../build/hello.cwasm && cargo run -p jade-runtime -- ../build/hello.cwasm`（web-api は `JADE_HTTP_ADDR=127.0.0.1:8080` を付ける）。

## ライセンス
MIT（[LICENSE](LICENSE)）。
