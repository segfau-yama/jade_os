# UI ABI: ホスト (jade-runtime) とゲスト (wasm) の境界

状態: 設計のみ（2026-12-02）。ランタイム・アプリ・カーネルは未実装・未変更。WIT 草案は `wit/jade-ui/`（`jade:ui@0.1.0`）。
前提: UI は CPU 描画（ADR-016）。ホストは Asterinas 上の静的 musl の Rust プログラムで、画面は `/dev/dri/card0` の KMS（dumb buffer を mmap して SETCRTC。`image/fb-demo`）、入力は `/dev/input/eventN`（evdev、EV_KEY/EV_REL のみ。`image/input-probe`、`docs/INPUT.md`）。ゲストは WASI 0.3 コンポーネント。

記号: 「確認」= 一次資料または実測で確認した。「推測」「未確認」= していない。

## 1. 先行仕様の調査 (wasi-gfx)

取得した一次資料（git clone、2026-12-02 時点。保存先は作業用の scratchpad で、リポジトリには入れていない）:

| 資料 | 取得結果 |
| :-- | :-- |
| `github.com/WebAssembly/wasi-gfx` の `main`（`0.3.0-rc.2`、最終コミット 2026-07-02） | `wit/webgpu.wit` と `wit/imports.wit` のみ。README は `wasi:webgpu` だけを扱い、Non-goals に「画面表示・ウィンドウ API は対象外。`wasi-gfx` org で進行中」と明記 |
| 同 `rc-release` ブランチ（2026-03-10）と `v0.0.1` | `graphics-context.wit`、`frame-buffer.wit`、`surface.wit`（すべて `@0.2.0-rc.1`、wasi:io の `pollable` ベース = p2 スタイル）。読了 |
| PR #73 `refactor!: remove everything that isn't directly wasi:webgpu`（2026-06-04）と PR #78 `release!: use 0.3.0 since we're using p3` | main の再編。surface / frame-buffer / graphics-context を main から削除 |
| `github.com/wasi-gfx/wasi-gfx`（移転先、最終コミット 2026-07-02、`0.2.0`） | `packages/surface/wit/{surface,surface-frame-buffer,surface-webgpu}.wit` と `packages/frame-buffer/wit/frame-buffer.wit`。読了。README の History: 「`surface` と `frame-buffer` はもとは WASI 標準の一部だったが、速く変更できるよう `wasi-gfx:` 名前空間へ移した。`wasi:webgpu` だけが WASI 仕様として残る」 |
| `github.com/wasi-gfx/wasi-gfx-runtime`（2026-12-01） | 実装クレート（`frame-buffer-wasmtime`、`surface-wasmtime`）。wasmtime `>=46, <=51`、描画は winit + softbuffer、WebGPU は wgpu-core。frame-buffer ホストは `Vec<u8>` を受ける実装（bindgen の既定）。読了（主要部分のみ） |
| `WebAssembly/wasi-graphics-context`、`wasi-surface`、`wasi-frame-buffer` などの個別リポジトリ | 存在しない、またはこの環境から認証なしで見えない（取得できず）。`WebAssembly/WASI` の `proposals/README.md` も 404 |
| WASI 仕様への登録状況・フェーズ | `wasi:webgpu` README は Phase 2。`wasi-gfx:*` が標準化の対象か、どのフェーズかは未確認 |

現行 `wasi-gfx:*@0.2.0` の中身（確認）:

- パッケージ: `wasi-gfx:surface`（`surface` リソース、`surface-frame-buffer`、`surface-webgpu`）、`wasi-gfx:frame-buffer`（`buffer` リソースのみ）、`wasi:webgpu@0.3.0-rc.2`。旧 `wasi:graphics-context` は廃止され、context は surface パッケージ内に移った。
- ピクセルの受け渡し: `surface-frame-buffer.context(surface)` の `get-current-buffer() -> buffer`、`present()`。`buffer` は `get-with-copy: func() -> list<u8>` と `set-with-copy: func(val: list<u8>)` だけ。WIT のコメントに「TODO: これはコピーを要しないものに置き換える」とある。つまり frame-buffer は「フレーム全体の `list<u8>` を丸ごとコピー」で、矩形（damage）もストライドも形式の指定もない（形式・サイズは `surface.width/height` から、形式は未定義 = 仕様に記述なし）。
- 入力（surface リソース）: `on-resize` / `on-frame` / `on-pointer-up|down|move` / `on-key-up|down` が、それぞれ `func() -> stream<...>`（0.2.0 で p3 の stream に移行。rc.1 までは `subscribe-*` + `get-*` の pollable）。
- イベントの型: `pointer-event { x: f64, y: f64 }`（ボタン番号なし、ホイールなし、相対移動なし）、`key-event { key: option<key>, text: option<string>, alt-key, ctrl-key, meta-key, shift-key }`、`key` は W3C UI Events の `code` 値の enum、`frame-event { nothing: bool }`（空 record を作れないためのダミー）、`resize-event { height, width }`。
- WASI 0.3 での扱い: `wasi:webgpu@0.3.0-rc.2` は `async func`（`request-adapter`、`map-async`、`create-*-pipeline-async` など）と `stream` / `future`（`on-uncaptured-error`、`lost`）を使う。surface は stream のみで `async func` は無い。
- 未確認: wasmtime 51 の `wasmtime-wasi` p3 との相性（wasi-gfx-runtime が 46〜51 を許容しているので、リンク自体は通る見込みだが、動作は未検証）。

示唆:

1. wasi-gfx の surface/frame-buffer は「ブラウザ的な窓」を前提にしている（絶対座標 f64、W3C key code、`text`）。evdev の相対移動・ボタン・ホイール・生キーコードをそのまま表せない。
2. 仕様は WASI 本体の外へ移り、`0.x` で頻繁に変わっている。`frame-buffer` は 4 MB 級のフレームをコピーする想定のままで、TODO が残る。
3. したがって「wasi-gfx 互換を主 ABI にする」のではなく、同形の surface/frame 概念を借りた独自の小さな ABI（`jade:ui`）を主とし、互換が必要になったらアダプタ（§2 の D）で対応する。

## 2. 設計案の比較

前提: ゲストは `wasm32-unknown-unknown` のコンポーネント。共有メモリ（shared-everything threads 等）は使えない。したがって「ゲストのリニアメモリ → ホスト」のコピーは必ず 1 回発生する（ゲストが dumb buffer に直接書く 0 コピーは、ゲスト側にホストのメモリを写す仕組みがないため不可）。

コピーコストの見積り（1280x800x4 = 4,096,000 B = 約 3.9 MiB/フレーム）:

| 経路 | コピー回数（フルフレーム） | 備考 |
| :-- | :-- | :-- |
| ゲストの描画 | コピーではない（リニアメモリへの書き込み 4 MB） | 描画自体が支配的。BUI の `BuiRaster` もここに書く |
| A1: `list<u8>` をホストが `Vec<u8>` で受ける（bindgen の既定） | 2（リニアメモリ → `Vec`（4 MB の確保）→ dumb buffer） | wasi-gfx-runtime と同じ |
| A2: 同じ関数を `WasmList<u8>`（型付き `func_wrap`）で受けて直接 dumb buffer へ | 1 | `WasmList` でリニアメモリの `&[u8]` を直接参照できるはずだが、wasmtime 51 の async 関数と組み合わせられるかは未確認 |
| A3: `stream<u8>` を `StreamConsumer` で受ける | 1〜2 | チャンクごとに `Source` から読む。直接参照できるかは未確認 |
| カーネル側 | 0 または 1 | simpledrm の SETCRTC/DIRTYFB が shadow → 実フレームバッファのコピーを行うかは未確認（`docs/UEFI_FB.md` §7 の推測） |

数値:

- 実測（この開発ホスト、ネイティブ、`memcpy` 4,096,000 B をキャッシュに乗る条件で 200 回平均）: 0.30 ms/コピー（約 13 GB/s）。TCG の値ではない。
- TCG（QEMU ソフトウェアエミュレーション）は未計測（この環境に QEMU がない）。推測: ネイティブの数倍〜数十倍遅くなり、1 コピーが数 ms〜十数 ms の桁。フルフレーム 1 コピーでも 30 fps の予算（33 ms）の 1 割前後を使う可能性がある。実測は §5 の段階 1 で行う。
- 実機では、dumb buffer が VRAM（write-combining でない場合は特に遅い）にある可能性があり、ホストは書き込みだけを行い読み戻さない設計にする（推測）。
- damage（変更矩形）を使うと、静的な UI ではコピー量が画面の数 % になる。フルフレームのコピーは初回と全面更新に限る。

比較表:

| | (A) ピクセル転送 | (B) ホスト管理バッファ | (C) 描画コマンド | (D) wasi-gfx 互換 |
| :-- | :-- | :-- | :-- | :-- |
| 概要 | ゲストが CPU 描画し、矩形ごとに `list<u8>` を渡す | ホストがバッファのリソースを持ち、ゲストが `write(offset, bytes)` / blit | ゲストが矩形・文字・画像の描画命令を送り、ホストが描画 | `wasi-gfx:surface` + `frame-buffer` を実装 |
| 転送量/フレーム | damage 分のピクセル（最大 4 MB） | 同左（書き込み回数が増える） | 命令列のみ（数 KB〜）、画像・フォントは初回に転送 | 毎回全フレーム `set-with-copy` |
| コピー回数 | 1〜2（上表） | 1〜2。`write` を細かく呼ぶと呼び出し回数のオーバーヘッドが増す | ほぼ 0（ホストが直接描画） | 2 以上（`list<u8>` を受け、surface へ渡す） |
| 共有メモリ無しでの性能 | damage で十分（見積りは上） | A と同等。ホストがバッファを保持する利点は、ゲスト側のメモリを節約できる程度 | 最良。ただし描画の CPU 負荷がホストに移る | フルフレームのみで最悪 |
| 実装規模（ホスト） | 小（バイト列を行ごとに dumb buffer へコピー + DIRTYFB/SETCRTC） | 中（バッファ管理、境界検査、ライフタイム） | 大（ラスタライザ、フォント、画像デコード、命令の検証） | 中〜大（resource、`stream<...>` 7 本、W3C キーの変換。実装済みの wasi-gfx-runtime は winit 依存で流用不可） |
| BUI との相性 | `BuiRaster` のピクセル配列をそのまま送る。BUI は wasm（ゲスト）側に置け、ホストに入らない | A と同じ | `BuiGpuSink`（コマンド型）に合うが、ホストに BUI（C11、GPL-3.0-or-later）が入る。ホストが GPL になる影響が大きい | 相性は A と同じだが、入力の型が合わない |
| Permission との整合 | `display` 1 つの権限。ゲストはピクセルしか送れず、画面外・他アプリの領域に触れない（境界検査はホストが矩形で行う） | 同左 + バッファ寿命の管理 | 命令の検証（バッファ超過、再帰、巨大画像）が必要で、攻撃面が大きい | `surface` を作れること = 権限。粒度は同じ |
| 将来の GPU | `gpu` インターフェースを別に追加 | 同左 | コマンド型は GPU へ写しやすい | `surface-webgpu` がある |
| 欠点 | 毎フレームのコピー（2 回 → 1 回へ最適化可） | A に対する利点が小さく、API が増える | ホストが肥大化し、ライセンスと信頼境界の問題 | 仕様が不安定（§1）、evdev を表せない、フレーム全体コピー |

推奨案: (A) ピクセル転送型を、damage（矩形リスト）付き・フレーム同期付きの `jade:ui` として採用する。理由:

1. 共有メモリが無い以上、1 回のコピーは避けられず、damage で実効コピー量を画面の数 % まで下げられる。これで性能は十分な見込み（TCG の実測は段階 1 で確認する）。
2. ホストは小さい（ioctl と memcpy だけ）。BUI（GPL）をゲストに閉じ込められ、ホストのライセンスと攻撃面を増やさない。
3. 権限が単純（`display` / `input`）で、境界検査が矩形の範囲と長さの 2 点で済む。
4. (C) は、ホストに UI ライブラリを入れる大きな決定になるため、GPU 経路（ADR-007、ADR-016 で保留）が決まってから別インターフェース（`gpu` 等）として検討する。A とは共存できる。
5. (D) は仕様が動いており（§1）、evdev の相対入力・ボタン・ホイールを表せない。必要になれば `jade:ui` の上に被せるアダプタ（ゲスト側の薄いコンポーネント合成）で対応する。

(B) を採らない理由: A との差が小さい（ホストでバッファを持つ利点がゲストメモリの節約程度）のに、リソースの寿命と API が増える。

## 3. 入力の設計

方針: `input.open() -> result<stream<input-event>, error-code>` で、`stream<input-event>` を 1 本受ける（p3 の stream。ゲストは `read` で複数イベントをまとめて受け取れる）。

| 項目 | 決定 | 理由・出典 |
| :-- | :-- | :-- |
| ホストの読み方 | 全 `/dev/input/event*` を読み、SYN_REPORT までを 1 まとまりとして、`input-event` に変換 | `docs/INPUT.md` §3 |
| キー | `key-event { code: u16, state: pressed/released/repeat }`。`code` は Linux `KEY_*` の生値 | カーネルはキーコードだけを渡す（INPUT.md §4）。文字・レイアウト・IME はゲスト |
| ボタン | `pointer-button { code: u16 (BTN_*), pressed }`。EV_KEY のうち BTN_MOUSE 範囲（0x110〜0x117）をポインタのボタンとして分ける。それ以外はキー | キー/ボタンの区別をホストが持つ |
| ポインタ | `pointer-move { dx, dy, x, y }`。ホストが REL_X/REL_Y を累積して `x`,`y`（画面内にクランプ）を持つ。`dx`,`dy` は生の差分 | 絶対位置を持つのは、複数ゲスト・将来の絶対座標デバイス（EV_ABS）でも同じ型にするため。INPUT.md §4 は「位置はアプリが管理」としていたが、この設計でホスト管理へ改める（未決の判断。§7） |
| ホイール | `scroll { dx, dy }`（REL_WHEEL / REL_HWHEEL のノッチ数）。実機・QEMU での到達は未確認（INPUT.md §3 は未確認） | |
| 加速 | ホストでは掛けない。ゲストが必要なら掛ける | 小さく保つ |
| オートリピート | デバイスの value=2 を `repeat` として渡す。Asterinas が生成するかは未確認（INPUT.md）。来ない場合はゲストがタイマーで生成する | |
| 時刻 | `time: mark`（`wasi:clocks/monotonic-clock` の ns）。ホストが読んだ時刻 | evdev の `timeval` は使わない（壁時計） |
| 取りこぼし | ホストのキューは有界（例 1024）。溢れたら古い pointer-move を結合・破棄し、キー/ボタンは破棄しない。それでも溢れたら `dropped(n)` を送る。ゲストは `dropped` を受けたら押下中のキー/ボタンを全て離したことにする | 押しっぱなしの固着を防ぐ |
| フォーカス | 1 アプリ 1 画面（§5）なので、全入力がそのアプリに届く。`focus` イベントは作らない。`event-kind` に case を足せば拡張できる（0.x では破壊的変更でよい） | |
| open | 1 回だけ（2 回目は `busy`）。`open` より前のイベントは届かない | |
| フレームタイミング | `display.surface.on-frame() -> stream<frame-event { sequence, time }>`。ホストのタイマー（約 60 Hz）。ホストはティックを溜めず、遅いゲストには最新の 1 つを渡す。simpledrm に vblank があるかは未確認なので、vblank 同期は前提にしない | wasi-gfx の `on-frame` と同じ発想。ゲストのループ: 入力を読み尽くす → 描画 → `present` → 次の `on-frame` を待つ |

## 4. WIT の草案

場所: `wit/jade-ui/`（`types.wit`、`display.wit`、`input.wit`、`world.wit`）。`deps/` には、オフラインで検証するための WASI 0.3.2 の部分集合（`wasi:cli` の `run` と `wasi:clocks` の `monotonic-clock`）だけを置いた。完全な WIT は wasip3 crate のもの（`~/.cargo/registry/src/*/wasip3-0.10.0+wasi-0.3.2/wit/deps/`）で、ゲストのビルドとホストの bindgen は完全な版を使う。

| 項目 | 内容 |
| :-- | :-- |
| world `jade:ui/ui-app` | `import display; import input; export wasi:cli/run@0.3.2;`（`run` を export するので、`ValidComponent` の既存判定（Kind::Command）がそのまま通る。新しい Kind は不要） |
| `types.error-code` | `denied` / `busy` / `unavailable` / `invalid-argument` / `io` |
| `display.pixel-format` | `xrgb8888`（メモリ上は B,G,R,未使用。`UEFI_FB.md` と同じ） |
| `display.size`、`rect`、`update` | `size { width, height }`、`rect { x, y, width, height }`、`update { rect, pixels: list<u8> }`（`pixels` は `width*height*4` バイト、行間のパディングなし） |
| `display.frame-event` | `{ sequence: u64, time: mark }`（`mark` は `wasi:clocks/monotonic-clock`） |
| `display.surface`（resource） | `open: static func() -> result<surface, error-code>`、`size`、`format`、`present: async func(list<update>) -> result<_, error-code>`、`on-frame: func() -> stream<frame-event>` |
| `input.key-event`、`pointer-move`、`pointer-button`、`scroll` | §3 の通り |
| `input.event-kind` | `variant { key, pointer-move, pointer-button, scroll, dropped(u32) }` |
| `input.input-event` | `{ time: mark, kind: event-kind }` |
| `input.open` | `func() -> result<stream<input-event>, error-code>` |

拡張の余地: `surface` を resource にしたので、複数ウィンドウは `open-window(desc)` の追加、GPU は `gpu` インターフェース（surface を借りて webgpu 等へ接続）で、既存の関数を変えずに足せる。`variant` と `enum` へのケース追加は 0.x では互換を壊す（バージョンを上げる）。`present` は 1 呼び出しで複数矩形を原子的に渡せる（`list<update>`）。

検証: `wasm-tools component wit wit/jade-ui`（wasm-tools 1.263.0）は成功。`--wasm` で `jade-ui.wasm` に符号化し、`wasm-tools validate --features all` も成功。ゲストのビルド（wit-bindgen で ui-app のバインディングを生成し、`wasm-tools component new` する）は未試験。

## 5. ホスト側の実装方針

### 5.1 jade-runtime への追加

| 項目 | 方針 |
| :-- | :-- |
| 新しいモジュール | `runtime/jade-runtime/src/display.rs`（KMS）、`input.rs`（evdev）、`ui.rs`（bindgen とホスト実装） |
| bindgen | `wasmtime::component::bindgen!({ path: "../../wit/jade-ui", world: "jade:ui/ui-app", with: { "wasi": wasmtime_wasi::p3::bindings }, imports: { "jade:ui/display.[method]surface.present": async \| store \| trappable, "jade:ui/display.[method]surface.on-frame": store \| trappable, "jade:ui/input.open": store \| trappable, default: trappable }, require_store_data_send: true })` を想定。オプション名は wasmtime-wasi の p3 `bindings.rs`（`imports: { ...: store \| tracing \| trappable }`）に倣った。実際に通るかは未確認 |
| Linker | `Executor::with_target` で `jade_ui::display::add_to_linker` と `input::add_to_linker` を追加（ここは権限が分からない時点なので無条件に追加） |
| State | `State` に `display: Option<DisplayHost>` と `input: Option<InputHost>` を追加し、`Permission` が許可した場合だけ `Some`。`HasData` の実装は WasiHttp と同様 |
| 権限の強制 | 二重にする。(1) `Executor::run` の instantiate 前に、コンポーネントの import に `jade:ui/display` / `jade:ui/input` があるのに `Permission` が許可していなければ、起動を拒否（fail-fast、`ValidComponent` の検査と同じ場所に置ける）。(2) ホスト関数でも `None` なら `denied` を返す |
| `Permission` | `/app.caps` に `display` と `input` の行を追加（`net` と同じ 1 行 1 権限）。`Permission` に `display: bool`、`input: bool` を足し、`parse`、`load` と `image/build.sh` の caps 生成（APP ごと）を更新。`Kind` は変えない |
| ゲストの種別 | `wasi:cli/run` を export するので Kind::Command のまま。`valid_component.rs` の「`wasi:` の import は `@0.3.x` のみ」の検査は `jade:ui` を対象にしない（そのまま通る）が、未知の import は Linker が弾く |
| 実行 | Command の `run_concurrent` の中で、ゲストの `run` と、ホスト側のタスク（入力の転送、フレームのタイマー）が同じ Store 上で並行する。ホストの stream はすべて wasmtime の `StreamProducer` で実装（`wasmtime-wasi` p3 の `cli/host.rs` の `InputStreamProducer` が手本。未実装のため詳細は未確認） |

### 5.2 KMS と dumb buffer

- `image/fb-demo/src/main.rs` の `draw()` を `display.rs` に移して再利用する（`ModeInfo`、`Resources`、`Connector`、`CreateDumb`、`MapDumb`、`AddFb`、`Crtc` と各 ioctl の定義、`drm_iowr`、`ioctl` ヘルパー）。重複を避けるため共有クレートへ切り出すかは実装時に決める（fb-demo を変えるので今回はしない）。
- `DisplayHost::open()`: open → GETRESOURCES → GETCONNECTOR → CREATE_DUMB → ADDFB → MAP_DUMB → mmap → SETCRTC。fd と mmap は `DisplayHost` が保持し、アプリ終了まで保つ（fb-demo と同じ。drop すると framebuffer が解放される）。fb-demo と違い、最初に全面を黒で塗る。
- `present`: 各 `update` を検査し（`rect` が画面内、`pixels.len() == w*h*4`、オーバーフローなし）、1 つでも不正なら何も描かずに `invalid-argument`。検査後、行ごとに dumb buffer（ピッチ幅）へコピー。その後、画面更新のために DIRTYFB（`0xB1`）か SETCRTC を呼ぶ必要があるかは未確認（`UEFI_FB.md` §7）。段階 1 で、書き込みだけで画面に出るかを QMP screendump で調べて決める。
- ダブルバッファ: 初期は単一バッファ（テアリングを許容）。2 枚にする場合は SETCRTC ごとに flip する（simpledrm の page flip の可否は未確認）。
- `/dev` と `/proc`: ランタイムは今 devtmpfs をマウントしない（fb-demo と input-probe は自分でマウント）。PID 1 のとき、`display` / `input` の権限があるなら起動時に `/dev` をマウントする（`mount` の定義は fb-demo と同じ）。

### 5.3 evdev の読み取り

- 推奨: 専用スレッド 1 本で、全デバイスを `poll(2)`（O_NONBLOCK）で待ち、SYN_REPORT 単位に変換して `futures::channel::mpsc`（`futures` は既存の依存。tokio の `sync` feature を足さずに済む）へ送る。理由: `input-probe` が `poll(2)` で実際に動いている（確認、`docs/INPUT.md`）。`epoll` / tokio の `AsyncFd` が evdev の fd で動くかは未確認で、Asterinas に epoll 自体はある（ADR-001、ソース確認）が、evdev ファイルが epoll 対応かは未確認。
- 受け側: `StreamProducer::poll_produce` が mpsc の受信側を `poll_next`（バッファに溜まったイベントをまとめて返す）。送信側の wake は、tokio（current_thread）の I/O ドライバ経由でメインスレッドを起こす。スレッド生成（clone）は Asterinas で動く（ADR-001、ソース確認。ランタイム内での実績は未確認）。
- スレッドが使えない場合のフォールバック: メインループで `poll(2)` を短い周期（数 ms）で呼ぶ（消費が増え、遅延も出るので最終手段）。
- ポインタの累積、`dropped` の判定、結合（pointer-move の合成）はこのスレッドで行う。

### 5.4 描画ループと単一スレッドとの整合

- ホストの main は `current_thread` のまま。`present` はメインスレッド上で memcpy を行う（数 ms までは許容。フレームタイマーと入力の転送を遅らせるが、問題があれば `spawn_blocking` ではなく、dumb buffer 専用スレッドへ分ける）。
- `on-frame` は `tokio::time::interval`（60 Hz、`MissedTickBehavior::Skip`）を `StreamProducer` で包む。tokio の `time` feature は既に有効。
- ゲストの標準ループ（推奨）: `input` を読み尽くす → 状態更新 → damage を描く → `present(updates).await` → `frames.next().await`。

### 5.5 1 アプリ 1 画面とアプリ終了時の扱い

- 1 イメージ 1 アプリ（ADR-010）なので、画面は 1 アプリが専有する（2 つ目の `open` は `busy`）。
- アプリ終了時: ホストは最後の画面を残す（fd と mmap を `std::mem::forget` ではなく `DisplayHost` に持たせたまま PID 1 の待機に入る）。黒で消すかは未決（§7）。クラッシュ（trap）時も同じ。PID 1 は終了しない（既存の挙動）。
- 将来の複数アプリ: `display` を専有ではなくコンポジタ（ホストか専用アプリ）経由にする。`surface` を resource にしてあるので ABI は保てる見込み。

### 5.6 実装の段階とテスト

| 段階 | 内容 | テスト |
| :-- | :-- | :-- |
| 0 | `INIT=runtime` に `/dev` のマウントと `display` / `input` の caps（空実装でよい）を足す | 既存の `make test`（hello / tcp-echo / web-api）が通ること |
| 1 | 画面に色を出す: ゲスト `ui-hello` が `surface.open` → 全面を 1 色で `present`。dumb buffer の DIRTYFB/SETCRTC の要否、TCG でのフルフレームのコピー時間（`present` の前後を `monotonic-clock` で測りシリアルへ）を実測 | `scripts/test.sh` に `INIT=runtime APP=ui-hello` を追加し、QMP `screendump` の画素を `fb-check.py` 方式で検査（`BOOT=uefi`）。性能は実測値を記録 |
| 2 | 矩形（damage）: 複数の `update`、境界検査、`invalid-argument`、`on-frame` で動く矩形を描画 | screendump で位置を検査。境界外の矩形が拒否される単体テスト（`runtime/jade-runtime/tests/`、Pulley でコンパイルしたコンポーネントをその場で使う方式。`display` 部分は DRM を要するので trait で差し替える） |
| 3 | 入力: evdev スレッド、`input.open`、`stream<input-event>`。ゲストが受けたイベントをシリアルに出す | `scripts/input-send.py`（QMP）を再利用し、キー `a`、REL (+5,+3)、BTN_LEFT が `jade:ui` のイベントとして届くこと（`test.sh` の `check_input` と同様に、シリアルのログを検査）。`dropped` は単体テスト |
| 4 | UI ライブラリ: BUI（または他）をゲストに入れ、`BuiRaster` のピクセルを `present`。ライセンスが決まってから | ボタンを描いてクリックの反応を screendump で検査 |

## 6. 未確認（実装前に確かめること）

- wasmtime 51 で上記の `bindgen!` オプション（`async | store | trappable`、`with` で p3 を共有）が通るか。`StreamProducer` の実装の詳細。
- `present` の経路を 1 コピーにできるか（`WasmList` を async の関数で使えるか）。
- simpledrm（Asterinas）の更新に DIRTYFB/SETCRTC が必要か、vblank があるか。
- TCG と実機での 4 MB のコピー時間。
- evdev ファイルの epoll 対応、ランタイム内でのスレッド生成の動作。
- Asterinas のオートリピート、ホイール（REL_WHEEL）の到達。
- wasi-gfx の `0.2.0` の仕様が WASI 標準としていつ・どのフェーズになるか。

## 7. 未決事項

- BUI のライセンス判断: GPL-3.0-or-later（ADR-016）。ゲストの wasm にリンクすると、そのアプリ全体が GPL の頒布対象になる。採用するか、MIT 等の別ライブラリ（例: 他の Rust 製 UI）にするかは未決。この設計は、BUI をホストに入れない（A 案）ため、ライセンスの影響をアプリ単位に閉じ込められる。
- 絶対座標と USB: EV_ABS（タブレット、virtio-tablet）と USB HID は未対応（`docs/INPUT.md`）。`pointer-move` が絶対位置 `x`,`y` を持つので、EV_ABS が使えるようになっても ABI は変えずに済む見込みだが、未検証。実機の入力（USB キーボード/マウス）が使えないままでは UI が実機で動かない。
- フォント: ホストもゲストもフォントを持たない。ゲストに同梱（TTF/ビットマップ）するか、ホストの共有ファイルから読むか。日本語を含むなら容量が大きい。ライセンスも未調査。
- ホイール: ノッチ数（`scroll`）で足りるか、高解像度ホイール（REL_WHEEL_HI_RES）を扱うか。QEMU/実機での到達は未確認。
- ポインタ位置の管理主体: この設計はホストが累積する（§3）。INPUT.md の「アプリが管理」からの変更であり、ゲスト側累積で足りるなら `x`,`y` は不要。
- アプリ終了時の画面: 残す（既定案）か、黒で消すか。
- 画面のモード: 起動時の GOP モードのみ。解像度変更・複数ディスプレイ・サイズ変更イベントは扱わない。
- `present` の同期: 現状は「ホストがコピーし終えたら返る」。vblank に合わせるかは §6 の確認後。
