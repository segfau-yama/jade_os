# GPU（RTX 3060 で Vulkan）調査と段階計画

調査日: 2026-12-01。ウェブ調査はスニペットに基づき一次資料は未精読。ソース調査は kernel/asterinas v0.19.0 の読解のみ（実行していない）。未確認は未確認と書く。

## 1. Vulkan 経路の比較（RTX 3060 / Ampere）
| 経路 | カーネル側 | 状況 | Asterinas への移植 |
| :-- | :-- | :-- | :-- |
| NVK + nouveau | C。新 uAPI（DRM_NOUVEAU_VM_BIND / EXEC、DRM syncobj） | Linux 6.6 で VM_BIND/EXEC 統合。Ampere は GSP が既定で無効（`nouveau.config=NvGspRm=1`）。実用報告は限定的 | Linux 内部 API 依存が大きく重い（要見積もり） |
| NVK + Nova | Rust（nova-core / nova-drm） | 2026-10 時点で GSP 起動まで。エンドユーザー向けではなく、Vulkan 経路は未完成とみられる。NVK の Nova 対応は公式計画を見つけられず | Linux の DRM/GEM/firmware API 依存が大きい |
| NVIDIA open-gpu-kernel-modules + 独自 ICD | C | Ampere 対応。GSP ファーム約 62MB 必須化の流れ。再配布条件は未確認 | Linux 内部 API 依存が強い |

## 2. Asterinas に不足しているもの（ソース確認）
| 順 | 不足 | 現状 | 規模 |
| :-- | :-- | :-- | :-- |
| 1 | ファームウェアロード（数十 MB のブロブ） | `request_firmware` 相当なし。initramfs 経由は未検証 | 小〜中 |
| 2 | 大容量の連続/ピン留め DMA、IOMMU マップ API | `DmaCoherent` はあるが大領域の上限は未検証 | 中 |
| 3 | 実機 GPU ドライバ本体 | virtio-gpu もなし。simpledrm のみ | 大 |
| 4 | PRIME、SYNCOBJ、dma-fence / sync_file、eventfd 連携 | なし | 中〜大 |
| 5 | GPU 用 VM 管理（VM_BIND/EXEC 相当） | なし | 大 |
| 6 | `/sys/class/drm`、`/dev/dri` の命名、poll | poll はスタブの疑い | 小 |
| 7 | DRM ドライバの結線（aster-core への依存） | 未確認 | 小 |

揃っているもの: PCI バスと BAR（WC 指定可）、MSI-X、コヒーレント/ストリーミング DMA、DRM の GEM と mmap offset、レガシー KMS ioctl。

## 3. 段階計画（提案。順に完了条件を満たしたら次へ）
- **G1 ユーザー空間の検証（GPU 不要）**: Mesa の lavapipe（CPU の Vulkan）を Asterinas 上で動かし、Mesa が要求するユーザー空間要件（動的リンク/`dlopen`、スレッド、futex、`/proc` `/sys`）を洗い出す。ランタイムを動的リンク化するか Mesa を静的化するか決める。QEMU（TCG）で検証できる。
- **G2 カーネル基盤**: ファームウェアロード、PRIME/syncobj/fence、DRM の sysfs と poll、大容量 DMA。選ぶドライバ経路に依らず必要。
- **G3 実機 GPU**: ドライバ経路を決める（nouveau 移植、Nova 移植、自作の GSP RPC ドライバ）。RTX 3060 実機または VFIO パススルーで検証。パススルーは IOMMU と KVM が必要とみられ（未確認）、この環境では不可。
- **G4 WASI 連携**: wasm から GPU を使う口（wasi-gfx 等）の調査。WASI 0.3.1 本体には GPU の仕様がない。

## 4. 未確認事項
- NVK の Ampere + GSP の成熟度、必要な ioctl/PRIME/sysfs の正確な一覧、`/dev/dri/renderD*` の要件
- Mesa の `dlopen`・静的リンクの可否、スレッド/futex 要件
- GSP ファームウェアのライセンス（再配布可否）
- Nova の uAPI 安定性と NVK 側の対応予定
- KVM なしでの VFIO の可否
