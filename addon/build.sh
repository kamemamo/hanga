#!/bin/sh
# 描画プログラムを作ってアドオンに入れ、Blender のエクステンション（dist/*.zip）にまとめる
set -eu
cd "$(dirname "$0")/.."
BLENDER="${BLENDER:-/Applications/Blender.app/Contents/MacOS/Blender}"
# 配る物に、作った人のフォルダ名を残さない
CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~" cargo build --release --target-dir target/dist
if LC_ALL=C grep -qF "$HOME" target/dist/release/hanga; then
    echo "エラー: 実行ファイルに $HOME が残っています" >&2
    exit 1
fi
mkdir -p addon/hanga/bin dist
# 上書きすると署名の食い違いで起動できなくなることがあるので、消してから置く
rm -f addon/hanga/bin/hanga
cp target/dist/release/hanga addon/hanga/bin/hanga
# ライセンス文と、組み込んだライブラリの一覧も zip に入れる（アドオンのフォルダには残さない）
python3 tools/licenses.py --check
trap 'rm -f addon/hanga/LICENSE addon/hanga/THIRD_PARTY_LICENSES.md' EXIT
cp LICENSE THIRD_PARTY_LICENSES.md addon/hanga/
"$BLENDER" --factory-startup --command extension build --source-dir addon/hanga --output-dir dist
