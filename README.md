# jade_os

Rust 製カーネル（Asterinas）の上で、自作の UI アプリと Vulkan が動く OS。

- カーネル: Asterinas（Rust 製、Linux ABI 互換）。自作カーネルは作らない（ADR-012）
- アプリ: ネイティブ（Linux ABI）のプログラムとして自作する。UI は BUI を使い、まずは CPU 描画（ADR-016、ADR-018）
- GPU: 最終目標は RTX 3060 の実機で Vulkan。NVIDIA open-gpu-kernel-modules の移植が第一候補（docs/GPU_PORTING.md）
- 実行環境は QEMU（x86_64）。実機対応は後回し

> **方針転換（ADR-019、2026-12-03）**: 当初の「WASI 0.3 ランタイムだけが動く OS」はやめた。以下のビルド手順のうち `INIT=runtime`（jade-runtime と WASI のアプリ）は、旧方針の成果として残っている。

計画の詳細は [docs/PLAN.md](docs/PLAN.md)、設計判断は [docs/DECISIONS.md](docs/DECISIONS.md)、AI エージェントの作業ルールは [AGENTS.md](AGENTS.md) を参照。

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
