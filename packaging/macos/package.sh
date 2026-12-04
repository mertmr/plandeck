#!/usr/bin/env bash
# Builds PlanDeck.app from the two release binaries, signs it with a Developer ID certificate,
# notarizes and staples it, and writes a .zip and a .dmg to dist/. Run through `mise run dist:macos`.
#
# Usage: packaging/macos/package.sh <version>    (for example 0.1.0)
#
# Environment (all optional):
#   SIGN_IDENTITY          identity to sign with (default: the Developer ID Application identity in the keychain)
#   SIGN_KEYCHAIN          keychain that holds the identity
#   NOTARY_PROFILE         notarytool keychain profile (default: plandeck-notary), see `xcrun notarytool store-credentials`
#   APPLE_API_KEY_PATH, APPLE_API_KEY_ID, APPLE_API_ISSUER_ID
#                          App Store Connect API key to notarize with instead of the keychain profile (used in CI)
#   SKIP_NOTARIZE=1        sign only (for a quick local check)
set -euo pipefail

version="${1:?usage: package.sh <version>}"
if [[ -z "${SIGN_IDENTITY:-}" ]]; then
  SIGN_IDENTITY="$(security find-identity -v -p codesigning ${SIGN_KEYCHAIN:+"$SIGN_KEYCHAIN"} \
    | awk '/Developer ID Application/ {print $2; exit}')"
  [[ -n "$SIGN_IDENTITY" ]] || { echo "No Developer ID Application certificate in the keychain" >&2; exit 1; }
fi
if [[ -n "${APPLE_API_KEY_PATH:-}" ]]; then
  notary_auth=(--key "$APPLE_API_KEY_PATH" --key-id "${APPLE_API_KEY_ID:?}" --issuer "${APPLE_API_ISSUER_ID:?}")
else
  notary_auth=(--keychain-profile "${NOTARY_PROFILE:-plandeck-notary}")
fi
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"

dist="dist"
app="$dist/PlanDeck.app"
zip="$dist/PlanDeck-v$version-macos-universal.zip"
dmg="$dist/PlanDeck-v$version-macos-universal.dmg"
rm -rf "$app" "$zip" "$dmg" "$dist/dmg"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

lipo -create -output "$app/Contents/MacOS/plandeck" \
  target/aarch64-apple-darwin/release/plandeck \
  target/x86_64-apple-darwin/release/plandeck
sed "s/__VERSION__/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
cp CREDITS.md assets/fonts/OFL.txt packaging/macos/PlanDeck.icns "$app/Contents/Resources/"

sign_args=(--force --timestamp --sign "$SIGN_IDENTITY")
if [[ -n "${SIGN_KEYCHAIN:-}" ]]; then sign_args+=(--keychain "$SIGN_KEYCHAIN"); fi

# Hardened runtime is required for notarization.
codesign "${sign_args[@]}" --options runtime "$app"
codesign --verify --strict --verbose=2 "$app"

notarize() {
  if [[ "${SKIP_NOTARIZE:-}" == 1 ]]; then echo "Skipping notarization of $1"; return; fi
  local out id status
  echo "Notarizing $1 (Apple usually takes a few minutes)"
  out="$(xcrun notarytool submit "$1" "${notary_auth[@]}" --wait --timeout 4h --output-format json)"
  echo "$out"
  id="$(plutil -extract id raw - <<<"$out")"
  status="$(plutil -extract status raw - <<<"$out")"
  if [[ "$status" != "Accepted" ]]; then
    xcrun notarytool log "$id" "${notary_auth[@]}" || true
    echo "Notarization of $1 failed: $status" >&2
    exit 1
  fi
}

# Notarize the app (submitted as a zip), then staple the ticket so it opens offline too.
ditto -c -k --norsrc --noextattr --keepParent "$app" "$dist/notarize.zip"
notarize "$dist/notarize.zip"
rm "$dist/notarize.zip"
[[ "${SKIP_NOTARIZE:-}" == 1 ]] || xcrun stapler staple "$app"

ditto -c -k --norsrc --noextattr --keepParent "$app" "$zip"

# Disk image with an Applications shortcut to drag the app onto.
mkdir -p "$dist/dmg"
cp -R "$app" "$dist/dmg/"
ln -s /Applications "$dist/dmg/Applications"
hdiutil create -volname PlanDeck -srcfolder "$dist/dmg" -ov -format UDZO "$dmg"
rm -rf "$dist/dmg"
codesign "${sign_args[@]}" "$dmg"
notarize "$dmg"
if [[ "${SKIP_NOTARIZE:-}" != 1 ]]; then
  xcrun stapler staple "$dmg"
  spctl --assess --type exec --verbose=2 "$app"
  spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
fi
echo "Wrote $zip and $dmg"
