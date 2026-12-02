# GPU ドライバ移植の調査（Rust 製カーネル優先・自作を避ける）

調査日: 2026-12-02。ウェブ検索の抜粋が中心で、一次資料（ソース、ライセンスファイル）は未精読。「確定」は検索結果に根拠があるもの、「推測」は未検証。

## 前提（ユーザーの決定）
- Rust 製カーネル（Asterinas）を優先する。
- GPU ドライバは自作を避け、既存ドライバの移植で済ませる。対象は RTX 3060（Ampere、GA106）。

## 非 Linux カーネルへの GPU ドライバ移植の先例
| 先例 | 方式 | GPU | Vulkan |
| :-- | :-- | :-- | :-- |
| Haiku（2025） | NVIDIA open-gpu-kernel-modules と NVK を移植 | NVIDIA（Turing 以降） | 基本的な 3D 加速の初期テスト（確定: 報道） |
| FreeBSD drm-kmod | LinuxKPI（Linux カーネル API の互換層）上で Linux DRM を動かす | AMD、Intel（nouveau なし） | RADV の動作報告あり、不安定 |
| OpenBSD / NetBSD | Linux DRM コードの直接取り込み | Intel、AMD | 未確認 |
| Genode DDE Linux | Linux ドライバをコンポーネント化 | Intel | 未確認（推測: なし） |
| Fuchsia Magma | 独自ドライバ（移植ではない） | Intel、Mali | 未確認 |

## RTX 3060 の 3 経路
| 経路 | 必要な作業 | Vulkan まで | 推奨 |
| :-- | :-- | :-- | :-- |
| (a) NVIDIA open-gpu-kernel-modules | OS 非依存の RM（`src/`）はそのまま、Linux 依存層（`kernel-open/`）を Asterinas 向けに置き換える | NVK（Haiku の先例）か、NVIDIA の公式ユーザー空間（glibc、Linux ABI） | 1 位 |
| (c) nouveau + LinuxKPI 相当の互換層 | DRM core、TTM、GPUVM、dma-fence などの互換層 | NVK | 2 位（規模最大） |
| (b) Nova（Rust）+ `kernel` クレートの再実装 | Linux の Rust 抽象を ostd 上に再実装 | Nova は GSP の起動と RPC の開始まで。uAPI 未整備 | 3 位（成熟待ち） |

- RM は C で、規模は大きい（推測: 数百万行）。Rust 製カーネルに C のドライバを FFI で組み込むことになる。
- GSP ファームウェアは必須で、ユーザー空間と同じ版をそろえる必要がある（確定: README）。

## 未確認（次に一次資料で確認すること）
- Haiku の移植の実体: どのリポジトリか、OS 依存層の規模、NVK が NVIDIA の RM とどう話すか（Mesa 側の対応の有無）。
- open-gpu-kernel-modules のライセンス（MIT/GPL デュアルか）と、`kernel-open/` の規模、OS 依存インターフェースの一覧。
- Asterinas（MPL-2.0）にリンクする場合のライセンスの整合（法的助言ではない）。
- NVIDIA の公式ユーザー空間（glibc 動的リンク）が Asterinas で動くか。G1 では musl の動的リンクのみ確認済み。
