# jade_os

**WASI 0.3 ランタイムだけが動く**、単機能の自作 OS。

- ユーザー空間で動くのは WASI 0.3.1 (Preview 3) の WebAssembly コンポーネントのみ
- 実行環境は QEMU（x86_64）。実機対応は後回し
- 第1段階: 既存の Rust 製カーネルに WASI 0.3 ランタイムを移植
- 第2段階: ランタイムが安定したら自作 Rust カーネルへ置き換え

計画の詳細は [docs/PLAN.md](docs/PLAN.md)、AI エージェントの作業ルールは [AGENTS.md](AGENTS.md) を参照。

## ライセンス
MIT（[LICENSE](LICENSE)）。
