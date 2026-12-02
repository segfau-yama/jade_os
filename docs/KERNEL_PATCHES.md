# カーネルパッチ基盤

`kernel/asterinas`（サブモジュール、v0.19.0 に固定）は変更しない。変更は `kernel/patches/NNNN-*.patch`（`git format-patch` 形式）に置き、ビルド時に作業ツリー `build/asterinas-src` へ順に適用する。パッチが 0 個のときの作業ツリーはサブモジュールと同一内容。

## 仕組み
| 項目 | 内容 |
| :-- | :-- |
| 作業ツリー | `git -C kernel/asterinas worktree add --detach build/asterinas-src <サブモジュールの HEAD>`（サブモジュールの gitdir に登録されるが、サブモジュールの作業ツリーと `git status` は汚れない） |
| 適用 | `scripts/kernel-patches.sh prepare`（`image/build.sh` が毎回呼ぶ）。`git reset --hard` と `git clean`（`target/` は除く）で基準に戻し、`git am` で適用。再実行は冪等。パッチと基準が前回と同じなら何もしない（ファイルの mtime が変わらず cargo のキャッシュが効く） |
| docker 内 | 作業ツリーを `/root/jade_os/kernel/asterinas` に bind mount で重ねる。cargo-osdk（名前付きボリュームにインストール済み）に元のパスが埋め込まれているため。ビルド手順（`cd kernel/asterinas`、`cargo osdk`、`Cargo.lock` の seed、`DOCKER_IMAGE_VERSION` 検査）は変更なし |
| 注意 | cargo-osdk 自体（`osdk/`）へのパッチは、ボリュームの再インストール（`ASTERINAS_TAG` 変更）まで反映されない。作業ツリーの `.git` はホストのパスを指すため、docker 内では git が使えない（ビルドでは使わない） |
| ビルドキャッシュ | `build/asterinas-src/target`。`make clean` で消える（`kernel/asterinas/target` は以後使われない） |

## 使い方
| やりたいこと | コマンド |
| :-- | :-- |
| 作業ツリーを作る・パッチを適用する | `make kernel-src` |
| 編集 | `build/asterinas-src` で普通に編集し、`git add -A && git commit`（コミット 1 つがパッチ 1 つ。メッセージが件名になる） |
| 試しにビルド | `KERNEL_SRC_KEEP=1 make build`（コミット前の変更を含めてビルド。付けないと未エクスポートの変更があるときエラーで止まる。変更を勝手に消さないため） |
| パッチを書き出す | `make patches`（`kernel/patches/` の `NNNN-*.patch` を作り直す。コミットが必須。基準はサブモジュールの HEAD） |
| パッチを消す | `kernel/patches/` のファイルを消して `make build`（作業ツリーは基準に戻る） |
| 基準（Asterinas のバージョン）を上げる | サブモジュールを更新して `make kernel-src`。適用に失敗したらエラーで止まる。作業ツリーで `git am --3way` 等で直し、`make patches` |

## 規約
- 1 パッチは 1 つの論理的な変更。件名は `drm: ...`、`core: ...` のようにコンポーネント名を前置する。
- 新しいコンポーネント（クレート）は丸ごと 1 パッチでよい。既存コードへの変更は最小に。
- `kernel/patches/.gitkeep` だけの状態が既定（パッチなし）。
