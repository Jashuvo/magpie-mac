#!/bin/bash
# Builds Magpie.app on a Mac, signs it and zips it. The result is in build/.
#
#   scripts/build-app.sh                for this kind of Mac
#   scripts/build-app.sh --universal    for Apple chips and Intel in one app
#
# SIGN_IDENTITY  who signs: the name of a certificate in your keychain. Without it the app is signed "ad hoc", which
#                is fine for trying it, but macOS then forgets its permissions at every new build (docs/SIGNING.md).
# BUNDLE_ID      another id for the app, for a fork. Without it: app.magpie.personal
set -euo pipefail
cd "$(dirname "$0")/.."
[ "$(uname)" = Darwin ] || { echo "This needs a Mac. On other systems: cargo test -p magpie-core" >&2; exit 1; }
command -v cargo >/dev/null || { echo "Rust is missing. Get it from https://rustup.rs" >&2; exit 1; }
xcrun --find codesign >/dev/null 2>&1 || { echo "Apple's Command Line Tools are missing. Run: xcode-select --install" >&2; exit 1; }

IDENTITY="${SIGN_IDENTITY:--}"
ID="${BUNDLE_ID:-app.magpie.personal}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' app/Cargo.toml | head -1)"
case "$(uname -m)" in arm64) TARGETS="aarch64-apple-darwin" ;; *) TARGETS="x86_64-apple-darwin" ;; esac
if [ "${1:-}" = "--universal" ]; then TARGETS="aarch64-apple-darwin x86_64-apple-darwin"; fi

SDK="$(xcrun --show-sdk-version)"
if [ "${SDK%%.*}" -lt 26 ]; then
  echo "Note: this Mac has the macOS $SDK SDK. The app builds, but macOS gives it the look from before macOS 26."
fi

for t in $TARGETS; do
  if command -v rustup >/dev/null; then rustup target add "$t" >/dev/null; fi
  cargo build --locked --target-dir target --release -p magpie --target "$t"
done

APP="build/Magpie.app"
rm -rf build/Magpie.app "build/Magpie-$VERSION.zip"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
FILES=""
for t in $TARGETS; do FILES="$FILES target/$t/release/Magpie"; done
# shellcheck disable=SC2086
lipo -create -output "$APP/Contents/MacOS/Magpie" $FILES
cp packaging/AppIcon.icns packaging/MenuIcon.png LICENSE THIRD-PARTY-NOTICES.txt "$APP/Contents/Resources/"
sed -e "s/@BUNDLE_ID@/$ID/" -e "s/@VERSION@/$VERSION/" -e "s/@BUILD@/$(date -u +%Y%m%d%H%M)/" packaging/Info.plist > "$APP/Contents/Info.plist"
plutil -lint -s "$APP/Contents/Info.plist"
printf 'APPL????' > "$APP/Contents/PkgInfo"

codesign --force --sign "$IDENTITY" --identifier "$ID" --timestamp=none "$APP"
codesign --verify --strict "$APP"
ditto -c -k --keepParent "$APP" "build/Magpie-$VERSION.zip"

echo
echo "Done: $APP and build/Magpie-$VERSION.zip"
if [ "$IDENTITY" = - ]; then echo "Signed ad hoc. For permissions that last, see docs/SIGNING.md."; fi
