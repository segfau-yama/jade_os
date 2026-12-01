# Asterinas 削減のための計測結果（Phase 5 第1段階）

対象: `kernel/asterinas`（v0.19.0、変更なし）、`build/kernel.elf`（`image/build.sh` で生成済み、`pvh_boot` 機能付き・既定機能 `cvm_guest` 付き）。
計測用スクリプトは `scripts/measure/`（`loc.sh`、`boot.sh`、`syscalls.py`）。生ログは `build/measure/`（ignore 済み）に置き、リポジトリには入れていない。
計測環境は KVM なしの QEMU TCG（`-m 1G -smp 1`、dev コンテナ内）。時間は 1 回計測の目安で、ホスト負荷でぶれる（同条件で 25〜34 秒の差を確認）。

## 1. 現状規模

### 1.1 Rust 行数（`*.rs` の `wc -l`、`target/` 除外、テストコードを含む）

| 区分 | 行数 | ファイル数 |
| :-- | --: | --: |
| `kernel/`（全体） | 206,492 | 1,165 |
| うち `kernel/core/src`（コア） | 135,697 | 756 |
| うち `kernel/core/comps`（block/virtio/pci/nvme 等） | 42,040 | 197 |
| うち `kernel/comps`（drm/i8042/simpledrm/uart） | 8,164 | 41 |
| うち `kernel/libs` | 20,567 | 170 |
| `ostd/`（全体） | 53,913 | 302 |
| `osdk/`（ビルドツール、カーネル外） | 10,484 | 66 |

`kernel/core/src` の内訳（大きい順）:

| ディレクトリ | 行数 | | ディレクトリ | 行数 |
| :-- | --: | :-- | :-- | --: |
| `fs`（`fs_impls` 39,351、`vfs` 8,915、`file` 2,896） | 54,080 | | `device` | 8,418 |
| `process` | 17,005 | | `vm` | 7,766 |
| `syscall` | 16,200 | | `util` | 3,532 |
| `net`（`socket` 14,607） | 15,743 | | その他（`thread` `sched` `time` `ipc` 等） | 約 8,000 |

`kernel/core/comps` / `kernel/comps` / `ostd/src` の主なもの:

| 場所 | 行数 | 備考 |
| :-- | --: | :-- |
| `core/comps/mlsdisk` | 13,656 | `aster-core` の依存に無く、リンクされない（Cargo.toml で確認） |
| `core/comps/virtio` | 8,523 | block/console/entropy/filesystem/input/network/socket |
| `core/comps/device` | 4,436 | |
| `core/comps/nvme` | 2,811 | `aster-core` 内で参照するファイルは 1 つ |
| `core/comps/pci` | 2,087 | |
| `core/comps/framebuffer` | 1,620 | |
| `comps/drm` | 5,818 | |
| `comps/i8042` / `comps/uart` / `comps/simpledrm` | 1,543 / 525 / 278 | |
| `libs/aster-bigtcp`（smoltcp ラッパ） | 6,470 | |
| `libs/aster-fuse` | 3,219 | virtiofs 用 |
| `ostd/src/arch` | 21,839 | 全アーキテクチャ分（x86 のみがビルド対象） |
| `ostd/src/mm` | 13,946 | |

`core/src/fs/fs_impls` の内訳:

| FS | 行数 | | FS | 行数 |
| :-- | --: | :-- | :-- | --: |
| ext2 | 10,516 | | ramfs | 2,298 |
| overlayfs | 7,097 | | pseudofs | 1,267 |
| procfs | 5,422 | | sysfs | 1,168 |
| exfat | 4,241 | | devpts | 758 |
| virtiofs | 2,781 | | configfs / devtmpfs / tmpfs | 577 / 543 / 101 |
| cgroupfs | 2,538 | | | |

`core/src/net/socket`: netlink 3,927 / unix 2,993 / vsock 2,975 / ip 2,965 / util 1,404。

リンクされる行数の概算は `kernel` − `mlsdisk` ≒ 19.3 万行 + `ostd` 5.4 万行。他アーキテクチャ用 cfg 分は差し引いていない（未計測）。

### 1.2 バイナリサイズ

| 項目 | 値 |
| :-- | --: |
| `build/kernel.elf`（デバッグ情報込み） | 166,128,736 B（約 158 MiB） |
| `size` の text / data / bss | 20,823,568 / 30,169 / 290,624 B |
| 参考: initramfs（`/init` のみ、hello） | 215,365 B |
| 参考: initramfs（jade-runtime＋app.wasm） | 約 5.2 MB（jade-runtime 静的 musl 15.4 MB を gzip。ADR-014 以降は約 2.1 MB） |

ほぼデバッグ情報（`.debug_*`、`.symtab`、`.strtab`）で、strip して実機に載せるサイズは `size` の約 21 MB が目安。ホストの `strip` はこの ELF を認識しなかったため、strip 後の実サイズは未確認（OSDK の `build.strip_elf = true` で得られるはず。未検証）。

シンボルサイズの粗い内訳（`nm -S`、総計 15.1 MB。ジェネリクスの単相化は `alloc`/`core` に計上されるため、機能別の按分は不正確）:

| 区分 | サイズ | | 区分 | サイズ |
| :-- | --: | :-- | :-- | --: |
| `alloc` + `core` | 7.1 MB | | `aster_virtio` | 0.36 MB |
| `aster_core::fs::fs_impls` | 1.24 MB | | `aster_core::syscall::arch` | 0.22 MB |
| `ostd` | 0.92 MB | | `aster_drm` | 0.12 MB |
| `iced_x86` | 0.53 MB | | `smoltcp` + `aster_bigtcp` | 0.21 MB |
| `aster_core::net::socket` | 0.39 MB | | `aster_nvme` / `tdx_guest` | 0.05 / 0.03 MB |

`fs_impls` 内（重複計上あり）: procfs 0.49 MB、ext2 0.39 MB、overlayfs 0.26 MB、cgroupfs 0.25 MB、exfat 0.20 MB、virtiofs 0.11 MB。`iced_x86` が何のために入っているかは未確認（TDX の MMIO 命令解釈の可能性。未確認）。

### 1.3 起動時間（TCG、1 回計測、`loglevel=warn`）

| 項目 | init-hello（小さい `/init`） | jade-runtime（APP=hello） |
| :-- | --: | --: |
| QEMU 起動 → `[kernel] running /init`（実時間） | 約 4.3〜4.5 s | 約 11.6〜12.4 s |
| → 出力 `Hello ...`（実時間） | 約 4.7〜5.1 s | 約 25〜34 s |

- ゲスト時計では、カーネルのコンポーネント初期化完了が約 0.96 s、`loglevel=info` では runtime 版の initramfs 展開に約 8.4 s（0.96 s → 9.35 s。15 MB の ELF を gunzip）、最初の `/init` の syscall が 10.07 s、`Hello, WASI 0.3!` が 28.3 s。
- つまり runtime 版の時間の大半はカーネル起動ではなく、initramfs の展開と jade-runtime（Wasmtime）の起動。カーネル自体は init まで約 1.6 s（ゲスト時計、init-hello の WARN タイムスタンプ 1.638 s より）。
- tcp-echo は `listen` までゲスト時計で 33.6 s、web-api は 39.1 s（`loglevel=info`、syscall ログ出力のオーバーヘッドを含む）。

### 1.4 メモリ使用量の目安（QEMU `-m`、TCG）

| `-m` | init-hello | jade-runtime（APP=hello） |
| :-- | :-- | :-- |
| 1G | 起動 | 起動 |
| 256M | 起動 | 起動 |
| 192M | 起動 | 未計測 |
| 128M / 64M | 起動せず（シリアル出力が 0 バイト、原因は未調査） | 未計測 |

ゲスト内の実使用量（`/proc/meminfo` 相当）は取得していない（未計測）。上は「起動できる下限の目安」のみ。128M で出力が無い原因が OSTD の初期メモリ要件かどうかは未確認。

## 2. 実際に使われる syscall

方法: `loglevel=info` で起動すると、syscall ごとに `[pid=..][tid=..][id=..][SYS_xxx]` の INFO ログが出ることを確認した（`kernel/core/src/syscall/mod.rs` の `log_syscall_entry!`）。`scripts/measure/boot.sh <case> info` で取得し、`scripts/measure/syscalls.py` で集計。ログは入口のみ（戻り値・引数なし）。init から終了（PID 1 は終了せず sleep）、サーバは 1 回リクエスト（tcp-echo は 1 往復、web-api は `/health` `/time` `/echo`）を処理するまで。

| ケース | 異なる syscall 数 | 総呼び出し数 |
| :-- | --: | --: |
| init-hello（小さい `/init`） | 12 | 20 |
| jade-runtime APP=hello | 24 | 2,736 |
| jade-runtime APP=tcp-echo | 33 | 3,438 |
| jade-runtime APP=web-api | 32 | 4,421 |
| 和集合（init-hello を含む） | 34 | |

和集合（34 個）と各ケースの有無（`x` = 呼ばれた）:

| syscall | hello | tcp-echo | web-api | | syscall | hello | tcp-echo | web-api |
| :-- | :-: | :-: | :-: | :-- | :-- | :-: | :-: | :-: |
| arch_prctl | x | x | x | | mremap | x | x | x |
| brk | x | x | x | | open | x | x | x |
| clock_nanosleep | x | | | | poll | x | x | x |
| close | x | x | x | | read | x | x | x |
| epoll_create1 | x | x | x | | rt_sigaction | x | x | x |
| epoll_ctl | x | x | x | | rt_sigprocmask | x | x | x |
| epoll_pwait | | x | x | | set_tid_address | x | x | x |
| eventfd2 | x | x | x | | sigaltstack | x | x | x |
| fcntl | x | x | x | | write | x | x | x |
| fstat | x | x | x | | getpid | x | x | x |
| getrandom | x | x | x | | mmap / munmap / mprotect | x | x | x |
| memfd_create | x | x | x | | accept4 / bind / listen / socket | | x | x |
| recvfrom / sendto / shutdown / setsockopt | | x | x | | getsockname | | x | |

観察: `clone`/`fork`/`futex`/`execve`/`exit_group` は一度も呼ばれない（jade-runtime は単一スレッドで動き、PID 1 は終了しない）。`mmap`/`munmap` の呼び出しが大半（hello で 1,349/1,333 回）。init-hello 単体の 12 個は musl の起動処理が主。

## 3. syscall の実装数と使用率

登録表は `kernel/core/src/syscall/arch/x86.rs`（`impl_syscall_nums_and_dispatch_fn!`）。x86_64 で **245 個**。ディスパッチ表は 1 つのマクロ列挙で、個別の feature/cfg は無い。他アーキテクチャ用は別ファイル（arm/riscv/loongarch/generic）。

使用率: 34 / 245 = **13.9%**（jade-runtime の 3 アプリ＋init-hello の和集合）。未使用は 211 個。

| カテゴリ | 登録数 | 使用 | 未使用 | 主な未使用 |
| :-- | --: | --: | --: | :-- |
| ファイル/FS（open 系、stat 系、dup、pipe、fcntl、ioctl、inotify 等） | 84 | 7 | 77 | `*at` 系、stat/lstat、getdents、rename、unlink、inotify、pipe、dup、ioctl |
| マウント/新マウント API | 7 | 0 | 7 | mount、umount2、fsopen、fsmount、move_mount |
| xattr | 12 | 0 | 12 | 全部 |
| メモリ | 7 | 5 | 2 | msync、madvise |
| シグナル | 14 | 3 | 11 | kill、tkill、signalfd、pidfd_send_signal、rt_sigreturn |
| プロセス/スレッド | 27 | 3 | 24 | clone、fork、execve、wait4、futex、prctl、unshare、setns |
| 資格情報/ケイパビリティ | 18 | 0 | 18 | getuid 系、setuid 系、capget、capset |
| スケジューラ/優先度/rlimit | 20 | 0 | 20 | sched_*、prlimit64、getrusage |
| 時間/タイマ | 15 | 1 | 14 | clock_gettime、nanosleep、timer_*、timerfd_* |
| イベント多重化 | 12 | 5 | 7 | select、ppoll、epoll_wait、eventfd |
| ネットワーク | 17 | 9 | 8 | connect、accept、sendmsg、recvmsg、socketpair |
| SysV IPC | 4 | 0 | 4 | semget、semop、semctl、semtimedop |
| ptrace | 1 | 0 | 1 | ptrace |
| システム/その他 | 7 | 1 | 6 | uname、sysinfo、reboot 等 |
| 合計 | 245 | 34 | 211 | |

注意（ここでの「未使用」は WASI ランタイム 3 アプリの範囲）:
- Mesa/Vulkan、動的リンク、スレッド（`clone`/`futex`）、ptrace 系が加わると使用数は大きく増える。jade-runtime をスレッド化（Wasmtime の並列コンパイル等）した場合も同様。
- `getuid`/`clock_gettime` 等は libc が vDSO や既定値で済ませている可能性があるが、未呼び出しでも ABI 互換のため残す価値があるものが多い。
- 呼ばれなかった syscall の削除は、`syscall` 実装自体（16,200 行）より、それが引き込む FS/ネット/プロセス機能の方が効果が大きい。表の削除だけでは、FS や socket の実装本体は他の経路（procfs など）から参照されて残る可能性がある（未確認）。

## 4. 機能の棚卸し

### 4.1 ファイルシステム（`core/src/fs/fs_impls/mod.rs`、すべて無条件で `init()` される）

| FS | 行数 | 本構成での必要性 | 備考 |
| :-- | --: | :-- | :-- |
| ramfs / tmpfs | 2,298 / 101 | initramfs の展開先として必要 | `memfd_create`（runtime が使用）も ramfs |
| devtmpfs | 543 | 必要（デバイスノード。`/dev/dri` もここ） | |
| procfs | 5,422 | 未使用（runtime は `/proc` を開かない。Mesa は `/proc/self` や `/sys` を読む可能性あり、未確認） | `/proc/filesystems` 等 |
| sysfs | 1,168 | Mesa のデバイス列挙（`/sys/class/drm` 等）で必要になる可能性あり（未確認） | |
| devpts | 758 | 未使用（pty/シェル用） | |
| pseudofs（pipefs/sockfs/nsfs） | 1,267 | pipe/socket のため必要 | |
| ext2 | 10,516 | 未使用（block デバイスのルート用） | `SUPPORTED_ROOTFS_TYPES` は ext2 のみ |
| exfat | 4,241 | 未使用 | |
| overlayfs | 7,097 | 未使用 | |
| virtiofs | 2,781（＋fuse 3,219） | 未使用 | |
| cgroupfs / configfs | 2,538 / 577 | 未使用 | |

### 4.2 デバイス/ドライバ

| 種別 | 実装 | 本構成での使用 |
| :-- | :-- | :-- |
| virtio（PCI） | block、console、entropy、filesystem、input、network、socket（vsock） | 起動ログで見つかったのは Network のみ（QEMU 構成による）。他は init のコードのみ |
| virtio-gpu | **無し**（`Gpu = 16` のデバイス種別の列挙のみ。ドライバ無し） | — |
| NVMe | `aster-nvme`（MSI-X 対応） | 未使用 |
| PCI | `aster-pci`（ECAM、capability。MSI-X の記述が `pci/src/arch/x86` にある。動作は未確認） | 必要（GPU も PCI） |
| 入力 | i8042（PS/2）、virtio-input、evdev | 未使用（起動ログに登録は出る） |
| 表示 | framebuffer、simpledrm（ブートフレームバッファ）、`/dev/fb` | QEMU では「Framebuffer not found」で未初期化 |
| シリアル | uart（NS16550A）、virtio-console | 必要（シリアルコンソール） |
| IOMMU | `ostd` 内（DMA/割り込みリマッピング） | 起動ログは `NoIommu`（QEMU 設定） |
| TDX | `tdx-guest`、`/dev/tdx_guest` | 未使用 |
| 他 | tty/pty、hwrng、mem、null/zero 等 | tty はシリアルで必要 |

### 4.3 ネットワーク

| 項目 | 内容 |
| :-- | :-- |
| スタック | smoltcp を `aster-bigtcp` で包む（6,470 行）。IP 固定 10.0.2.15/24（ADR-009） |
| ソケット | ip（TCP/UDP）2,965、unix 2,993、vsock 2,975、netlink 3,927。使用は TCP のみ |
| ルート/iface | 602 / 302 行 |

### 4.4 ビルド設定で外せるもの

Cargo features は少数のみ。`kernel/core`・`ostd` の features は `cvm_guest`（既定）、`coverage`、`pvh_boot`、`riscv_sv39_mode`、（logger の）`log_color` だけ。ソース中の `cfg(feature = ...)` もこれらのみ。ファイルシステム、ドライバ、ネット、syscall に対する feature は**無い**。

| 項目 | 設定だけで外せるか | 効果 |
| :-- | :-- | :-- |
| TDX（`cvm_guest`、既定で有効） | `--no-default-features` で外せるはず（`image/build.sh` は未指定。未検証） | 小（`tdx_guest` 約 30 KB、`/dev/tdx_guest`） |
| `mlsdisk` | 既に外れている（`aster-core` の依存に無い） | 0（既にリンクされない） |
| デバッグ情報 | OSDK `build.strip_elf = true`（microvm スキーム）または strip | ELF 166 MB → 約 21 MB（未検証。ロード後のメモリには影響なし） |
| ログレベル | カーネルコマンドライン `loglevel=` | 実行時のみ |
| FS・ドライバ・ソケット・syscall 個別 | **設定では外せない**（Cargo の依存削除＋ソース編集が必要） | — |

コード編集を要するが機械的に外しやすいもの（参照ファイル数による目安）: `aster_nvme`（参照 1 ファイル）、`aster_fuse`（10 ファイル、virtiofs と一緒に）、ext2/exfat/overlayfs/cgroupfs/configfs/virtiofs（`fs_impls/mod.rs` の `mod` と `init()` を削る）。結合が強いもの: `aster_systree`（34 ファイル）、`aster_bigtcp`（32 ファイル）、`aster_block`（18 ファイル。ext2 を外すと残りは virtio-blk 周辺のみ）。

## 5. Mesa/Vulkan 観点の DRM の現状

`kernel/comps/drm`（5,818 行）と `simpledrm`（278 行）。

| 項目 | 現状（ソース確認） |
| :-- | :-- |
| ノード | `/dev/dri/cardN`（primary）と `/dev/dri/renderD(128+N)`（render）を devtmpfs に作る枠組みがある（`minor.rs`）。render ノードは `DrmFeatures::RENDER` を持つデバイスのみ |
| 実装済み ioctl（25 個） | VERSION、GET_UNIQUE、GET_MAGIC、AUTH_MAGIC、GEM_CLOSE、GET_CAP、SET_CLIENT_CAP、SET_MASTER、DROP_MASTER、MODE_{CREATE,MAP,DESTROY}_DUMB、GETRESOURCES、GETCRTC、SETCRTC、GETENCODER、GETCONNECTOR、GETPROPERTY、GETPROPBLOB、ADDFB、RMFB、DIRTYFB、GETPLANERESOURCES、GETPLANE、OBJ_GETPROPERTIES |
| ドライバ | simpledrm のみ（ブートフレームバッファ。QEMU 起動では「boot framebuffer is unavailable」で失敗する）。**virtio-gpu 無し**。GPU 固有（ドライバ ioctl 0x40 番台以降）は無し |
| mmap | GEM の fake mmap offset 方式（Linux の VMA マネージャ相当）で `/dev/dri` の mmap に対応。デバイス MMIO（BAR）をユーザー空間へ mmap する経路の有無は未確認 |
| PRIME / dma-buf | **未実装**。`GET_CAP(PRIME)` は 0 を返し、`PRIME_HANDLE_TO_FD`/`FD_TO_HANDLE` は TODO コメントのみ。Linux の dma-buf（`dma_buf` fd）も無し（`virtio/dma_buf.rs` は virtio の DMA バッファで別物） |
| 同期 | `SYNCOBJ`/`SYNCOBJ_TIMELINE` は機能フラグのみで ioctl は無し。sync_file、fence は未確認（grep で該当無し） |
| KMS | レガシー KMS（SETCRTC、ADDFB、DIRTYFB）あり。ATOMIC、PAGE_FLIP、SETPROPERTY、cursor、gamma、WAIT_VBLANK は無し |
| 不足の概算 | Mesa（Vulkan のレンダリング側）に必要な物として、GEM_OPEN/FLINK、PRIME、syncobj 系、（NVK 向けに）nouveau/nova 系のドライバ ioctl（VM_INIT/VM_BIND/EXEC 等）、GPU 割り込み・DMA・MSI-X、sysfs の PCI 情報（`/sys/dev/char`、`/sys/class/drm`）、`dlopen` 用の動的リンクが無い。Linux の drm.h/drm_mode.h の ioctl 総数との正確な比較は未実施 |
| 周辺基盤 | PCI（MSI-X、`aster-nvme` の `msix.rs` が先例）、DMA（`dma-pool`）、IOMMU は ostd にあり、PCI GPU ドライバを載せる土台はある。BAR の mmap、firmware ロード（GSP）は未確認 |

## 6. 削減候補と優先順位（効果の大きい順）

| # | 候補 | 削減量の目安 | 難度 |
| :-- | :-- | :-- | :-- |
| 1 | ext2/exfat/overlayfs/virtiofs(＋fuse)/cgroupfs/configfs/devpts の削除 | 約 3 万行（`fs_impls` の約 4 分の3）、シンボル約 1 MB | 低〜中（`mod`/`init` を削る。mount 系 syscall と block 層に波及） |
| 2 | procfs（Mesa の参照先を確認してから） | 5.4 千行、約 0.5 MB | 中（`/proc/self` 等を要求するランタイム・Mesa が無いか確認） |
| 3 | socket のうち netlink/vsock/（必要なら unix） | 約 7〜10 千行 | 中（netlink は Mesa や libdrm が使う可能性は低いが未確認） |
| 4 | ビルド時の strip（デバッグ情報除去） | ELF 166 MB → 約 21 MB | 低（設定のみ。ただしコード量は変わらない） |
| 5 | NVMe、virtio（block/fs/input/socket/console 以外）、i8042、framebuffer/simpledrm | 約 1 万行 | 低〜中（コンポーネント単位で独立） |
| 6 | 未使用 syscall の表からの削除（211 個） | syscall 層 16 千行のうち一部。連動で FS/process 機能も削れる | 中〜高（ABI 互換を残す方針と衝突。Vulkan/Mesa の要件確定後） |
| 7 | TDX（`--no-default-features`） | 約 30 KB | 低 |

方針影響: 全体約 25 万行のうち、FS・ソケット・補助ドライバの削除で合わせて約 5 万行（約 2 割）が削れる見込み。コア（`process` 17 千、`vm` 7.8 千、`ostd` 54 千、`syscall` の基盤）は削れる余地が小さい。

## 7. リスク

| リスク | 内容 |
| :-- | :-- |
| 「削れるものが少ない」可能性 | Asterinas には細粒度の feature が無く、削減は `Cargo.toml`/`mod`/`init` の手編集になる。コア（ostd＋process＋vm＋syscall 基盤）は全体の約 4 割で、ほぼ削れない。削減は最大でも 2〜3 割程度と見込む。この規模では、パッチ管理（`kernel/patches/`）か fork かの判断が重い割に効果は小さく、撤退条件（そのまま使う）を考える価値がある |
| 時間・サイズの支配要因 | 起動時間とサイズの大半はカーネル本体ではなく、initramfs の展開（15 MB の静的 jade-runtime）とデバッグ情報。カーネルを削っても起動時間はほぼ変わらない（カーネル init まで約 1.6 s） |
| syscall 使用率の過小評価 | 計測対象は WASI ランタイム（単一スレッド）のみ。Mesa/Vulkan（スレッド、`futex`、`dlopen` 用の `openat`/`mmap`/`stat`、`/sys` と `/proc` 参照、`eventfd`、`sched_*`）が入ると 34 個を大きく超える。削減方針は Mesa 要件の計測後に確定すること |
| 結合 | `aster_systree`（34 ファイル）、`aster_bigtcp`（32 ファイル）等は多数のファイルから参照され、単純には外せない。procfs/sysfs を外すと systree 経由の機能が連鎖して壊れる可能性（未確認） |
| 追従 | Asterinas 本体の更新（現在 v0.19.0）に対し、削減パッチの再適用コストが発生する。DRM は直近で急速に変化している（`comps/drm` は新規の枠組み） |
| 計測の限界 | TCG・1 回計測で時間のぶれが大きい。メモリはゲスト内の実使用量を取っていない。128M で起動しない原因は未調査。`strip` 後サイズ、`--no-default-features` のビルド可否は未検証 |

## 付録: 再現手順

```
scripts/measure/loc.sh                                 # 行数
scripts/measure/boot.sh <init-hello|hello|tcp-echo|web-api> [loglevel]   # build/measure/<case>.log
QEMU_MEM=256M scripts/measure/boot.sh hello warn       # メモリ下限の目安
python3 -I scripts/measure/syscalls.py                 # syscall 集計（info ログが必要）
```

前提: docker デーモンが動作していること、`image/build.sh` を実行済みで `build/kernel.elf`、`build/<app>.wasm`、runtime と image/hello の musl バイナリがあること。`build/kernel.elf` と `build/initramfs.cpio.gz` は変更しない（`build/measure/` に別の initramfs を作る）。
