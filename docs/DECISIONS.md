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
