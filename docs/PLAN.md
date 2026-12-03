# jade_os 開発計画

> **仕様の確定（ADR-020、2026-12-03）**: CPU + WASI 0.3 + CUI の OS にする。GPU と GUI は扱わない。§0 が現行の計画で、§1 以降は経緯の記録として残す（Phase 0〜3 の成果はそのまま土台になる）。

## 0. 現行の計画（ADR-020）
| 段階 | 内容 | 完了条件 |
| :-- | :-- | :-- |
| C1 | 端末の入出力 | シリアル端末からの入力が、`jade-runtime` 経由でアプリの stdin（`wasi:cli/stdin`）に届く。`wasi:cli/terminal-*` の扱いを決める。`scripts/test.sh` がシリアルに文字を送って応答を検査する |
| C2 | シェル | WASI 0.3 のシェル（`jade> `、`help`、`apps`、`exit`）。アプリの起動は独自の WIT `jade:process` でホストに頼む。stdin はホストの `Console` が単独で読み、Ctrl-C で前面のアプリを中断する（docs/SHELL.md、ADR-021） |
| C3 | アプリの充実 | 自作の CUI アプリ（ファイル、ネットワーク、時計など）。必要な権限を `/app.caps` で与える |
| C4 | カーネルの削減 | ランタイムが使う機能（docs/KERNEL_TRIM.md の計測では約 34 種の syscall）に向けて、Asterinas の不要な機能を外す。削減ごとに全テストを回帰として回す |
| C5 | 実機 | 実機（UEFI）での起動と、キーボードと画面での CUI（フレームバッファに文字を描く。docs/UEFI_FB.md と docs/INPUT.md の成果を使う） |


> **決定事項**: カーネルは Asterinas（git submodule、タグ固定）／WASI は **0.3.1** を対象／ライセンスは MIT。

## 1. ゴール

| # | 成果物 | 完了条件 |
| :-- | :-- | :-- |
| G1 | QEMU 上で起動し、WASI 0.3 ランタイムだけが動く OS イメージ | `make run` で起動し、シリアルに `.wasm` コンポーネントの出力が出る |
| G2 | 動作確認用プログラム 3 種（Hello World / Web API / TCP socket） | 下記 §5 の受け入れテストが QEMU 上で自動で通る |
| G3 | Asterinas の最小化（G1・G2 の後。ADR-012） | 削減後のカーネルでも G2 のテストがそのまま通り、RTX 3060 で Vulkan が動く |

非ゴール: 実機対応、GUI、WASI 0.3 以外の ABI（POSIX アプリ、WASI p1/p2 の保証）、マルチユーザー。

## 2. 全体アーキテクチャ

```
┌─────────────────────────────────────────┐
│ app.wasm (WASI 0.3 component)           │  hello / web-api / tcp-echo
├─────────────────────────────────────────┤
│ jade-runtime  (Wasmtime 埋め込み, p3 のみ) │  PID 1 として起動
├─────────────────────────────────────────┤
│ Asterinas（最小化して使う。ADR-012）        │
├─────────────────────────────────────────┤
│ QEMU (x86_64, virtio-net, serial)        │
└─────────────────────────────────────────┘
```

- `jade-runtime` はカーネルから見ると「唯一のユーザープロセス」。シェルや他の常駐物は置かない。
- ランタイムは Wasmtime（Component Model + async、`wasi:*@0.3.1`）を採用。WASI 0.3 を実装済みの現実的な選択肢で、Rust 製・`no_std` 対応の方向があり、自作カーネル移行時に OS 依存部（`wasmtime-platform`）だけ差し替えやすい。
- JIT（Cranelift）が移植の障害になる場合は **Pulley インタプリタ** へフォールバックする（mmap の実行権限が不要）。
- 起動時のアプリは initramfs 同梱の `.wasm` を引数に実行（将来はアプリ選択を設定ファイル化）。

## 3. カーネル選定（既存カーネル）

選定基準: ① Rust 製 ② 可読性・unsafe の局所化 ③ x86_64 + QEMU 対応 ④ virtio-net/TCP が既にある ⑤ 活発に開発されている ⑥ ランタイム移植の工数が小さい（Linux 互換 ABI なら musl 静的ビルドをそのまま載せられる）。

| 候補 | 評価 |
| :-- | :-- |
| **Asterinas**（推奨） | Rust 製 framekernel。unsafe を小さな `ostd` に閉じ込める設計で可読性が高い。x86_64/QEMU/virtio-net/TCP あり。Linux 互換 syscall なので musl 静的リンクの Wasmtime が載る見込み |
| Hermit (unikernel) | 「ランタイム 1 つだけ載せる」思想に最も近く、`std` 対応。ただし mmap/mprotect の制約で Wasmtime JIT が不安 → **フォールバック**（Pulley 前提） |
| Redox | 機能は豊富だが規模が大きく、読みやすさ・移植工数で不利 |
| Kerla | 小さく読みやすいが開発停滞。ネットワーク・syscall が不足 |

> **前提の検証**: 上記評価は事前知識に基づく。Phase 0 の先頭で最新状況（Asterinas の syscall カバレッジ、Wasmtime p3 の安定度）を確認し、結果を `docs/DECISIONS.md` に ADR として記録する。Asterinas が不適格なら Hermit に切り替える。

## 4. リポジトリ構成（目標）

```
jade_os/
├─ AGENTS.md / CLAUDE.md
├─ docs/            PLAN.md, DECISIONS.md(ADR), ...
├─ .claude/agents/  サブエージェント定義
├─ runtime/         jade-runtime (Rust, Wasmtime 埋め込み)
├─ apps/
│   ├─ hello/       Hello World
│   ├─ web-api/     HTTP サービス (wasi:http p3)
│   └─ tcp-echo/    TCP サーバ/クライアント (wasi:sockets p3)
├─ kernel/          既存カーネルの取り込み方（submodule or vendor）と設定
├─ image/           initramfs / ディスクイメージ生成スクリプト
├─ scripts/         run.sh (QEMU), test.sh (スモークテスト)
└─ Makefile         build / image / run / test
```

## 5. WASI 0.3 サンプルプログラムと受け入れテスト

すべて Rust → `wasm32-wasip3`（未対応なら `wasm32-wasip2` + `wasm-tools component` で p3 アダプト、または `wit-bindgen` で直接 p3 コンポーネント化）でビルド。

| アプリ | 内容 | 自動テスト（QEMU、ホスト側から検証） |
| :-- | :-- | :-- |
| hello | 標準出力へ `Hello, WASI 0.3!` | シリアルログに文字列が出る |
| web-api | `wasi:http` ハンドラ。`GET /health` → `200 ok`、`GET /time` → JSON、`POST /echo` → ボディをそのまま返す | QEMU の `hostfwd` (ホスト 8080→ゲスト 80) に `curl` |
| tcp-echo | `wasi:sockets` で TCP listen し、受信データをエコー（p3 の async stream を使用） | `hostfwd` (ホスト 7000→ゲスト 7) に `nc` で送受信 |

QEMU は `-nographic -serial stdio`、NIC は `virtio-net-pci` + user モードネットワーク。テストは `scripts/test.sh` が QEMU を起動 → 期待出力/応答を確認 → タイムアウト付きで終了する。

## 6. フェーズと工程

各フェーズは「サブエージェントへ委譲 → 検証 → 親が統合」の順（AGENTS.md §1〜§5 に従う）。

### Phase 0: スパイク（検証と決定）
1. 最新状況の調査（`researcher`, haiku）: Asterinas / Hermit の現状、Wasmtime の WASI p3 サポート状況、`wasm32-wasip3` ターゲットの状況。
2. 親が ADR を確定（`docs/DECISIONS.md`）。
3. Asterinas を QEMU で起動し、静的 musl の Hello バイナリを PID1 で動かす（`implementer`, sonnet）。
**完了条件**: カーネル選定が ADR に記録され、QEMU 上で任意の静的 Rust バイナリがシリアル出力できる。

### Phase 1: ビルド・実行基盤
- Makefile、`scripts/run.sh`、`scripts/test.sh`、initramfs 生成。
- ホスト上でも `jade-runtime` を `cargo run` で動かせる構成にして開発ループを短くする。
**完了条件**: `make image && make run` が再現可能にビルド・起動する。

### Phase 2: ランタイム移植
- `jade-runtime`: Wasmtime を埋め込み、`wasi:cli`/`io`/`clocks`/`random`/`filesystem(最小)`/`sockets`/`http` の 0.3 を host に追加。p3 以外のコンポーネントは明示的に拒否。
- カーネル上で musl 静的ビルドして PID1 起動。足りない syscall はカーネル側へ最小パッチ（パッチは `kernel/patches/` で管理、可能なら upstream 化）。
- 失敗時は Pulley へ、さらにダメなら Hermit へ切替。
**完了条件**: hello が QEMU 上で動く。

### Phase 3: アプリとネットワーク
- web-api / tcp-echo を実装し、virtio-net + DHCP/固定 IP でテストを通す。
**完了条件**: §5 の 3 テストがすべて `scripts/test.sh` で自動合格。

### Phase 4: 品質・文書化
- `code-reviewer`（sonnet）による差分レビュー、clippy/rustfmt をゼロ警告に。
- README に起動手順、`docs/` にアーキテクチャと移植メモ。

### Phase 5: Asterinas の最小化と GPU（方針転換。ADR-012）
自作カーネルは作らない。Asterinas を「WASI ランタイム・Vulkan・ハードウェアドライバが動く最小のカーネル」へ削る。
1. **計測（先に行う）**: ランタイムと Mesa が実際に使う syscall・ファイルシステム・ドライバを洗い出し、現在のカーネルの規模・サイズ・起動時間を記録する。
2. **keep リスト**: 必要な機能を決める。Vulkan（Mesa）が Linux ABI（DRM の ioctl、mmap、dma-buf、futex、スレッド等）を要求するなら ABI 互換は残す。
3. **削減**: 不要な syscall・ファイルシステム・ドライバを feature/設定で外す。パッチは `kernel/patches/` で管理するか、fork に切り替える（要判断）。各削減ごとに G2 のテストを回帰テストとして回す。
4. **GPU**（詳細は `docs/GPU_PLAN.md`、ADR-013）: RTX 3060（Ampere）向けに、DRM ドライバ（Nova/nouveau 系の移植 or 自作）と Mesa（NVK）の経路を再調査して決める（ADR-007）。ランタイム側は静的 musl のままでは ICD を `dlopen` できないため、動的リンクか Mesa の静的化が必要になる可能性がある。
5. **撤退条件**: 削れるものが極端に少ないと分かった場合は、そのまま Asterinas を使い続ける。

## 7. サブエージェント割当

`.claude/agents/` に定義済み（AGENTS.md §6 準拠）。

| エージェント | モデル | 用途 |
| :-- | :-- | :-- |
| `researcher` | haiku | 調査・コード検索（読み取り専用） |
| `implementer` | sonnet | フェーズ単位の実装（`Write`/`Edit` あり） |
| `test-runner` | haiku | ビルド/テスト/QEMU テスト実行、失敗要約のみ返却 |
| `code-reviewer` | sonnet | `git diff` の独立レビュー（読み取り専用） |
| `debugger` | opus | カーネル×ランタイム跨ぎの難解な不具合 |

親（メイン）は設計・統合・最終判断のみ。1〜2 ファイルの小修正は委譲せず親が直接行う。

## 8. リスクと対策

| リスク | 対策 |
| :-- | :-- |
| Wasmtime の p3 がまだ不安定/API 変動 | バージョンを固定。ADR に記録。必要なら nightly の機能フラグ前提 |
| JIT がカーネル上で動かない | Pulley インタプリタへ切替（性能は落ちるが QEMU 検証には十分） |
| musl 静的ビルドが Asterinas の syscall 不足で動かない | 最小パッチ追加 → 不可なら Hermit |
| `wasm32-wasip3` ターゲット未整備 | p2 ビルド + コンポーネント変換、または `wit-bindgen` 直接 |
| QEMU ネットワークテストの不安定さ | タイムアウト・リトライ・固定ポート転送、ログ保存 |

## 9. 未決事項
- 開発ホストの要件（Linux + KVM 有無。無い場合は TCG で遅い）
