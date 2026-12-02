# 入力デバイス（キーボード・ポインタ）

QEMU 上の Asterinas v0.19.0 で、ゲストのプログラムに入力が届くかを調べた結果。確認用プログラムは `image/input-probe`（`INIT=input`）、自動テストは `INIT=input make test`（`BOOT=pvh` と `BOOT=uefi` の両方で PASS）。

## 1. Asterinas の入力サポート（ソース調査）
| 項目 | 内容 |
| :-- | :-- |
| 入力フレームワーク | `kernel/comps/input`（`aster_input`）。デバイスを登録し、ハンドラへイベントを配る |
| ユーザー空間への口 | `/dev/input/eventN`（evdev 互換、`kernel/src/device/evdev`）。`struct input_event` を read / poll で読める |
| 対応 ioctl | EVIOCGVERSION / GID / GNAME / GPHYS / GUNIQ / GBIT / GKEY / GLED / GSW / SCLOCKID |
| 対応イベント種別 | EV_SYN, EV_KEY, EV_REL のみ。EV_ABS は GBIT が空ビットマップを返す（未対応） |
| i8042（PS/2） | キーボードとマウス。`i8042_keyboard` / `i8042_mouse` |
| virtio-input | キーボードとマウス（KEY と REL のみ。EV_ABS は読まない）。`map_to_key_code` に載っていないコード（BTN_LEFT=272 など）は捨てる |
| USB | USB スタックなし（xHCI/HID のコンポーネントがない） |

## 2. QEMU 構成の試験結果（実測）
各構成で `input-send-event`（QMP）により 'a' の押下/解放、相対移動 (+5,+3)、左ボタンの押下/解放を送った。

| 構成 | 認識 | 届いたイベント | 判定 |
| :-- | :-- | :-- | :-- |
| (a) 既定の PS/2（追加なし） | `i8042_keyboard`, `i8042_mouse` | キー（30 の押下/解放）、REL_X/REL_Y、BTN_LEFT（272）の押下/解放、各 SYN_REPORT | 全部届く。採用 |
| (b) `-device virtio-keyboard-pci -device virtio-mouse-pci` | `QEMU Virtio Keyboard`, `QEMU Virtio Mouse`（PS/2 も併存） | キー、REL_X/REL_Y、SYN は届く。ボタン（BTN_LEFT）は届かない（カーネルが捨てる） | 一部のみ |
| (b') 上に `-device virtio-tablet-pci` を追加 | `QEMU Virtio Tablet`（`evbits` は KEY/REL のみに見える） | QMP のキー/マウスイベントが届かなかった（QEMU が後から登録されたデバイスへ配るため。タブレットは ABS のみでカーネルが捨てる） | 使えない |
| (c) `-device qemu-xhci -device usb-kbd -device usb-tablet` | USB デバイスは `/dev/input` に出ない | PS/2 マウスへの相対移動・ボタンのみ（キーは USB キーボードへ行き失われる） | 使えない（USB 非対応） |

採用: 追加引数なし（QEMU 既定の PS/2）。`scripts/lib.sh` の変更は、`-qmp unix:build/qmp.sock` を PVH にも付けただけ（UEFI は既存）。

## 3. 使えたイベント
| 項目 | 値 |
| :-- | :-- |
| 構造体 | x86_64 の `struct input_event`: tv_sec(i64), tv_usec(i64), type(u16), code(u16), value(i32) = 24 バイト |
| キー | EV_KEY(1)、code は Linux のキーコード（'a' = KEY_A = 30）、value 1=押下 / 0=解放（オートリピート 2 は未確認） |
| マウス移動 | EV_REL(2)、REL_X=0 / REL_Y=1、value は符号付きの差分（実測 +5, +3） |
| マウスボタン | EV_KEY、BTN_LEFT=272（i8042 のみで確認。他ボタン・ホイールは未確認） |
| 区切り | 各まとまりの後に EV_SYN(0) SYN_REPORT(0)。UI は SYN_REPORT 単位で処理する |
| 値の出典 | `linux/input-event-codes.h`（KEY_A=30, REL_X=0, REL_Y=1, BTN_LEFT=0x110=272）。`scripts/test.sh` にハードコード |

## 4. 座標系・キー配列
| 項目 | 内容 |
| :-- | :-- |
| 座標系 | 相対のみ（REL_X/REL_Y）。絶対座標（タブレット、EV_ABS）は未対応。ポインタの位置と画面端での制限は UI アプリが管理する |
| キー配列 | カーネルはキーコードだけを渡す。文字への変換（レイアウト、Shift、IME）はユーザー空間 |

## 5. 示唆
- ゲストの UI アプリは `/dev/input/event*` を全て開いて poll し、KEY と REL の SYN_REPORT 単位のイベント列を受ける形にする。入力の形は「キーコード + 押下/解放」と「相対移動量 + ボタン」。
- QEMU 実行時は PS/2 で足りる。`-device virtio-*` や USB を足す必要はない。
- 絶対座標が欲しい場合（ホストのポインタ追従、タブレット）は、カーネルに EV_ABS の対応（virtio-input の ABS 情報の取得、EVIOCGABS、capability）が必要。見積りは未実施。
- virtio-input のマウスボタンも、`map_to_key_code` に BTN_* を足せば使えるようになる見込み（未実施）。

## 6. 実機での注意（推測を含む）
| 項目 | 内容 |
| :-- | :-- |
| PS/2 | 推測: 最近の PC は USB のキーボード/マウスが主で、PS/2 は無いか、BIOS/EC が USB を PS/2 に見せる（レガシーエミュレーション）場合だけ動く。ラップトップの内蔵キーボードとタッチパッドは i8042 または I2C-HID のことがある（I2C-HID は未対応） |
| USB | USB スタックがないため、USB 入力は今のままでは実機で使えない。USB HID（xHCI）の実装が必要。大きな作業になる見込み |
| 未確認 | 実機での i8042 の動作、キーリピート、ホイール、LED 制御、複数キーの同時押下 |

## 7. 再現
| 目的 | コマンド |
| :-- | :-- |
| 自動テスト | `INIT=input make image && INIT=input make test`（`BOOT=uefi` でも同様） |
| 送信するイベント | `scripts/input-send.py`（QMP `input-send-event`） |
| 出力の形式 | `input-probe: device <path> name="<name>" evbits=0x..`、`input-probe: event dev=<name> type=<t> code=<c> value=<v>`、8 イベントで `input-probe: done`（終了せず読み続ける） |
