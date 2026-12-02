# UEFI 起動と simpledrm による画面描画（初回確認）

作成日: 2026-12-02。対象は Asterinas v0.19.0（パッチなし）、QEMU 10.2.1（dev イメージ内、TCG、KVM なし）。「確認済み」はこの環境で実行した事実。「未確認」「推測」は実行していない。

## 1. 結果

| 項目 | 結果 |
| :-- | :-- |
| UEFI（OVMF）で Asterinas が起動 | 確認済み |
| GOP のフレームバッファがカーネルに渡り simpledrm が登録される | 確認済み（`/dev/dri/card0` を open でき、シリアルに simpledrm の WARN なし。`loglevel=warn`） |
| ゲストのプログラム（`image/fb-demo`）が KMS で画面全体に描画 | 確認済み（1280x800、シリアルに `fb-demo: drawn 1280x800`） |
| QEMU のスクリーンショットでピクセル検査 | 確認済み（5 点が期待色。`INIT=fb BOOT=uefi make test` が PASS） |
| カーネルの変更 | なし（`kernel/patches/` は空のまま、サブモジュールは clean） |
| 実機（UEFI）での動作 | 未確認 |

## 2. 採用した起動方式

| 項目 | 内容 |
| :-- | :-- |
| 方式 | OSDK の `--boot-method=vmm-direct --grub-boot-protocol=linux`（Linux x86 boot protocol の bzImage、EFI handover 版）。GRUB は使わない |
| 選んだ理由 | Asterinas の `linux-bzimage-setup`（`ostd/libs/linux-bzimage/setup/src/x86/amd64_efi/efi.rs`）が EFI スタブとして GOP から `screen_info`（lfb_base、幅、高さ、32bpp）を作り、`ostd` の linux_boot が framebuffer 引数として渡す（ソース確認）。GRUB ISO は ADR-003 の通り TCG で「no suitable video mode found」で失敗していた |
| ビルド | `BOOT=uefi`（`image/build.sh`）。出力は `build/kernel.bzimage`（約 166 MB、未 strip）。PVH の `build/kernel.elf` とは別ファイル |
| 既存経路 | 既定は `BOOT=pvh`（変更なし）。`INIT=hello`、`INIT=runtime APP=hello`、`INIT=runtime APP=web-api` の `make image && make test` は PASS（確認済み） |
| initramfs | PVH と同じ `-initrd build/initramfs.cpio.gz`（OVMF の QEMU カーネルローダが渡す） |
| 試していない方式 | `linux-efi-pe64`（`tools/qemu_args.sh` に名前はある。osdk 側の対応は未調査）、`grub-qcow2`。handover で動いたため調べていない |

## 3. QEMU の引数（BOOT=uefi で PVH 経路に対する差分）

| 引数 | 意味 |
| :-- | :-- |
| `-bios /root/ovmf/release/OVMF.fd` | dev イメージ内の OVMF |
| `-vga std` | GOP の元になる bochs 系 VGA。これが無いと GOP が無く framebuffer が無くなる（推測。無し構成は試していない） |
| `-kernel build/kernel.bzimage` | `kernel.elf` の代わり |
| `-qmp unix:build/qmp.sock,server=on,wait=off` | スクリーンショット用。build/ はコンテナにマウント済みのためホストから届く |
| 共通 | `-machine q35,kernel-irqchip=split -accel tcg -cpu Icelake-Server,+x2apic -m 1G -smp 1 -display none -serial stdio`、`-append "earlycon console=ttyS0 loglevel=warn"`（変更なし） |

「no suitable video mode found」は GRUB 側のエラーで、この経路は GRUB を通らないため再現しない。GRUB 経路で `-vga std` が効くかは未確認。

## 4. 画面と simpledrm

| 項目 | 値 |
| :-- | :-- |
| 解像度 | 1280x800（OVMF の既定が決めた GOP モード。`fb-demo` がコネクタのモードから取得。OVMF の解像度設定は触っていない） |
| ピクセル形式 | XRGB8888（simpledrm は BGR+reserved の GOP を XRGB8888 に対応付ける。他の GOP 形式は EFI スタブ側で拒否または simpledrm が警告付きで XRGB8888 と仮定する） |
| simpledrm の書き込み経路 | shadow buffer 方式。SETCRTC で shadow からブートフレームバッファへコピーされる（ソース確認、動作確認済み） |
| 起動時の画面 | カーネルのフレームバッファコンソール（ロゴ等）が出る。fb-demo が SETCRTC で上書きする |

## 5. 使えた ioctl（`image/fb-demo`、静的 musl、`INIT=fb`）

| 順 | ioctl | 結果 |
| :-- | :-- | :-- |
| 1 | `MODE_GETRESOURCES`（2 回: 個数、ID 配列） | OK |
| 2 | `MODE_GETCONNECTOR`（2 回: 個数、モード配列） | OK（モードは 1 つ） |
| 3 | `MODE_CREATE_DUMB`（32bpp） | OK |
| 4 | `MODE_ADDFB`（bpp 32、depth 24。ADDFB2 は Asterinas に無い） | OK |
| 5 | `MODE_MAP_DUMB` + `mmap` | OK |
| 6 | `MODE_SETCRTC` | OK（SET_MASTER の呼び出しは不要だった） |

描画は模様（左半分が赤、右半分が青、中央の縦横中央半分が白）。検査は `scripts/fb-check.py`（QMP の `screendump` で PPM を取り、左上・左下が赤、右上・右下が青、中心が白かを判定。PIL があれば PNG も保存）。保存先は `build/screenshot.ppm` / `build/screenshot.png`、残した 1 枚は `docs/images/uefi-fb-first.png`（4 KB）。

## 6. 所要時間（TCG、この環境、1 回ずつ）

| 項目 | 時間 |
| :-- | :-- |
| `make image`（カーネル再利用、initramfs と fb-demo のみ） | 約 14 秒 |
| `make test`（QEMU 起動から PASS まで） | 約 10〜12 秒 |
| カーネルの初回ビルド（bzImage 用の setup crate を含む） | 未計測（数分） |

## 7. 実機（UEFI）へ持っていくときの注意

| 項目 | 内容 | 確度 |
| :-- | :-- | :-- |
| 配置 | bzImage は EFI handover 形式で、`support_efi_boot: false`（osdk のメタデータ）。実機では PE として直接起動できない可能性が高い。ブートローダ（GRUB、systemd-boot 等）か、`linux-efi-pe64` 相当を使う必要がある | 推測（実機・他方式とも未試験） |
| GOP の形式 | 実機の GOP が BGR 以外（RGB reserved など）だと EFI スタブが拒否し framebuffer 無しになる、または simpledrm が形式を誤認する可能性。XRGB8888 を前提に描いているため色が入れ替わりうる | ソース確認 + 推測 |
| 解像度 | モード選択はファームウェア任せ。fb-demo はコネクタのモードを使うため解像度に依存しない | 確認済み（QEMU のみ） |
| 画面の所有 | SETCRTC 後も表示を保つため fb-demo は fd と mmap を保持して終了しない | 確認済み（QEMU） |
| 更新 | 画面の更新は SETCRTC（または DIRTYFB）が必要。書き込みだけでは shadow buffer のままで画面に出ない可能性がある（コードからの推測、未検証） | 推測 |
| キャッシュ | 実機のフレームバッファは write-combining にしないと遅い可能性（Asterinas の扱いは未確認） | 推測 |
| 入力 | 未確認（ADR-016 の通り） | 未確認 |

## 8. 再現手順

```
INIT=fb BOOT=uefi make image
INIT=fb BOOT=uefi make test    # build/screenshot.{ppm,png}、build/logs/ にシリアルログ
```
