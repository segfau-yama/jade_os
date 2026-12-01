# G1 結果: Mesa lavapipe を Asterinas v0.19.0 で動かす

実施日: 2026-12-01。カーネル（`kernel/asterinas`、v0.19.0）は変更していない。環境は KVM なしの QEMU TCG（`-smp 1`、dev コンテナ内）。時間は 1 回計測の目安。未確認は未確認と書く。

## 1. 結論

| 項目 | 結果 |
| :-- | :-- |
| `vulkaninfo --summary` が llvmpipe を列挙して終了 | 達成（終了コード 0、`deviceName = llvmpipe (LLVM 22.1.3, 256 bits)`、`driverID = DRIVER_ID_MESA_LLVMPIPE`、`apiVersion = 1.4.354`） |
| `vulkaninfo`（全項目、1,476 行）が終了コード 0 で終了 | 達成 |
| 計算・描画テスト（vkcube、compute 等） | 未実施（vulkan-tools に計算テストがなく、`vulkaninfo` のみで実施。実際に compute shader を実行して LLVM の JIT 実行を確認した訳ではない） |
| カーネル変更 | 不要だった（回避策もユーザー空間側は XDG_RUNTIME_DIR のみ） |
| GPU_PLAN.md G1 の完了条件（Mesa のユーザー空間要件の洗い出し、リンク方式の判断材料） | 要件の洗い出しは完了。リンク方式は示唆まで（3 節）。最終決定は ADR で行う |

## 2. 構成

| 項目 | 内容 |
| :-- | :-- |
| libc | musl（Alpine 3.24、musl 1.2.6）。glibc 系は試していない。理由: Alpine の `mesa-vulkan-swrast` が取得でき、既存ランタイムも musl のため |
| パッケージ | `mesa-vulkan-swrast` 26.1.6、`vulkan-loader` 1.4.347、`vulkan-tools` 1.4.347、`busybox` 1.37.0、`llvm22-libs` 22.1.3（依存）ほか計 33 パッケージ（一覧は `build/mesa/packages.txt`） |
| 取得方法 | `docker run alpine:latest` で `apk --root build/mesa/rootfs add ...`（`image/mesa/rootfs.sh`）。HTTPS_PROXY と CA を渡して dl-cdn.alpinelinux.org から取得 |
| ルート合計 | 259 MB（展開後）。initramfs（gzip -9）91 MB |
| init | `image/mesa/init`（busybox sh）。proc・sysfs を mount し `vulkaninfo --summary`、続いて `vulkaninfo` を実行 |
| ICD | `/usr/share/vulkan/icd.d/lvp_icd.x86_64.json`（`/usr/lib/libvulkan_lvp.so` を指す）。環境変数での ICD 指定は不要だった |

主なファイルサイズ:

| ファイル | サイズ |
| :-- | --: |
| `libLLVM.so.22.1` | 183 MB |
| `libgallium-26.1.6.so` | 42 MB |
| `libvulkan_lvp.so` | 14 MB |
| `libstdc++.so.6.0.34` | 2.7 MB |
| `libvulkan.so.1.4.347`（ローダ） | 0.6 MB |
| `vulkaninfo` | 0.65 MB |
| `ld-musl-x86_64.so.1` | 0.67 MB |
| `busybox` | 0.8 MB |

実行時のロード経路: `vulkaninfo` が `libvulkan.so.1` に動的リンクされ、ローダが ICD JSON を読み、`dlopen` で `libvulkan_lvp.so` を開く。`libvulkan_lvp.so` は `libgallium` と `libLLVM` を動的リンクしている（`dlopen` が musl のローダで動いた）。

## 3. 必要になったカーネル機能・syscall

`loglevel=info` の `[SYS_xxx]` ログで観測した syscall（成功の可否はログに出ないため、最終結果が成功であることで確認）。

| 区分 | syscall・機能 | 備考 |
| :-- | :-- | :-- |
| メモリ | `mmap` 約 1,250 回、`munmap` 約 950 回、`mprotect` 56、`madvise` 2、`brk` | 動的ローダと LLVM のロード、JIT のコード領域。巨大な共有ライブラリの mmap が動作 |
| ファイル | `open` 179、`stat` 51、`fstat`、`access`、`readlink`、`getdents64`、`lseek`、`read`、`fcntl`、`flock`、`mkdir`、`rename` | ICD JSON の探索、ライブラリ検索、シェーダキャッシュ（mkdir・rename・flock） |
| 共有メモリ | `memfd_create`、`ftruncate`、`fallocate` | 各 1 回。いずれも動作 |
| スレッド | `clone` 2、`futex` 64、`set_tid_address`、`sched_getaffinity`、`sched_setaffinity`、`sched_setscheduler`、`setpriority`（lavapipe のワーカースレッド） | 動作 |
| プロセス | `fork`、`execve`、`wait4`、`exit_group`（busybox init が子を起動） | 動作 |
| その他 | `rt_sigaction`、`rt_sigprocmask`、`sysinfo`、`uname`、`getrandom`、`prctl`、`arch_prctl`、`getuid` 系、`getcwd` | 動作 |
| `/proc`・`/sys` | init で `mount -t proc` と `mount -t sysfs` が終了コード 0 | Mesa が実際に読んだパスは未確認（ログに引数が出ない） |

カーネルが出した警告（動作に影響なし）:

| 警告 | 回数（`vulkaninfo` 1 回あたり） | 内容 |
| :-- | --: | :-- |
| `Unimplemented syscall number: 324` | 2 | `membarrier`（x86_64 の 324）。ENOSYS で続行。呼び出し元は未特定（musl のランタイムとみられるが未確認） |
| `unsupported clone flags: CLONE_DETACHED` | 2 | スレッド生成時。無視されて続行 |
| `CLONE_SYSVSEM is not supported now` | 2 | 同上 |

## 4. 必要だったユーザー空間の回避策

| 回避策 | 理由 | 必須か |
| :-- | :-- | :-- |
| `XDG_RUNTIME_DIR=/tmp` | 未設定だと vulkaninfo が `XDG_RUNTIME_DIR is invalid or not set` と表示する | 警告のみ（なくても終了コード 0。DISPLAY 未設定の警告も出るが無視） |
| `mount -t proc` と `mount -t sysfs` を init で実行 | Mesa や LLVM が `/proc`・`/sys` を参照する可能性に備えた | 必須かは未確認（なしでの実行は試していない） |
| busybox のアプレットを `/bin` にシンボリックリンク（`busybox --install -s`） | シェルと mount のため | initramfs 作成の都合 |

`LP_NUM_THREADS` 制限、`/proc`・`/sys` の空ファイル配置、ICD の環境変数指定は、いずれも不要だった。

## 5. 残った不足（カーネル側）

| 項目 | 影響 | 優先度の目安 |
| :-- | :-- | :-- |
| `membarrier`（324）未実装 | 現状は ENOSYS で動く。呼び出し元と、無いことの副作用は未確認 | 低 |
| `CLONE_DETACHED`、`CLONE_SYSVSEM` 未対応 | 警告のみ。スレッド生成は成功 | 低 |
| initramfs の展開が遅い（TCG で約 160 秒） | 起動時間の大半。KVM では未計測 | 中（GPU 実機検証では KVM を使うか、ルートを virtio-blk 等に移す） |
| compute・描画の実行 | 未検証。JIT で生成したコードの実行、スレッド間の同期、`vkQueueSubmit` 相当は `vulkaninfo` では限定的にしか使われない | 中。G2 の前に簡単な compute テスト（自前の小さなプログラム）を足す価値がある |

## 6. リンク方式への示唆

| 論点 | 観測 | 示唆 |
| :-- | :-- | :-- |
| 動的リンクと `dlopen` | musl の動的ローダ、`libvulkan.so` による ICD の `dlopen`、`libvulkan_lvp` から `libgallium`・`libLLVM`（計 240 MB 超）のロードが動いた | Asterinas 側に動的リンクの障害はない。ADR-012 の留意点 (1)（`dlopen` で動かない可能性）は、少なくとも lavapipe では当たらなかった |
| ランタイム（静的 musl の jade-runtime） | 現状は静的リンク。Mesa 側は動的リンク | 案 A: ランタイムを動的リンク（musl）にして Alpine 相当の共有ライブラリ構成にする。案 B: Mesa を静的化する。Mesa の Vulkan ICD は `libvulkan` ローダ経由の `dlopen` が標準で、静的化は標準の経路から外れる。G1 の結果は案 A を支持する |
| 別プロセス構成 | 動的リンクの Mesa を別バイナリ（例: 描画サービス）にし、ランタイムと IPC で連携する選択肢もある | 未検討。設計は G4 とあわせて決める |
| サイズ | 実機 GPU（NVK 等）では libLLVM は不要で、ルートはかなり小さくなる見込み（未検証） | lavapipe は検証用と割り切る |

## 7. メモリと起動時間（TCG、1 回計測）

| 条件 | 結果 |
| :-- | :-- |
| `-m 3G`、`loglevel=info` | 成功。init 開始まで約 172 秒、`vulkaninfo --summary` は約 35 秒、全項目の `vulkaninfo` は約 15〜20 秒 |
| `-m 1G`、`loglevel=warn`（既定） | 成功。init 開始まで約 164 秒、`vulkaninfo --summary` は約 25 秒、全項目は約 14 秒、init 終了まで約 207 秒 |
| `-m 512M`、`loglevel=warn` | 成功（全項目の `vulkaninfo` まで終了コード 0）。init 終了まで約 196 秒。256M 以下は未試験（initramfs の展開だけで約 350 MB 要るとみられる） |

init 開始までの時間の大半は、initramfs（gzip 91 MB、展開後 259 MB）の展開とみられる（未分離）。KVM での時間は未計測。

## 8. 再現手順

| 手順 | コマンド |
| :-- | :-- |
| 作成（`build/mesa/rootfs` と `build/initramfs.cpio.gz`。`build/kernel.elf` が既にあればカーネルの再ビルドはしない） | `INIT=mesa image/build.sh` |
| 実行と判定 | `INIT=mesa EXPECT='mesa-init: done' scripts/test.sh`（既定の期待文字列は `llvmpipe`、タイムアウト 1800 秒） |
| メモリ・ログレベル | `QEMU_MEM=3G KERNEL_LOGLEVEL=info` を環境変数で渡す |
| 生成物の場所 | `build/` 配下のみ（`.gitignore` 済み）。ルートを作り直すときは `build/mesa` を削除 |
| 別の INIT へ戻る | `INIT=runtime APP=hello make build` で initramfs を作り直す（`make test` も同条件で PASS を確認済み） |

変更・追加したファイル: `image/mesa/rootfs.sh`、`image/mesa/init`、`image/mkinitramfs.sh`（ディレクトリ入力に対応）、`image/build.sh`、`scripts/lib.sh`（`INIT=mesa`、`QEMU_MEM`、`KERNEL_LOGLEVEL`、`default_timeout`）、`scripts/test.sh`（既定タイムアウトを `default_timeout` に）。
