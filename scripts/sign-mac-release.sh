#!/usr/bin/env bash
set -euo pipefail
app="$1"
channel="${2:-stable}"
# Signing and notarization are one step: all six or none. A preview with an
# incomplete set keeps its ad-hoc signature and says so; a stable or a release
# candidate (rc) refuses.
required=(MACOS_CERTIFICATE MACOS_CERTIFICATE_PASSWORD MACOS_SIGN_IDENTITY)
if [[ "$app" != --check-identity ]]; then
  required+=(APPLE_API_KEY APPLE_API_KEY_ID APPLE_API_ISSUER)
fi
missing=()
for v in "${required[@]}"; do [[ -n "${!v:-}" ]] || missing+=("$v"); done
if (( ${#missing[@]} )); then
  [[ "$channel" != stable && "$channel" != rc ]] || { echo "Stable releases and release candidates require Developer ID signing and notarization; not set: ${missing[*]}" >&2; exit 1; }
  echo "Preview retains its ad-hoc signature (not set: ${missing[*]})."
  exit 0
fi
umask 077
scratch=$(mktemp -d)
keychain="$scratch/release.keychain-db"
keychain_password=$(openssl rand -hex 32)
# codesign uses the search list for intermediate certificates even when
# --keychain restricts which private key it can use. Restore it on exit.
previous=()
restore=0
cleanup() {
  security delete-keychain "$keychain" >/dev/null 2>&1 || true
  if (( restore )); then
    security list-keychains -d user -s ${previous[@]+"${previous[@]}"} || echo "Could not restore keychain search list" >&2
  fi
  rm -rf "$scratch"
}
trap cleanup EXIT
trap 'echo "Mac signing stopped at line $LINENO" >&2' ERR
security list-keychains -d user > "$scratch/search"
while IFS= read -r path; do
  [[ -z "$path" ]] || previous+=("$path")
done < <(sed -E 's/^[[:space:]]*"//;s/"[[:space:]]*$//' "$scratch/search")
echo "Importing the release certificate into a temporary keychain"
printf '%s' "$MACOS_CERTIFICATE" | base64 --decode > "$scratch/certificate.p12"
restore=1
security create-keychain -p "$keychain_password" "$keychain"
security set-keychain-settings -lut 21600 "$keychain"
security unlock-keychain -p "$keychain_password" "$keychain"
security list-keychains -d user -s "$keychain" ${previous[@]+"${previous[@]}"}
security import "$scratch/certificate.p12" -k "$keychain" -P "$MACOS_CERTIFICATE_PASSWORD" -T /usr/bin/codesign >/dev/null
echo "Validating the configured Developer ID Application identity"
identity=$(python3 "$(dirname "$0")/mac-identity.py" "$keychain")
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$keychain_password" "$keychain" >/dev/null
if [[ "$app" == --check-identity ]]; then
  echo "Checking private key access with a disposable signing dry run"
  printf 'int main(void) { return 0; }\n' | xcrun clang -x c - -o "$scratch/probe"
  codesign --dryrun --force --timestamp=none --keychain "$keychain" --sign "$identity" "$scratch/probe"
  exit 0
fi
printf '%s' "$APPLE_API_KEY" > "$scratch/AuthKey.p8"
echo "Signing nested code and app"
cat > "$scratch/entitlements.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>com.apple.security.cs.allow-jit</key><true/>
<key>com.apple.security.cs.allow-unsigned-executable-memory</key><true/>
<key>com.apple.security.cs.disable-library-validation</key><true/>
</dict></plist>
PLIST
sign() { codesign --force --timestamp --options runtime --keychain "$keychain" --sign "$identity" --entitlements "$scratch/entitlements.plist" "$1"; }
# Sign nested Mach-O code first, then its enclosing bundles. --deep is for
# verification, never a substitute for inside-out signing.
while IFS= read -r -d '' path; do
  if file -b "$path" | grep -q 'Mach-O'; then sign "$path"; fi
done < <(find "$app/Contents" -type f -perm -111 -print0)
sign "$app/Contents/Frameworks/Chromium Embedded Framework.framework"
for helper in "$app/Contents/Frameworks/"*Helper*.app; do sign "$helper"; done
sign "$app"
codesign --verify --deep --strict "$app"
ditto -c -k --sequesterRsrc --keepParent "$app" "$scratch/notarize.zip"
echo "Submitting for Apple notarization"
xcrun notarytool submit "$scratch/notarize.zip" --key "$scratch/AuthKey.p8" --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER" --wait --timeout 30m
xcrun stapler staple "$app"
xcrun stapler validate "$app"
spctl --assess --type execute --verbose "$app"
