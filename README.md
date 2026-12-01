# jade_os

**WASI 0.3 ランタイムだけが動く**、単機能の自作 OS。

- ユーザー空間で動くのは WASI 0.3.1 (Preview 3) の WebAssembly コンポーネントのみ
- 実行環境は QEMU（x86_64）。実機対応は後回し
- 第1段階: 既存の Rust 製カーネルに WASI 0.3 ランタイムを移植
- 第2段階: ランタイムが安定したら自作 Rust カーネルへ置き換え

計画の詳細は [docs/PLAN.md](docs/PLAN.md)、AI エージェントの作業ルールは [AGENTS.md](AGENTS.md) を参照。

## ビルドと起動
前提: docker（dockerd 起動済み）、ホストの Rust と `x86_64-unknown-linux-musl`・`wasm32-unknown-unknown` ターゲット、C コンパイラ（`cc`）、`wasm-tools`（`cargo install wasm-tools`、`INIT=runtime` のとき hello.wasm のビルドに使用）。バージョンは [versions.env](versions.env) で固定。

```sh
git submodule update --init
make image      # build/kernel.elf と build/initramfs.cpio.gz を生成
make run        # QEMU で起動（シリアルは stdout、RUN_TIMEOUT=秒 で停止）
make test       # 期待文字列がシリアルに出るまで待つ（EXPECT / TIMEOUT で変更、ログは build/logs/）
make lint       # cargo fmt --check と clippy -D warnings
```

`INIT=runtime make image && INIT=runtime make test` で PID1 を `runtime/`（jade-runtime）に切り替え、同梱の `/hello.wasm`（`apps/hello`）を実行して `Hello, WASI 0.3!` を確認する（既定の PID1 は `image/hello`）。ホストでは `apps/hello/build.sh && cd runtime && cargo run -- ../build/hello.wasm`。

## ライセンス
MIT（[LICENSE](LICENSE)）。
