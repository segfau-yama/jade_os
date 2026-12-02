> **保留中（ADR-016）**: UI は CPU 描画を先に行う方針になったため、この計画のスライス 1〜7 は保留している。GPU 経路として NVIDIA open modules + NVRM を選ぶと、描画に汎用 DRM 基盤が要らない可能性がある（docs/GPU_PORTING.md）。

# G2 設計: GPU 非依存のカーネル基盤（firmware、PRIME/dma-buf、syncobj/fence、sysfs/poll、大容量 DMA）

作成日: 2026-12-02。対象は kernel/asterinas v0.19.0（`kernel/comps/drm` ほか）。この文書は G2.0（土台と設計）の成果で、機能のカーネル実装はまだしていない。「確認済み」はこの環境でソースを読んだか、QEMU（TCG、KVM なし）で実行した事実。「未確認」は読んでいない、または実行していない。Linux の uAPI（ioctl 番号、構造体）は Linux のヘッダを参照せずに記憶から書いたため、実装前に `drm.h` / `sync_file.h` / `dma-buf.h` で照合する（未確認）。

## 1. 土台（G2.0 で実装済み）
| 項目 | 内容 | 状態 |
| :-- | :-- | :-- |
| パッチ基盤 | `kernel/patches/NNNN-*.patch` を `build/asterinas-src`（git worktree）に適用してビルド。`docs/KERNEL_PATCHES.md` | 確認済み（ダミーパッチでシリアルに識別文字列が出る、消すと出ない、`INIT=hello` と `INIT=runtime APP=hello` が PASS） |
| DRM ベースライン計測 | `image/drm-probe`（静的 musl、`INIT=drm`）。ノードを開き ioctl の結果を表にしてシリアルへ出す | 確認済み（下表） |

### 1.1 ベースライン（v0.19.0 無改造、QEMU q35 TCG、`-display none`）
| 項目 | 結果 |
| :-- | :-- |
| `/dev` の内容（tty* を除く） | console, full, hwrng, input, null, random, urandom, zero（`mount -t devtmpfs` 後）。**`/dev/dri` なし** |
| `/sys/class/drm` | 空または存在しない（区別していない） |
| `/lib/firmware` | なし |
| mount devtmpfs / proc / sysfs | いずれも OK（mount 先のディレクトリは drm-probe が作る） |
| open / VERSION / GET_CAP（13 種）/ MODE_CREATE_DUMB / MAP_DUMB+mmap / PRIME_HANDLE_TO_FD / PRIME_FD_TO_HANDLE / GEM_CLOSE / SYNCOBJ_CREATE / poll | **ノードがないため未実行**（「ノードなし」が結果） |
| 原因（ソース確認） | 登録済みの DRM ドライバは simpledrm のみで、ブートフレームバッファ（`framebuffer::FRAMEBUFFER`）が無いと `init` が警告だけ出して登録しない。QEMU 直接起動（`-display none`）ではフレームバッファがない（KERNEL_TRIM.md の記録と一致） |
| 含意 | 「`/dev/dri` 配下のノード作成（devtmpfs）」の経路は、この環境では一度も実行されていない。スライス 1 で初めて検証される（リスク R1） |

ノードが現れたあとの期待値（ソース確認による予測。実測ではない）: VERSION OK、GET_CAP(DUMB_BUFFER) は GEM 付きで 1、PRIME は 0（TODO のまま）、SYNCOBJ と SYNCOBJ_TIMELINE は `DrmFeatures` 次第（現状 simpledrm は空で 0）、PRIME_*/SYNCOBJ_CREATE は ENOTTY（未知 ioctl。`ioctl/mod.rs` の既定分岐）、render ノードでの MODE_CREATE_DUMB は EACCES（`RENDER_ALLOW` なし。Linux では許可）、poll は常に IN|OUT（`file.rs`）。

## 2. 既存コードの事実（kernel/comps/drm と周辺）
| 項目 | 現状（確認済み） | G2 での扱い |
| :-- | :-- | :-- |
| ノード登録 | `aster_drm::register_device(Arc<dyn DrmDevice>)`。`DrmFeatures::RENDER` ならば `renderD(128+index)` も作る。devtmpfs ノードは `char::register`（旧来の経路）で `dri/cardN` を作る | スライス 1 で使う。スライス 5 で device model の class に移す |
| DrmDevice | trait: name/desc/features/`as_gem_ops`/`as_kms_ops`。ドライバ固有 ioctl（0x40 番台以降）を渡す口はない | スライス 4 で `driver_ioctl` を足す（G3 でも必要） |
| DrmFeatures | RENDER, SYNCOBJ, SYNCOBJ_TIMELINE, CURSOR_HOTSPOT（フラグのみ。ioctl なし） | PRIME を足す |
| GEM | `DrmGemOps::create_dumb`、`DrmGemObject`（サイズ、fake mmap offset、client 単位の mmap 許可）、`DrmGemObjectBackend`（read_bytes、`create_mapped_object`）、shmem バックエンド（フレームを先に確保） | dma-buf と DMA バックエンドをここに足す |
| ioctl | `dispatch_ioctl!` マクロの 1 つの match。権限は `DrmIoctlAccess`（AUTH/MASTER/ROOT_ONLY/RENDER_ALLOW）。ダンブ系は render ノードで不可 | `ioctl/prime.rs`、`ioctl/syncobj.rs` を足す |
| poll / read | `Pollable::poll` は `IN｜OUT` を常に返す。`read_at`/`write_at` は EINVAL | スライス 5 |
| aster-core の公開範囲 | `FileLike`、`Pollee`、`Poller`、AnonInodeFs、パス解決（`lookup`）は **`pub(crate)`**。公開: `PerOpenFileOps`、`Mappable`/`MappedObject`、`Pollable`/`PollHandle`、`IoEvents`、`ioctl` ユーティリティ、`device::registry::char` | DRM は別クレートなので、dma-buf/sync_file の fd 生成と firmware 読み込みには aster-core 側の公開 API 追加が必須（R2） |
| device model | `aster-device`（`kernel/core/comps/device`）に Class/ClassDevice/Bus。`/sys/class`、`/sys/dev/char`、`/sys/devices` を管理。`MemClass`（`device/mem/mod.rs`）が使用例 | スライス 5 で `drm` class を足す |
| DMA | `ostd::mm::dma::DmaCoherent::alloc(nframes, coherent)` は連続フレーム（`alloc_segment`）。frame-allocator の buddy は `MAX_BUDDY_ORDER = 32`、ローカルは 18 | 大容量（数十 MB）の実測は未確認。スライス 7 で実測 |
| IOMMU | `ostd/src/arch/x86/iommu`（dma_remapping、interrupt_remapping）あり | G3（実機）で扱う。QEMU では `-device intel-iommu` が必要（未確認） |
| コンポーネント結線の先例 | simpledrm: workspace の `members` と `default-members`（`Cargo.toml` 2 か所）、`[workspace.dependencies]`、`Components.toml`、`kernel/Cargo.toml` の依存、`kernel/src/lib.rs` の `extern crate ... as _;`、`#[init_component(process)]` | vgem も同じ手順 |

## 3. (a) ソフトウェアのみの DRM デバイス「vgem」
Linux の vgem（render ノード、GEM、dma-buf、fence 注入 ioctl）と vkms（KMS）のうち、G2 に必要なのは vgem 相当。KMS（vkms）は不要で、`as_kms_ops` は None。実機 GPU のドライバ（G3）が来るまで、DRM の uAPI テストの相手を務める。

| 項目 | 設計 |
| :-- | :-- |
| 場所 | `kernel/comps/vgem`（クレート名 `aster-vgem`）。simpledrm と同じ構成（`aster-core`、`aster-drm`、`component`、`ostd` に依存） |
| 登録 | `#[init_component(process)]` の `init()` で `aster_drm::register_device(Arc::new(VgemDevice::new()))`。`features = RENDER｜SYNCOBJ｜SYNCOBJ_TIMELINE｜PRIME`（スライスごとに有効化）。常時登録（G3 で実機ドライバが入ったら cmdline `jade.vgem=0` で止められるようにする。今は決めない） |
| ノード | `/dev/dri/card0` と `/dev/dri/renderD128`（simpledrm が失敗する QEMU ではインデックス 0 を取る。simpledrm が成功する環境では 1 と 129） |
| 結線の変更点 | ワークスペース `Cargo.toml`（`members`、`default-members`、`[workspace.dependencies]`）、`Components.toml`、`kernel/Cargo.toml`、`kernel/src/lib.rs`。計 5 ファイル、各 1〜3 行 |
| aster-core への結線 | vgem は simpledrm と同様に `aster-core`（`prelude` 等）と `aster-drm` に依存し、DRM の機能は `aster-drm` 経由で使う。aster-core 側の追加は (a-2) の公開 API のみ |
| GEM | `DrmGemOps::create_dumb` は `DrmGemShmemBackend::new_object`（既存）。スライス 7 で DMA 連続バックエンドを選べるようにする |
| ドライバ固有 ioctl | vgem の `DRM_VGEM_FENCE_ATTACH` / `DRM_VGEM_FENCE_SIGNAL`（Linux の vgem と同じ、0x40/0x41 番台。番号は未確認）に加え、テスト専用の firmware 読み込みと大容量 DMA 確保の ioctl（0x42 以降、独自）を `driver_ioctl` で受ける。テスト専用は後で外せるよう `vgem` に閉じる |

### (a-2) DRM 抽象への拡張箇所
| ファイル | 変更 |
| :-- | :-- |
| `kernel/core/src/fs/file/`（aster-core） | 公開 API: 匿名 fd の生成（`pub trait` と `install_anon_file(ctx, Arc<..>, flags) -> fd`）、fd からの取得（`Arc<dyn Any>` のダウンキャスト）。`Pollee` と `Poller` の公開。`dma-buf` と `sync_file` の fd、`firmware` のために必要 |
| `kernel/core/src/` に `firmware.rs`（新規） | `request_firmware(name) -> Result<Arc<[u8]>>`。`/lib/firmware/<name>` を VFS から読む（Linux は `/lib/firmware/updates`、`/lib/firmware` の順） |
| `comps/drm/src/device.rs` | `DrmFeatures::PRIME` 追加。`DrmDevice` に `driver_ioctl(&self, file, cmd, arg)`（既定は ENOTTY）を追加 |
| `comps/drm/src/gem/object.rs`、`gem/mod.rs` | `DrmGemObject` に dma-buf への弱参照（同一オブジェクトの再エクスポートで同じ dma-buf を返す）。バックエンド trait に `pages()`（インポート側が同じメモリを参照するため）。`dma_resv` 相当（fence 一覧）の保持 |
| `comps/drm/src/gem/dma.rs`（新規） | DmaCoherent バックエンド（スライス 7） |
| `comps/drm/src/dma_buf.rs`（新規） | dma-buf ファイル（`PerOpenFileOps` 相当）。mmap、`DMA_BUF_IOCTL_SYNC`、`EXPORT_SYNC_FILE`、`IMPORT_SYNC_FILE`、`lseek(SEEK_END)` でサイズ |
| `comps/drm/src/sync/{fence,syncobj,sync_file}.rs`（新規） | dma_fence（状態、コールバック、シグナル）、syncobj（バイナリとタイムライン）、sync_file |
| `comps/drm/src/ioctl/{prime,syncobj}.rs`（新規）、`ioctl/mod.rs` | PRIME 2 個、SYNCOBJ 系、`GEM_OPEN`。`mod.rs` の `ioctl_defs` と match に追加。ダンブ系を `RENDER_ALLOW` に変更。未知の ioctl のうち 0x40〜0x9f は `driver_ioctl` へ |
| `comps/drm/src/file.rs` | syncobj ハンドル表、PRIME のインポート表、イベントキューと poll/read（スライス 5） |
| `comps/drm/src/minor.rs`、`lib.rs` | `drm` class（`aster-device`）への登録。devtmpfs ノードを class 経由にする（スライス 5） |

## 4. (b) スライスと実装順
規模は新規または変更の Rust 行数の概算（実装前の見積もりで、実測ではない）。受け入れテストは `drm-probe` の表の項目。項目は各スライスで drm-probe に追加する。判定は `INIT=drm make test`（期待文字列 `drm-probe: done`）に加え、drm-probe が失敗数を `drm-probe: summary ok=N fail=M` で出し、期待値と一致するか確認する（スライス 1 で追加）。

| # | スライス | 実装内容 | 受け入れテスト（drm-probe の項目が OK） | 規模 | 主なリスク |
| :-: | :-- | :-- | :-- | :-: | :-- |
| 1 | DRM ノードが現れる | vgem クレート（device、features、GEM は create_dumb のみ）と 5 か所の結線 | `/dev/dri` に `card0` と `renderD128`。`open(O_RDWR)` OK。`VERSION` OK（name=vgem）。`GET_CAP` 13 種が表で返る（DUMB_BUFFER=1、PRIME は 0 のまま）。`SYNCOBJ` と `SYNCOBJ_TIMELINE` は 1 | 約 400 | R1: `/dev/dri/` ノード作成が未検証。simpledrm との共存（インデックス） |
| 2 | GEM と mmap | `MODE_CREATE_DUMB`/`MAP_DUMB`/`DESTROY_DUMB` を render ノードで許可。`GEM_OPEN`（名前は FLINK なしで省略可）。mmap のアクセス権（`allow_mmap`）確認 | render ノードで `MODE_CREATE_DUMB` OK、`MAP_DUMB+mmap` OK（書いた値を読み戻す）、`GEM_CLOSE` OK、不正ハンドルは `ENOENT`/`EINVAL`、2 つ目の open からは別 client のため mmap が拒否される（Linux と同じなら） | 約 150 | Linux の挙動（client 単位の mmap 許可）との差。既存のロジックを変えすぎない |
| 3 | PRIME/dma-buf | aster-core の匿名 fd 公開 API。dma-buf ファイル。`PRIME_HANDLE_TO_FD`/`FD_TO_HANDLE`。`GET_CAP(PRIME)=3`（IMPORT｜EXPORT）。`DMA_BUF_IOCTL_SYNC`（何もしない） | export した fd を mmap して書き、別 open で import → 同じ内容が見える。同一オブジェクトの再 export は同じ inode、再 import は同じハンドル。fd を close しても GEM が生きる。`PRIME_FD_TO_HANDLE` に無関係の fd を渡すと `EINVAL` | 約 700（aster-core 150、drm 550） | R2: aster-core の公開 API は上流の変更に弱い。dma-buf の寿命と `allow_mmap` の関係 |
| 4 | syncobj と dma-fence/sync_file | `driver_ioctl` 口。dma_fence、`dma_resv` 相当、syncobj（作成、破棄、シグナル、リセット、待機、`HANDLE_TO_FD`/`FD_TO_HANDLE`（sync_file フラグ付き））、タイムライン（`TIMELINE_WAIT`/`QUERY`/`SIGNAL`/`TRANSFER`）、`EVENTFD`、sync_file（poll、`SYNC_IOC_MERGE`、`FILE_INFO`）、`EXPORT/IMPORT_SYNC_FILE`、vgem の `FENCE_ATTACH`/`FENCE_SIGNAL` | `SYNCOBJ_CREATE` OK。シグナルなし `SYNCOBJ_WAIT` は `ETIME`（タイムアウト付き）。`VGEM_FENCE_ATTACH`（dma-buf に fence 付与）→ `EXPORT_SYNC_FILE` → sync_file が poll でブロック → `FENCE_SIGNAL` で poll が `POLLIN`。タイムラインの待機、`EVENTFD` が eventfd を起こす | 約 1,200 | R3: 最大のスライス。待機とシグナルの競合、`dma_resv` の意味論（暗黙同期）。最初は dma_resv の fence 1 本だけにして後で拡張。単一 CPU（`-smp 1`）では競合のテストが弱い（`-smp 2` でも試す） |
| 5 | DRM の poll と sysfs | イベントキュー、`poll`（イベントがあるときだけ `POLLIN`）、`read` でイベント取得。`drm` class を `aster-device` に登録（`/sys/class/drm/{card0,renderD128}`、`/sys/dev/char/226:128`、`dev` 属性、`uevent`）。devtmpfs ノードを class 経由に変更 | `poll(POLLIN, 0)` が 0 を返す（イベントなし）、`POLLOUT` は返る。`/sys/class/drm` に 2 ノード。`/sys/dev/char/226:128` が存在し `/sys/class/drm/renderD128/dev` の内容が `226:128`。（PCI デバイスでは `device/{vendor,device,config}` が必要とみられるが、Mesa/libdrm が何を読むかは未確認。G3 の前に確認） | 約 400 | 既存の `char::register` と class 経由の二重登録、`dri/` サブディレクトリの扱い（`DevNode.path`） |
| 6 | firmware ロード | aster-core の `request_firmware`。vgem のテスト用 ioctl（名前を渡すと長さとチェックサムを返す）。drm-probe 用に `mkinitramfs.sh` を `/lib/firmware/` 配下へ置けるよう拡張 | 小さなブロブ（4 KiB）と大きなブロブ（64 MiB。1 GiB のゲストで確認）の長さとチェックサムが一致。存在しない名前は `ENOENT`。メモリ不足時は `ENOMEM`（パニックしない） | 約 250 | 62 MB を initramfs に入れると起動が遅くなる（G1 で 91 MB の展開に約 160 秒、KVM なしの TCG）。ルートを virtio-blk にする案は別件。ブロブ本体の再配布条件は未確認 |
| 7 | 大容量 DMA | `DmaCoherent` バックエンドの GEM（`gem/dma.rs`）。vgem のテスト用 ioctl で確保。上限、失敗時の挙動、解放後の再確保を実測 | 64 MiB と 256 MiB（`-m 1G`）の連続確保、mmap、書き込み検証。確保失敗は `ENOMEM`。解放後に同じサイズを再確保できる。IOMMU 経由のマップは対象外（G3） | 約 300 | R4: buddy の断片化で大きな連続領域が取れない可能性。IOMMU マップ API は QEMU の `intel-iommu` が要る（未確認）ため G3 に送る |

合計の概算: 新規・変更で約 3,400 行（既存の `comps/drm` は約 5.8 千行）。KVM なしの TCG で確認できる（実機は不要）。

## 5. (c) パッチの分け方
`kernel/patches/` に、1 スライス 1〜数パッチ。件名は `<コンポーネント>: 要約`。各スライスは単独でビルドと drm-probe の受け入れが通る状態で終える。

| スライス | パッチ（案） |
| :-: | :-- |
| 1 | 0001 `vgem: add a software-only DRM device`（クレート、結線 5 か所） |
| 2 | 0002 `drm: allow dumb-buffer ioctls on render nodes` ／ 0003 `drm: add GEM_OPEN` |
| 3 | 0004 `core: expose anonymous file creation to components` ／ 0005 `drm: add dma-buf and PRIME` ／ 0006 `vgem: advertise PRIME` |
| 4 | 0007 `drm: add driver-specific ioctl dispatch` ／ 0008 `drm: add dma-fence and reservation` ／ 0009 `drm: add syncobj` ／ 0010 `drm: add timeline syncobj and eventfd` ／ 0011 `drm: add sync_file` ／ 0012 `vgem: add fence attach and signal ioctls` |
| 5 | 0013 `drm: add event queue and poll` ／ 0014 `drm: register DRM nodes as a device class` |
| 6 | 0015 `core: add request_firmware` ／ 0016 `vgem: add a firmware test ioctl` |
| 7 | 0017 `drm: add a DMA-contiguous GEM backend` ／ 0018 `vgem: add a large-DMA test ioctl` |

イメージ側（カーネルのパッチではない）: `image/drm-probe` の項目追加、`image/mkinitramfs.sh` の `/lib/firmware` 対応。開発記録は実装のたびに `docs/development` へ。

## 6. (d) G3（実機 RTX 3060）に向けて G2 が提供する API
左がユーザー空間から見える uAPI、右が G3 のドライバが使うカーネル内 API。Mesa の NVK が実際に使う ioctl の完全な一覧は未確認（GPU_PLAN.md 4 節）。ここは必要になる可能性が高いものを挙げる。

| 区分 | 項目 | G2 のスライス | 状態 |
| :-- | :-- | :-: | :-- |
| 共通 uAPI | `VERSION`、`GET_CAP`（render ノードで可）、`SET_CLIENT_CAP`、`GEM_CLOSE`、`GEM_OPEN` | 既存、1、2 | 既存は確認済み、`GEM_OPEN` は未実装 |
| 共通 uAPI | `PRIME_HANDLE_TO_FD`、`PRIME_FD_TO_HANDLE`、dma-buf の mmap と `DMA_BUF_IOCTL_SYNC` | 3 | 未実装 |
| 共通 uAPI | `SYNCOBJ_*`（CREATE、DESTROY、HANDLE_TO_FD、FD_TO_HANDLE、WAIT、RESET、SIGNAL、TRANSFER、EVENTFD）、`TIMELINE_{WAIT,SIGNAL,QUERY}` | 4 | 未実装 |
| 共通 uAPI | sync_file（poll、`SYNC_IOC_MERGE`、`FILE_INFO`）、`DMA_BUF_IOCTL_{EXPORT,IMPORT}_SYNC_FILE` | 4 | 未実装 |
| 共通 uAPI | DRM fd の `poll`/`read`、`/sys/class/drm`、`/sys/dev/char` | 5 | poll は常に IN｜OUT |
| nouveau uAPI（G3） | `GETPARAM`、`CHANNEL_ALLOC/FREE`、`GEM_NEW/INFO`、`VM_INIT`、`VM_BIND`、`EXEC`（新 uAPI。番号と構造体は G3 で Linux ソースを読んで確定） | なし | G3 |
| カーネル内 API | ドライバ固有 ioctl の受け口（`driver_ioctl`） | 4 | 未実装 |
| カーネル内 API | GEM バックエンドの差し替え（BAR 経由の WC マッピング、VRAM は G3） | 既存、7 | trait は既存。BAR の mmap は未確認 |
| カーネル内 API | fence の生成とシグナル（ドライバが IRQ から signal）、`dma_resv` | 4 | 未実装 |
| カーネル内 API | `request_firmware`（GSP ブロブ約 62 MB） | 6 | 未実装 |
| カーネル内 API | 大容量の連続 DMA、IOMMU マップ | 7（IOMMU は G3） | `DmaCoherent` は既存。IOMMU マップ API は未確認 |
| カーネル内 API | PCI、BAR、MSI-X | 既存（`aster-nvme` が先例） | G3 で確認 |
| G3 に残るもの | GPU VM 管理（`VM_BIND`/`EXEC` 相当、GPUVM）、GPU スケジューラ、`drm_exec` 相当のロック、GSP RPC | なし | 大 |

## 7. リスク
| ID | リスク | 対策 |
| :-: | :-- | :-- |
| R1 | `/dev/dri/*` の作成経路が QEMU で未検証 | スライス 1 を最初にする。失敗したら `register_device`（`char::register` と devtmpfs）を直す |
| R2 | aster-core の公開 API 追加は上流の変更と衝突しやすい（パッチの再適用コスト） | 公開 API は小さく、1 パッチ（0004、0015）に分ける。上流に提案できる形にする |
| R3 | 同期（fence、syncobj）の競合と意味論のずれ | 先に Linux の挙動（待機、タイムアウト、`ETIME`）を表にしてテストを書く。`-smp 1` と `-smp 2` の両方で実行 |
| R4 | 大きな連続 DMA の断片化 | スライス 7 で実測。必要なら起動直後に確保するか、`DmaCoherent` の分割（`Split`）を使う |
| R5 | uAPI の番号と構造体を記憶から書いている | 実装前に Linux の `drm.h` などと照合。drm-probe はサイズから ioctl 番号を計算しているが、サイズの正しさは同じ前提 |
| R6 | KVM なしの TCG は遅い（kernel のビルドは差分で約 1〜2 分、起動はスライス 6 で長くなる） | initramfs を小さく保つ。大きなブロブは別テストに分ける |
| R7 | 上流の DRM は急速に変化している（`comps/drm` は新しい枠組み） | 基準を v0.19.0 に固定。更新は別タスクとして `make patches` の再生成で追従 |
