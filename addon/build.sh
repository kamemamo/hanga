#!/bin/sh
# 描画プログラムを作ってアドオンに入れ、Blender のエクステンション（dist/*.zip）にまとめる
#   ./addon/build.sh            → 手元で使う zip
#   ./addon/build.sh --kousho   → 配る zip。描画プログラムに署名して、Apple の公証を受ける
# 署名は、キーチェーンの Developer ID Application の証明書を使う（別のものは SIGN_ID で指定）。
# 公証は、先に 1 回だけ App 用パスワードを登録しておく（名前は NOTARY_PROFILE で変えられる。ふつうは blendrt）:
#   xcrun notarytool store-credentials blendrt --team-id <チーム ID>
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
if [ "${1:-}" = "--kousho" ]; then
    ID="${SIGN_ID:-$(security find-identity -v -p codesigning | sed -n 's/.*"\(Developer ID Application: .*\)"/\1/p' | head -n 1)}"
    [ -n "$ID" ] || { echo "エラー: Developer ID Application の証明書が見つかりません" >&2; exit 1; }
    PROFILE="${NOTARY_PROFILE:-blendrt}"
    codesign --force --sign "$ID" --identifier hanga --options runtime --timestamp addon/hanga/bin/hanga
    codesign --verify --strict addon/hanga/bin/hanga
    # Apple に送るのは描画プログラムだけ。単体の実行ファイルには公証の札を貼れないので、macOS が初回に問い合わせる
    ditto -c -k addon/hanga/bin/hanga target/dist/kousho.zip
    xcrun notarytool submit target/dist/kousho.zip --keychain-profile "$PROFILE" --wait --timeout 30m | tee target/dist/kousho.log
    if ! grep -q 'status: Accepted' target/dist/kousho.log; then
        echo "エラー: 公証を受けられませんでした（上の id で xcrun notarytool log <id> --keychain-profile $PROFILE）" >&2
        exit 1
    fi
fi
# ライセンス文と、組み込んだライブラリの一覧も zip に入れる（アドオンのフォルダには残さない）
python3 tools/licenses.py --check
trap 'rm -f addon/hanga/LICENSE addon/hanga/THIRD_PARTY_LICENSES.md' EXIT
cp LICENSE THIRD_PARTY_LICENSES.md addon/hanga/
"$BLENDER" --factory-startup --command extension build --source-dir addon/hanga --output-dir dist
