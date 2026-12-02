# GPU ドライバ移植の調査（Rust 製カーネル優先・自作を避ける）

調査日: 2026-12-02。ウェブ検索の抜粋が中心で、一次資料（ソース、ライセンスファイル）は未精読。「確定」は検索結果に根拠があるもの、「推測」は未検証。

## 前提（ユーザーの決定）
- Rust 製カーネル（Asterinas）を優先する。
- GPU ドライバは自作を避け、既存ドライバの移植で済ませる。対象は RTX 3060（Ampere、GA106）。

## 非 Linux カーネルへの GPU ドライバ移植の先例
| 先例 | 方式 | GPU | Vulkan |
| :-- | :-- | :-- | :-- |
| Haiku（2025、X512） | NVIDIA open-gpu-kernel-modules の OS 依存層を自作し、Mesa のフォークで NVK に NVRM バックエンドを追加 | NVIDIA（Turing 以降） | 簡単な Vulkan テストとデモ（確定: 作者のフォーラム投稿、2025-03） |
| FreeBSD drm-kmod | LinuxKPI（Linux カーネル API の互換層）上で Linux DRM を動かす | AMD、Intel（nouveau なし） | RADV の動作報告あり、不安定 |
| OpenBSD / NetBSD | Linux DRM コードの直接取り込み | Intel、AMD | 未確認 |
| Genode DDE Linux | Linux ドライバをコンポーネント化 | Intel | 未確認（推測: なし） |
| Fuchsia Magma | 独自ドライバ（移植ではない） | Intel、Mali | 未確認 |

## RTX 3060 の 3 経路
| 経路 | 必要な作業 | Vulkan まで | 推奨 |
| :-- | :-- | :-- | :-- |
| (a) NVIDIA open-gpu-kernel-modules | OS 非依存の RM（`src/`）はそのまま、OS 依存層を Asterinas 向けに書く | NVK + NVRM バックエンド（Mesa upstream にはなく、X512 のフォーク）か、NVIDIA の公式ユーザー空間（glibc、Linux ABI） | 1 位 |
| (c) nouveau + LinuxKPI 相当の互換層 | DRM core、TTM、GPUVM、dma-fence などの互換層 | NVK | 2 位（規模最大） |
| (b) Nova（Rust）+ `kernel` クレートの再実装 | Linux の Rust 抽象を ostd 上に再実装 | Nova は GSP の起動と RPC の開始まで。uAPI 未整備 | 3 位（成熟待ち） |

- RM は C で、規模は大きい（推測: 数百万行）。Rust 製カーネルに C のドライバを FFI で組み込むことになる。
- GSP ファームウェアは必須で、ユーザー空間と同じ版をそろえる必要がある（確定: README）。

## 一次資料で確認したこと（2026-12-02）
| 項目 | 結果 |
| :-- | :-- |
| Haiku の移植 | `github.com/X547/nvidia-haiku`（MIT、最終コミット 2026-05-23）。NVIDIA 570.86.16 系のフォークと Mesa のフォークを submodule で使う |
| Haiku の OS 依存層の規模 | `os-haiku.cpp` 1,904 行、カーネル側の合計 約 3,300 行、modeset 側 約 1,100 行 |
| NVK と RM の接続 | Mesa フォークに `src/nouveau/vulkan/nvkmd/nvrm/`（約 2,500 行）を追加し、`/dev/nvidiactl` の ioctl で RM を直接呼ぶ。nouveau の uAPI や DRM は使わない |
| Mesa upstream の NVK | `nvkmd` のバックエンドは `nouveau` のみ（2026-11-25 時点） |
| open modules のライセンス | 個々のファイルは MIT（COPYING の文言、SPDX もほぼ MIT）。Linux カーネルモジュールとしてリンクした場合のみ MIT/GPLv2 のデュアル |
| open modules の規模 | `src/` 約 216 万行、`kernel-open/` 約 25 万行（うち nvidia-uvm 約 16 万行） |
| OS 依存インターフェース | `os-interface.h` の `os_*` 関数 166 個（メモリ、PCI/I/O、同期、時間、ファイル、ACPI、IOMMU、割り込み、ワークキュー） |
| GSP ファームウェア | RTX 3060 は `gsp_ga10x.bin`（約 63MB）。ライセンス本文は未取得 |

## 未確認
- RTX 3060 での動作実績（Haiku の移植を含めて報告なし）。
- GSP ファームウェアの再配布条件。
- Asterinas（MPL-2.0）と組み合わせた場合のライセンスの整合（法的判断はしていない）。
- NVIDIA の公式ユーザー空間（glibc 動的リンク）が Asterinas で動くか（検証は中断。途中の変更は git stash に保存）。
- RM 本体（C、約 216 万行）を Rust 製カーネルに組み込む FFI の設計。

## UI の方針との関係（ADR-016）
UI は CPU 描画を先に行う方針になったため、GPU ドライバの移植と DRM 基盤（G2.1 以降）は保留する。NVRM 経路を選ぶ場合、描画に DRM（GEM、PRIME、syncobj）は不要になる可能性がある（Haiku の実装が DRM を使っていないことに基づく見立て）。
