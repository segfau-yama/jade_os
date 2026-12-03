# 設計判断記録 (ADR)

## ADR-001 既存カーネルに Asterinas を採用（2026-12-01）
- 決定: Asterinas v0.19.0 を `kernel/asterinas`（git submodule）に固定して使う。
- 理由: Rust 製、unsafe を `ostd` に局所化、Linux 互換 syscall、virtio-net と TCP（smoltcp）あり。
- 根拠: ソース確認で mmap、mprotect（EXEC）、futex、epoll、eventfd、clone（スレッド）、TCP ソケット、virtio-net が存在。QEMU 起動と PID1 の実行を確認済み（実測）。
- 未確認: Wasmtime が必要とする syscall の全体、JIT の動作。
- 撤退条件: Wasmtime の移植で Asterinas の不足が解消できなければ Hermit を検討する。

## ADR-002 WASI は 0.3.1 を対象（2026-12-01）
- WASI 0.3.1 は map<K,V> 型等を追加した最新パッチ（wasi.dev の記載）。Wasmtime 46 以降が 0.3 の最終仕様を実装（二次情報、要検証）。
- Rust でのビルドは `wasip3` crate を `wasm32-wasip2` ターゲットで使う方法が現状の想定（要検証）。

## ADR-003 起動方式（2026-12-01）
- QEMU は `-kernel`/`-initrd` の直接起動（vmm-direct + pvh_boot）。GRUB ISO は TCG で動かなかったため不採用。
- init は initramfs の `/init`（`rdinit=` で上書き可）。コマンドラインに `earlycon console=ttyS0` が必須。

## ADR-004 Wasmtime 51.0.0 と p3 の有効化（2026-12-01）
- `jade-runtime` は `wasmtime` / `wasmtime-wasi` を `=51.0.0` で固定（crates.io の最新安定版。`wasmtime_wasi::p3` は「experimental / semver 対象外」と明記されているため完全固定）。
- 有効化: `Config::wasm_component_model_async(true)`（feature `component-model-async`）＋ `wasmtime_wasi::p3::add_to_linker`。実行は `wasmtime_wasi::p3::bindings::Command` と `Store::run_concurrent`。
- p3 のみ受理: `\0asm` + component レイヤの判定で非コンポーネントを拒否。`wasi:*` の import が `@0.3.x` 以外なら拒否、`wasi:cli/run@0.3.x` の export を必須とする。
- ホスト実装は `wasi:*@0.3.0`、ゲストは `wasip3 0.10`（`wasi:*@0.3.2`）だが、Wasmtime のリンカが 0.3.x を互換扱いするためそのまま動く。

## ADR-005 hello は wasm32-unknown-unknown + wasm-tools（2026-12-01）
- `wasip3` crate を `wasm32-wasip2` でビルドすると、std が使われなくても `wasi:io/poll@0.2.9` や `wasi:cli/environment@0.2.9` 等の p2 import がコンポーネントに残り、p3 のみ受理するランタイムが拒否する。
- 採用: `wasm32-unknown-unknown` で cdylib をビルドし、`wasm-tools component new` でコンポーネント化（import は `wasi:cli/{types,stdin,stdout}@0.3.2` のみ）。`apps/build.sh`。wasm-tools は `cargo install wasm-tools`（確認時は 1.263.0）。
- 標準出力は `println!` ではなく `wasip3::cli::stdout::write_via_stream` を使う。

## ADR-006 jade-runtime は musl 静的 + Cranelift JIT（2026-12-01）
- `x86_64-unknown-linux-musl` で静的リンク（static-pie、release 約 14 MB）。wasmtime の C ヘルパのコンパイルに `x86_64-linux-musl-gcc` を要求されるため、`.cargo/config.toml` で `CC_x86_64_unknown_linux_musl=cc`（ホストの cc）を指定。
- Asterinas v0.19.0（QEMU TCG）上で Cranelift JIT がそのまま動作し、`Hello, WASI 0.3!` がシリアルに出ることを実測した。カーネルパッチは不要。よって Pulley へのフォールバックは採らない（必要になった場合に備え、選択肢として残す）。

## ADR-007 GPU の最終ターゲット（2026-12-01）
- 目標: 最終的に NVIDIA RTX 3060（Ampere、GA106）の実機で Vulkan を動かす。QEMU 段階では GPU を扱わない。
- 現状（ウェブ調査、一次情報での確認は不十分）: 実機 GPU ドライバを持つ成熟した Rust 製カーネルは見つからなかった。Asterinas は初期の DRM サブシステムと CPU 描画（llvmpipe）まで。
- 方針: Mesa のドライバは Linux の DRM を前提にしているため、Linux 互換 ABI を持つカーネルで DRM 相当を用意し、Mesa（NVK 等）を使う経路を第一候補とする。Linux 側の Rust 製 NVIDIA ドライバ Nova は参考にする。
- 判断時期: Phase 5（自作カーネル）の前に、RTX 3060 向けの経路（GSP ファームウェア、PCI パススルーでの QEMU 検証を含む）を再調査して決める。それまでカーネルは Asterinas のまま進める。
- 未確認: Nova/NVK が Ampere で実用になる時期、Asterinas への DRM 移植量。

## ADR-008 wasi:http は wasmtime-wasi-http 51.0.0 の p3 を使う（2026-12-01）
- `wasmtime-wasi-http =51.0.0`（`default-features = false, features = ["p3"]`）に p3 の `Service` バインディング（`wasi:http/handler`）がある。自前ブリッジは不要。
- ホスト側は hyper（http1/server）で `10.0.2.15:80` を待ち受け、リクエストを `Request::from_http` で変換して `Service::handle` を呼び、`Response::into_http` の結果を返す。1 つの Store 内で接続を並行処理する。
- 既定の `default-send-request` は rustls/ring を引き込むため無効化し、アウトバウンド HTTP は `HttpRequestDenied` で拒否する（TLS 非対応）。
- jade-runtime は export で種別を判定する: `wasi:cli/run@0.3.x` なら command、`wasi:http/handler@0.3.x` なら service。import が `wasi:*@0.3.x` 以外なら従来どおり拒否。
- 制限: リクエストボディの転送が終わるまでレスポンスを返さない（`try_join`）。ストリーミングで早期応答するゲストには不向き。

## ADR-009 ネットワーク設定は固定 IP、bind は 10.0.2.15（2026-12-01）
- Asterinas v0.19.0 は virtio-net に 10.0.2.15/24（GW 10.0.2.2）を固定で設定する（`kernel/core/src/net/iface/init.rs`）。QEMU user モードの既定と一致するため DHCP も起動前設定も不要。
- 同版は 0.0.0.0 への bind が `EADDRNOTAVAIL`（local ルートテーブルに無い）で失敗する（実測）。カーネルパッチは見送り、アプリ側で 10.0.2.15 に bind する回避策とした（tcp-echo は定数、web-api のホストは `JADE_HTTP_ADDR` で上書き可）。
- QEMU は `hostfwd` で 127.0.0.1:7000→ゲスト 7、8080→80。dockerd がホストネットワークでない場合は `-p 127.0.0.1:...` でコンテナのポートを公開する（`scripts/lib.sh`）。

## ADR-010 APP による同梱アプリの選択（2026-12-01）
- `INIT=runtime` のとき `APP=hello|tcp-echo|web-api`（既定 hello）を `build/app.wasm` として initramfs の `/app.wasm` に入れ、jade-runtime は引数なしでこれを実行する（旧 `/hello.wasm` から変更）。1 イメージ 1 アプリ。
- ビルドは `apps/build.sh <app> [out]` に共通化（`apps/hello/build.sh` は廃止）。ゲストは ADR-005 と同じ `wasm32-unknown-unknown` + `wasm-tools component new`。

## ADR-011 ゲスト権限の絞り込みとサーバ制限（2026-12-01）
- 権限は種別とアプリごとの `/app.caps`（`/app.wasm` と同じ場所、1 行 1 権限、現状 `net` のみ）で決める。`image/build.sh` が APP から生成し（tcp-echo のみ `net`、他は作らない。古いファイルは削除）、jade-runtime が起動時に読む。PID1 には環境変数を渡せず、アプリごとの設定を image に同梱できるため、環境変数・実行時フラグより単純。
- 常時: stdio と args のみ。service（web-api）は HTTP をホストが処理するためゲストにソケット権限を付けない。command は `net` がある場合のみ `inherit_network` + `allow_tcp`。`socket_addr_check` で TCP の bind/listen は 10.0.2.15 のみ、accept は許可、outbound connect は拒否。UDP と名前解決は無効のまま。
- サーバ制限（`server.rs`）: 同時接続 64（処理中の接続数で制限）、ヘッダ受信 10 秒（hyper `header_read_timeout` + `TokioTimer`）、リクエストボディ 1 MiB（hyper の `size_hint`（Content-Length）と `Limited` で検査、超過は 413）。ゲスト web-api の `/echo` も 1 MiB で打ち切る。
- `accept` の一時的エラーはログして 100 ms 待って再試行する（PID1 が終了すると kernel panic のため）。ゲストの Err・転送失敗は stderr にログして 500 を返す。

## ADR-012 自作カーネルをやめ、Asterinas を最小化する（2026-12-01）
- 決定: Phase 5 の自作カーネルは行わない。Asterinas から、WASI ランタイム・Vulkan・ハードウェアドライバに不要な機能を削って最小のカーネルにする。
- 理由: 車輪の再発明をなくせる、1 から実装するより容易、構成が「WASI + ハードウェアドライバ」に簡潔になる。
- 方針: Vulkan が Linux ABI を必要とするなら ABI 互換は残す。削れるものが極端に少なければ、そのまま Asterinas を使う。
- 留意点（未検証）: (1) Mesa は ICD を `dlopen` するため、静的 musl のランタイムのままでは動かない可能性がある。(2) RTX 3060 では、Asterinas に DRM ドライバ（Nova/nouveau 系）を移植する必要があるかもしれない。(3) 削減方法はパッチ管理か fork かを、計測後に決める。
- 影響: ADR-001 の撤退条件（Hermit への切替）はそのまま有効。PLAN.md の G3 と Phase 5 を更新した。

## ADR-013 Asterinas は削減より GPU 対応を優先する（2026-12-01）
- 決定: Asterinas の削減は strip・未使用 FS の除外など軽いものに留める。主力は GPU 対応（`docs/GPU_PLAN.md` の G1〜G4）に移す。
- 根拠: 計測（`docs/KERNEL_TRIM.md`）で削減余地は全体の 2〜3 割程度、起動時間はほぼ変わらない。一方 GPU には、firmware ロード、PRIME/syncobj/fence、GPU VM、実機ドライバ本体という大きな不足がある。
- 次の一手: G1（lavapipe でユーザー空間要件を検証。GPU 不要で QEMU TCG でできる）。
- 未確認: ドライバ経路（nouveau 移植 / Nova 移植 / 自作）はまだ決めない。G1・G2 の結果を踏まえて決める。

## ADR-014 jade-runtime は Cranelift を外し、事前コンパイル済み .cwasm を読む（2026-12-01）
- 決定: 採用。jade-runtime は wasmtime の features を `runtime` + `component-model-async` のみにし（`cranelift` を除去、`cargo tree -p jade-runtime` に cranelift-codegen/wasmtime-internal-cranelift なし）、`Component::deserialize`（unsafe）で `/app.cwasm` を読む。コンパイルはホスト側の `runtime/jade-precompile`（`Engine::precompile_component`）が行い、`image/build.sh` が APP ごとに `build/app.cwasm` を作る。旧 JIT 経路は残さない（cargo feature `jit` も作らない。必要なら git 履歴から戻す）。
- 設定の共有: `runtime/jade-engine` が `Config`（`component_model_async` と明示ターゲット）と `Engine` の生成を 1 か所で定義し、両者が使う。
- ターゲット: `native`（x86_64-unknown-linux-musl、既定）と `pulley`（pulley64 インタプリタ）。runtime は cargo feature `pulley`、イメージは `CWASM_TARGET=pulley`（`image/build.sh` が両方を揃える）。どちらも hello / tcp-echo / web-api が PASS。
- native は必ず明示ターゲットでコンパイルする。省略するとビルドホストの CPU 機能（実測: has_avx_vnni）が埋め込まれ、QEMU ゲストで「compilation setting ... not available on the host」で起動に失敗した。明示ターゲットは基準 x86_64 のコードになり、どの CPU でも読める。
- 効果（計測は docs ではなく報告に記載、TCG）: jade-runtime 15.4→5.65 MB（strip 済み。pulley 5.76 MB）、initramfs 約 5.2→約 2.1 MB、`make test` 完了まで約 26〜44→約 10〜13 秒（JIT コンパイル分が消える）。.cwasm は native 178〜345 KB、pulley 223〜312 KB。web-api の応答は QEMU/curl 起動が支配的で差が出ない（200 リクエスト 17〜18 秒、全て 200）。
- 制約: .cwasm は同一 Wasmtime バージョン・同一 Config・同一ターゲットでのみ読める（不一致は deserialize が明示エラー）。`deserialize` は信頼できる入力専用（任意バイトはコード実行になる）。この image では initramfs に焼いた物だけを読む。実行時に未コンパイルの .wasm は読めない（`Engine::detect_precompiled` でコンポーネントと判定できなければ明示エラー）。
- 未確認: 実行時の性能（CPU バウンドのアプリでの native と Pulley の差。Pulley は数倍遅い見込みだが未計測）。

## ADR-015 jade-runtime を型ごとのモジュールに分ける（2026-12-02）
- 決定: 挙動を変えず、`main.rs` の責務を型に分けた。定数は使う型の関連定数に置く（config.rs は作らない）。
- `ValidCwasm`（読み込み + ELF 判定）→ `ValidComponent`（deserialize + p3 検証。フィールド非公開で、検証を通らないと実行できない）→ `Permission`（`/app.caps` の読み取りと `WasiCtx` 生成。ソケット規則は純粋関数でテスト可）→ `Executor`（Engine と Linker、Command 実行 / Service 配信）。
- `main.rs` は引数の解釈、上記の呼び出し、エラーログ、PID 1 の待機のみ。
- 処理順の差: Linker の構築（`Executor::new`）が deserialize より前になった（旧: deserialize の後）。`ValidComponent` が Engine を要求するため。
- 制約: `ValidCwasm` は ELF 判定のみで信頼性は保証しない。`ValidComponent` が渡された `Executor` の Engine で作られたかは型では保証せず、実行時に Wasmtime が検出する。
- テスト: 単体テストは `runtime/jade-runtime/tests/` の統合テストにまとめる（`src/lib.rs` + 薄い `src/main.rs`）。テストのために `executor` / `permission` / `valid_component` / `valid_cwasm` を `pub` にし、`Permission::parse` と `Permission::allows_socket`（種別を含む純粋な判定）を公開した。コンポーネントは dev-dependency の wasmtime（cranelift + pulley + wat）で Pulley 向けにその場でコンパイルするため、ホストに追加ツールは要らない。
- 373f92f（`component.rs` / `guest.rs` 分割）との統合: 設計は本 ADR の型分割に統一した。
  - 採用: `jade_engine::engine`（`Config` ではなく `Engine` を共有）、`Engine::detect_precompiled` による .cwasm 判定（自前の ELF 判定を廃止。ELF だが Wasmtime 製でないファイルも弾ける）、hyper `size_hint` による Content-Length 検査、`Semaphore` を `FuturesUnordered::len()` に置換（tokio `sync` を除去）、直後に上書きされる `inherit_network()` の削除、`jade-engine` の `component-model-async` 明記、`Target` の不要な derive と `from_pulley_feature` の削除。
  - 捨てた: `component.rs`（`load` が読み込み・deserialize・検証を 1 関数に束ねる）と `guest.rs`（`State::new(kind, app_path)` が権限判定とファイル読みを抱える）。`ValidCwasm` → `ValidComponent`（検証を通らないと実行できない型）と `Permission`（権限の読み取りと判定を分離）が同じ責務をより細かく表すため。`INTERFACE_IP` は `Permission::GUEST_BIND_IP` として既にある。型設計に欠けている点はなかった。
- 公開 API（カプセル化の見直し後）:
  - 非公開にした: `ValidComponent::deserialize`（`pub(crate)`。入口は `Executor::load` のみで、別 Engine のコンポーネントを作れない）、`Executor::engine()`（削除）、`is_wasi_03`（`ValidComponent` の private 関連関数。`check_p3` は `deserialize` にインライン化）、`Permission::parse`（`load` の内部）、`launcher` モジュール（`jade_runtime::run` として再公開）、`server` の項目（`pub(crate)`）。
  - 公開のまま: `jade_runtime::run` と `Executor::DEFAULT_APP`（main.rs）、`Executor::{new, with_target, load, run}`（`with_target` はホストでも Pulley を読むためのテスト用。Engine は漏らさない）、`ValidCwasm::read`、`ValidComponent::kind` と `Kind`（`kind` の戻り値と `allows_socket` の引数）、`Permission::{load, GUEST_BIND_IP, allows_socket}`。`allows_socket` は「Service にソケットを与えない」などの規則をゲストを動かさず検証できる唯一の手段なので公開した。
  - テストの変更: `is_wasi_03` と `Permission::parse` の直接テストは、`Executor::load`（コンポーネントをその場でコンパイル）と `Permission::load`（一時ファイル）経由に置き換えた。Pulley でコンパイルしたコンポーネントを `Executor::with_target(Pulley)` で読み、`with_target(Native)` で拒否されることを確認する（ホストでは Native のコンパイルができないため）。

## ADR-016 UI は CPU 描画を先に行い、GPU と DRM 基盤は保留する（2026-12-02）
- 決定: UI は CPU 描画とフレームバッファ出力で先に作る。GPU アクセラレーションは後回しにし、G2.1 以降（汎用 DRM 基盤）と GPU ドライバの移植は保留する。カーネルは Rust 製（Asterinas）を優先する（ユーザーの決定）。
- 理由: CPU 描画なら GPU ドライバも DRM も不要で、QEMU と実機（UEFI が初期化した画面）の両方で早く動かせる。GPU の経路は、NVIDIA open modules + NVRM（Haiku の先例）を選ぶと DRM 基盤が要らない可能性があり、先に DRM 基盤を作ると無駄になる恐れがある。
- 候補の UI ライブラリ: BUI（C11、CPU のソフトウェアラスタライザが既定、`BuiRaster` でピクセル配列に出力可能、wasm は wasip1 のみ）。ライセンスは GPL-3.0-or-later。採用は ADR-018 で決定。ピクセル形式は既定で不透明の 0x00RRGGBB（alpha 0）で、premultiplied 0xAARRGGBB になるのは `BUI_raster_set_alpha(r, 1)` のときだけ（一次資料で確認、訂正）。
- 次の関門: 今の PVH 直接起動にはブートフレームバッファがなく、Asterinas の simpledrm が登録されない。UEFI 起動か virtio-gpu の 2D 表示が必要。
- 解決（2026-12-02）: `BOOT=uefi`（OVMF、bzImage の EFI handover、GRUB なし）で GOP のフレームバッファが simpledrm に渡り、KMS（dumb buffer と SETCRTC）で CPU 描画した画面をスクリーンショットで確認した。カーネルの変更は不要。詳細は `docs/UEFI_FB.md`。
- 入力: `docs/INPUT.md`（PS/2 でキーとマウスの相対移動が届く。USB と絶対座標は未対応）。

## ADR-017 UI の ABI は jade:ui（ピクセル転送型）を提案（2026-12-02、提案・未実装）
- 提案: ゲストが CPU で描画し、変更した矩形（damage）ごとに `list<u8>` でホスト（jade-runtime）に渡す。ホストは KMS の dumb buffer にコピーするだけにする。入力は p3 の `stream<input-event>`。WIT は `wit/jade-ui/`（`jade:ui@0.1.0`）、設計は `docs/UI_ABI.md`。
- 理由: 共有メモリが使えず、リニアメモリからホストへのコピーは最低 1 回要る。damage で実効コピー量を減らせる。ホストが小さく保て、UI ライブラリ（BUI など GPL のもの）をゲストの wasm 側に閉じ込められる。権限は `display` と `input` の 2 つ。
- 不採用: wasi-gfx は、frame-buffer が全フレームのコピーのみで、ポインタにボタンとホイールがなく、仕様が `wasi-gfx` 組織に移って動いている。描画コマンド型は、GPU の経路が決まった後に別インターフェースとして足せる。
- 未確認: TCG でのコピー時間（ネイティブの memcpy は 4MB で 0.30 ms と実測）、DIRTYFB/SETCRTC の要否、wasmtime 51 の p3 での `bindgen!` と 1 コピー化、evdev の専用スレッド方式。
- 状態: WIT は `wasm-tools component wit` と `wasm-tools validate --features all` を通った。ホストの実装とゲストは未着手。

## ADR-018 UI は BUI を採用し、全アプリを BUI のコンポーネントとして自作する（2026-12-02）
- 決定（ユーザー）: UI ライブラリは BUI を採用する。各アプリは、すべて BUI を使った WASI 0.3 のコンポーネントとして自作する。フォントは当面 BUI 同梱の Inter（欧文）で、日本語は後回し。ポインタ位置の累積（ホストかアプリか）は保留で、ホストが累積する案を推奨している（`docs/UI_ABI.md`）。
- 事実（一次資料、BUI の commit 0e05f386 の clone で確認）: `LICENSE` は GPL-3.0 の本文そのもので、リンク例外はない。BUI 全体は GPL-3.0-or-later、Blender 由来部分は GPL-2.0-or-later（THIRD_PARTY_NOTICES.md）。ファイルの SPDX は GPL-2.0-or-later が 435、BSD-3 が 91、Apache-2.0 が 37 など。同梱の第三者コード: Inter（SIL OFL 1.1）、FreeType（FTL）、stb_truetype、Wuffs、libjpeg-turbo、libwebp。
- 影響（推測、法的助言ではない）: BUI を静的に含むアプリ（wasm コンポーネント）は、GPL の条件（対応ソースの提供）を受ける可能性が高い。`apps/` 以下のライセンスを MIT から分ける必要がある。MIT のホスト（jade-runtime）と GPL のゲストを別 wasm として同じプロセス内で動かす場合の扱いは、法的に未決着の論点で、「GPL をゲストに閉じ込める」のは論点を弱めるだけで消さない。
- 最大の技術リスク: BUI の wasm 対応は wasip1（wasi-libc）のみで、我々のランタイムは p3 以外の `wasi:*` の import を拒否する。p1 から p3 へのアダプタは見つからず、p1 の core module をそのままコンポーネント化すると p2 の import が残って拒否される。候補は、(a) wasi-sdk 34 の wasip3 ターゲット（wasi-libc の p3 対応度は未確認）、(c) wasm32-unknown-unknown と自前の最小 libc シム（FreeType、printf、qsort、stdio の shim が大きい）。描画と入力だけの専用ビルドの CMake オプションはなく、FreeType は外せない（`features.json` で image、video、shell、filebrowser、gpu は個別に切れる）。
- 確認済み: ヘッドレスで描画できる（`BUI_raster_create`、`BK_context_new`、`BK_render`、ピクセルは `BUI_raster_pixels`）。入力は `BK_press`、`BK_motion`、`BK_key`、`BK_wheel` などで注入できる。
- 日本語: 既定の埋め込みフォントは Inter のみで CJK 非対応。`BUI_text_add_font` で外部フォントを登録できるため、OFL の CJK フォントの埋め込みが必要になる。
- 次: wasi-sdk 34 の wasip3 ターゲットで BUI のヘッドレス描画を wasm コンポーネント（p3 の import のみ）にできるかの検証（スパイク）。

## ADR-019 WASI を続け、UI ライブラリを wasm 向けの Rust 製に替える（2026-12-03）
- 決定（ユーザー）: WASI の利点（サンドボックス、言語非依存のアプリ基盤、カーネルからの独立）を受けるため、WASI 0.3 を続ける。UI ライブラリは BUI をやめ、Rust 製で WASI 0.3（`wasip3` crate、wasm32 のコンポーネント）と相性のよい CPU 描画のものに替える。ADR-018 の BUI の採用は取り消す。全アプリを自作すること、フォントは当面適当なものでよいこと、ポインタ位置の累積は保留のことは引き続き有効。
- 理由: BUI（C）を WASI 0.3 のコンポーネントにする確立した道がない（wasi-libc の p3 対応が未確認、p1 から p3 へのアダプタがない）。Rust 製なら、これまでに動いた `wasip3` crate と wasm32-unknown-unknown のビルドの延長で作れる見込み。BUI の GPL-3.0-or-later の扱いも不要になる。
- 引き続き有効: ADR-016（CPU 描画を先に）、ADR-017（jade:ui、ピクセル転送型）。UI ライブラリはゲストの wasm の中でピクセル配列に描き、変更した矩形をホストに渡す。
- 次: wasm（WASI 0.3、スレッドなし、ファイルなし）で動き、ピクセル配列に描けて、入力を注入できる Rust 製の UI ライブラリの候補の調査と、ホスト上での小さな検証。

## ADR-020 仕様の確定: CPU + WASI 0.3 + CUI の OS（2026-12-03）
- 決定（ユーザー）: WASI にこだわり、性能よりも WASI の利点（サンドボックス、言語非依存のアプリ、カーネルからの独立）を取る。GPU と GUI はやめ、CPU と CUI の OS にする。
- 理由: GPU をフルに使う高性能な OS には WASI が向かない（GPU の標準 API がない、境界のコピー、wasm の 32 ビットメモリと 128 ビット SIMD、p3 のスレッド）。CUI なら入出力が WASI 0.3 の標準（`wasi:cli` の stdin、stdout、terminal）で完結し、独自の UI の ABI が要らない。Mesa と Vulkan が不要になるので、カーネルを WASI ランタイムが使う機能に向けて削れる（ADR-012 の当初の狙いが再び有効になる）。
- 置き換わる決定（経緯の記録として残す）: ADR-007（GPU の最終目標）、ADR-013（GPU 対応を優先）、ADR-016（GUI を CPU 描画で）、ADR-017（jade:ui）、ADR-018（BUI）、ADR-019（Rust 製の UI ライブラリ）。docs/G2_PLAN.md、docs/GPU_*.md、docs/UI_ABI.md、wit/jade-ui/ は記録として残す。
- 引き続き有効: ADR-001（Asterinas）、ADR-003（起動）、ADR-004〜006、ADR-008〜012、ADR-014、ADR-015。
- 残す成果: jade-runtime と WASI のアプリ、AOT、権限、テスト基盤、カーネルパッチの仕組み、UEFI 起動（BOOT=uefi）、入力の確認（INIT=input）。フレームバッファと入力は、実機の CUI（C5）で使う。
- 整理（2026-12-03、ユーザーの決定）: GPU と GUI の検証用のコード（image/drm-probe と INIT=drm、image/mesa と INIT=mesa）を削除した。image/fb-demo と INIT=fb（C5 で画面に文字を描く土台）、image/input-probe と INIT=input（C5 のキーボード）、BOOT=uefi は残す。git stash の glibc の検証は破棄した。docs/ の調査記録（GPU_G1.md など）に出てくる INIT=drm と INIT=mesa は当時の記録で、今は使えない。

## ADR-021 アプリの起動は jade:process、stdin は Console が単独で読む、Ctrl-C は VEOL と epoch（2026-12-03）
- 決定: (1) アプリは独自の WIT `jade:process@0.1.0`（`wit/jade-process/`）の `launcher.run` で起動する。呼べるのは `/app.caps` か `/apps/<name>.caps` に `spawn` のあるアプリだけで、無ければ `denied`。名前は英数字と `-` だけ（`AppName`）で、起動時に確定した `/apps/*.cwasm` の一覧にあるものだけを起動する。(2) 端末を読むのはホストの `Console` の 1 スレッドだけで、入力を前面のアプリの `ConsoleStdin` にだけ渡す。(3) Ctrl-C は、カーネルの ISIG を切り `VEOL` を `0x03` にして、canonical モードのまま `0x03` で行を確定させ、`Console` が前面の子アプリの実行 future を捨てて `interrupted` にする。(4) 計算で止まらないアプリも止められるよう、`Config::epoch_interruption` を `jade-engine` に入れ、専用スレッドが 10 ms ごとに epoch を進め、各 `Store` は epoch ごとに executor へ制御を返す。時計のスレッドは `spawn` を持つアプリを動かす経路（`Launcher` を作るとき）だけで起動する。(5) 並行する 2 回目の `run` は `busy`、spawn を持つアプリの入れ子が 4 段を超えたら `too-deep` で拒否する（WIT の error-code に追加）。前面の要素は ID を持ち、自分だけを外す。端末が閉じたら、その後に起動した子には最初から EOF の入力を渡す。termios は元の値を保持して終了時に戻す。
- 理由: シェルを普通のアプリのままにし、ホストを汎用の実行器に保てる。読み手が 1 人なら入力の取り合いが起きない。PID 1 へのシグナルに頼らないので、serial-chat から `0x03` を送って決定的にテストできる。canonical のままなので行編集はカーネルに任せられる。
- 確認: ホスト（Pulley）と QEMU（`INIT=runtime APP=shell make test`）で、`apps`、`hello`、`line-echo` の対話と Ctrl-C、`spin` の Ctrl-C、存在しない名前を検査して PASS。
- 影響: `.cwasm` は epoch の設定が入ったので全て作り直しになる（ビルドで自動）。epoch の確認が各ループに入るぶん、ゲストはわずかに遅くなる（未測定）。
- 不採用: 子を OS のプロセスとして fork/exec する案（Asterinas の fork と exec の負荷、`.cwasm` の再読み込み、権限の受け渡しが増える）。ISIG のまま SIGINT を `tokio::signal` で受ける案（PID 1 へのシグナルの扱いが未確認で、テストしにくい）。

