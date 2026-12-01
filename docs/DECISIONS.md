# 設計判断記録 (ADR)

## ADR-001 既存カーネルに Asterinas を採用（2026-12-01）
- 決定: Asterinas v0.19.0 を `kernel/asterinas`（git submodule）に固定して使う。
- 理由: Rust 製、unsafe を `ostd` に局所化、Linux 互換 syscall、virtio-net と TCP（smoltcp）あり。
- 根拠: ソース確認で mmap、mprotect（EXEC）、futex、epoll、eventfd、clone（スレッド）、TCP ソケット、virtio-net が存在。QEMU 起動と PID1 の実行を確認済み（実測）。
- 未確認: Wasmtime が必要とする syscall の全体、JIT の動作。
- 撤退条件: Wasmtime の移植で Asterinas の不足が解消できなければ Hermit を検討する。

## ADR-002 WASI は 0.3.1 を対象（2026-12-01）
- WASI 0.3.1 は map<K,V> 型等を追加した最新パッチ（wasi.dev の記載）。Wasmtime 46 以降が 0.3 の最終仕様を実装（二次情報、要検証）。
- Rust でのビルドは `wasip3` crate を `wasm32-wasip2` ターゲットで使う方法が現状の想定（要検証）。

## ADR-003 起動方式（2026-12-01）
- QEMU は `-kernel`/`-initrd` の直接起動（vmm-direct + pvh_boot）。GRUB ISO は TCG で動かなかったため不採用。
- init は initramfs の `/init`（`rdinit=` で上書き可）。コマンドラインに `earlycon console=ttyS0` が必須。

## ADR-004 Wasmtime 51.0.0 と p3 の有効化（2026-12-01）
- `jade-runtime` は `wasmtime` / `wasmtime-wasi` を `=51.0.0` で固定（crates.io の最新安定版。`wasmtime_wasi::p3` は「experimental / semver 対象外」と明記されているため完全固定）。
- 有効化: `Config::wasm_component_model_async(true)`（feature `component-model-async`）＋ `wasmtime_wasi::p3::add_to_linker`。実行は `wasmtime_wasi::p3::bindings::Command` と `Store::run_concurrent`。
- p3 のみ受理: `\0asm` + component レイヤの判定で非コンポーネントを拒否。`wasi:*` の import が `@0.3.x` 以外なら拒否、`wasi:cli/run@0.3.x` の export を必須とする。
- ホスト実装は `wasi:*@0.3.0`、ゲストは `wasip3 0.10`（`wasi:*@0.3.2`）だが、Wasmtime のリンカが 0.3.x を互換扱いするためそのまま動く。

## ADR-005 hello は wasm32-unknown-unknown + wasm-tools（2026-12-01）
- `wasip3` crate を `wasm32-wasip2` でビルドすると、std が使われなくても `wasi:io/poll@0.2.9` や `wasi:cli/environment@0.2.9` 等の p2 import がコンポーネントに残り、p3 のみ受理するランタイムが拒否する。
- 採用: `wasm32-unknown-unknown` で cdylib をビルドし、`wasm-tools component new` でコンポーネント化（import は `wasi:cli/{types,stdin,stdout}@0.3.2` のみ）。`apps/hello/build.sh`。wasm-tools は `cargo install wasm-tools`（確認時は 1.263.0）。
- 標準出力は `println!` ではなく `wasip3::cli::stdout::write_via_stream` を使う。

## ADR-006 jade-runtime は musl 静的 + Cranelift JIT（2026-12-01）
- `x86_64-unknown-linux-musl` で静的リンク（static-pie、release 約 14 MB）。wasmtime の C ヘルパのコンパイルに `x86_64-linux-musl-gcc` を要求されるため、`.cargo/config.toml` で `CC_x86_64_unknown_linux_musl=cc`（ホストの cc）を指定。
- Asterinas v0.19.0（QEMU TCG）上で Cranelift JIT がそのまま動作し、`Hello, WASI 0.3!` がシリアルに出ることを実測した。カーネルパッチは不要。よって Pulley へのフォールバックは採らない（必要になった場合に備え、選択肢として残す）。
