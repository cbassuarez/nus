#!/usr/bin/env bash
# Builds nus.app — a double-clickable macOS bundle of the app (spikes/composite).
#
#   scripts/bundle-mac.sh            release build → dist/nus.app
#   scripts/bundle-mac.sh --debug    debug build   → dist/nus.app
#   NUS_BUNDLE_OUT=/tmp/nus.app scripts/bundle-mac.sh  isolated release artifact
#
# CEF on macOS runs only from a bundle: the Chromium Embedded Framework in
# Contents/Frameworks, and one helper app per subprocess role
# ("nus Helper", "nus Helper (GPU)", … — CEF finds them by name), each built
# from the composite_helper binary. The bundle is signed with your code-signing
# identity when there is one (see NUS_SIGN_IDENTITY below), else ad hoc, which
# is what Apple silicon needs to run it locally; it is not notarized, so on
# another Mac it has to be opened with right-click → Open the first time.
#
# Run once before: scripts/fetch-cef.sh (vendor/cef).
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
profile=release
[[ "${1:-}" == "--debug" ]] && profile=debug

# shellcheck source=/dev/null
. "$root/scripts/env.sh" >/dev/null
framework="$CEF_PATH/Chromium Embedded Framework.framework"
[[ -d "$framework" ]] || { echo "no CEF at $CEF_PATH — run scripts/fetch-cef.sh" >&2; exit 1; }

name=nus
id=dev.nus.app
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
app="${NUS_BUNDLE_OUT:-$root/dist/$name.app}"
[[ "$app" == /* && "$app" == *.app ]] || { echo "NUS_BUNDLE_OUT must be an absolute .app path" >&2; exit 1; }
bin="$root/spikes/composite/target/$profile"

if [[ "${NUS_BUNDLE_SKIP_BUILD:-0}" != 1 ]]; then
  echo "· building ($profile)"
  (cd "$root/spikes/composite" && cargo build $([[ $profile == release ]] && echo --release) --locked --bins -q)
  (cd "$root" && cargo build $([[ $profile == release ]] && echo --release) --locked -p nus-cli -p nus-hold -q)
  (cd "$root" && cargo build --release --locked -q -p nus-render --example icon)
fi
# Catch an incomplete build before replacing an existing bundle. Packaging
# consumes these binaries and never starts another compiler implicitly.
for executable in "$bin/composite" "$bin/composite_helper" "$root/target/$profile/nus-hold" "$root/target/$profile/nus" "$root/target/release/examples/icon"; do
  [[ -x "$executable" ]] || { echo "missing build output: $executable" >&2; exit 1; }
done

echo "· laying out $app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$app/Contents/Frameworks"
cp "$bin/composite" "$app/Contents/MacOS/$name"
cp "$root/target/$profile/nus-hold" "$app/Contents/MacOS/nus-hold"
mkdir -p "$app/Contents/Resources/bin"
cp "$root/target/$profile/nus" "$app/Contents/Resources/bin/nus"
mkdir -p "$app/Contents/Resources/licenses"
cp "$root/LICENSE" "$app/Contents/Resources/licenses/nus.txt"
cp "$root/assets/fonts/"{OFL-*.txt,License-*} "$app/Contents/Resources/licenses/"
cp "$root/assets/icons/LICENSE" "$app/Contents/Resources/licenses/icons.txt"
cp "$CEF_PATH/CREDITS.html" "$app/Contents/Resources/licenses/Chromium.html"
ditto "$framework" "$app/Contents/Frameworks/Chromium Embedded Framework.framework"

plist() { # plist <path> <executable> <identifier> <is-helper>
  local helper_keys=""
  [[ "$4" == 1 ]] && helper_keys="<key>LSUIElement</key><string>1</string>"
  local browser_keys=""
  if [[ "$4" == 0 ]]; then
    browser_keys='<key>CFBundleURLTypes</key><array><dict><key>CFBundleURLName</key><string>dev.nus.web</string><key>CFBundleTypeRole</key><string>Viewer</string><key>CFBundleURLSchemes</key><array><string>http</string><string>https</string></array></dict></array>'
    # Documents nus can open when asked (FILE VIEWERS); Alternate, so
    # installing never makes nus their default. Markdown's type is declared
    # for systems that don't know it.
    browser_keys+='<key>CFBundleDocumentTypes</key><array><dict><key>CFBundleTypeName</key><string>Document</string><key>CFBundleTypeRole</key><string>Viewer</string><key>LSHandlerRank</key><string>Alternate</string><key>LSItemContentTypes</key><array><string>net.daringfireball.markdown</string><string>com.adobe.pdf</string><string>public.json</string><string>public.comma-separated-values-text</string><string>public.tab-separated-values-text</string><string>public.plain-text</string></array></dict></array>'
    browser_keys+='<key>UTImportedTypeDeclarations</key><array><dict><key>UTTypeIdentifier</key><string>net.daringfireball.markdown</string><key>UTTypeDescription</key><string>Markdown document</string><key>UTTypeConformsTo</key><array><string>public.plain-text</string></array><key>UTTypeTagSpecification</key><dict><key>public.filename-extension</key><array><string>md</string><string>markdown</string><string>mdown</string></array><key>public.mime-type</key><array><string>text/markdown</string></array></dict></dict></array>'
  fi
  local icon_key="<key>CFBundleIconFile</key><string>$name.icns</string>"
  cat > "$1" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>$2</string>
  <key>CFBundleDisplayName</key><string>$2</string>
  <key>CFBundleExecutable</key><string>$2</string>
  <key>CFBundleIdentifier</key><string>$3</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleDevelopmentRegion</key><string>English</string>
  $icon_key
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSEnvironment</key><dict><key>MallocNanoZone</key><string>0</string></dict>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrefersDisplaySafeAreaCompatibilityMode</key><false/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>NSCameraUsageDescription</key><string>A page in nus asked to use the camera.</string>
  <key>NSMicrophoneUsageDescription</key><string>A page in nus asked to use the microphone.</string>
  <key>NSBluetoothAlwaysUsageDescription</key><string>A page in nus asked to use Bluetooth.</string>
  <key>NSWebBrowserPublicKeyCredentialUsageDescription</key><string>A page in nus asked to use a passkey.</string>
  $helper_keys
  $browser_keys
</dict></plist>
PLIST
}
plist "$app/Contents/Info.plist" "$name" "$id" 0

for role in "" " (GPU)" " (Renderer)" " (Plugin)" " (Alerts)"; do
  helper="$name Helper$role"
  h="$app/Contents/Frameworks/$helper.app"
  mkdir -p "$h/Contents/MacOS"
  cp "$bin/composite_helper" "$h/Contents/MacOS/$helper"
  suffix=$(echo "$role" | tr -d ' ()' | tr '[:upper:]' '[:lower:]')
  plist "$h/Contents/Info.plist" "$helper" "$id.helper${suffix:+.$suffix}" 1
done

echo "· icon (the white n)"
icons=$(mktemp -d)
"$root/target/release/examples/icon" "$icons/png" >/dev/null
set_=$icons/$name.iconset
mkdir -p "$set_"
for s in 16 32 128 256 512; do
  cp "$icons/png/nus-$s-ink.png" "$set_/icon_${s}x${s}.png"
  cp "$icons/png/nus-$((s * 2))-ink.png" "$set_/icon_${s}x${s}@2x.png"
done
iconutil -c icns "$set_" -o "$app/Contents/Resources/$name.icns"
# A content-named resource invalidates Launch Services' old icon reference on
# the next launch, without restarting the user's Dock or clearing global caches.
icon_file="$name-dock-$(shasum -a 256 "$app/Contents/Resources/$name.icns" | cut -c1-12).icns"
mv "$app/Contents/Resources/$name.icns" "$app/Contents/Resources/$icon_file"
/usr/libexec/PlistBuddy -c "Set :CFBundleIconFile $icon_file" "$app/Contents/Info.plist"
# CEF's Alerts helper can own system notification surfaces. Give every helper
# the same packaged identity rather than the generic application placeholder.
for h in "$app/Contents/Frameworks/"*Helper*.app; do
  mkdir -p "$h/Contents/Resources"
  cp "$app/Contents/Resources/$icon_file" "$h/Contents/Resources/$icon_file"
  /usr/libexec/PlistBuddy -c "Set :CFBundleIconFile $icon_file" "$h/Contents/Info.plist"
done
rm -rf "$icons"

# Signing identity. The keychain remembers "Always Allow" for an app by its
# signature: an ad hoc one changes with every build, so each new build asks
# again for nus's local-state key and Chromium's Safe Storage. A certificate
# keeps the same identity from build to build, so it asks once, ever.
#   NUS_SIGN_IDENTITY="Apple Development: …"  or any code-signing cert name,
#   or its SHA-1 hash (security find-identity -v -p codesigning) when two
#   certificates share the name
# Otherwise a Developer ID Application identity from your keychain, as the
# release workflow signs with (so the keychain trusts local and released
# builds alike), else an Apple Development one. Of several, the one valid
# longest: a renewed certificate keeps its name, and codesign refuses a name
# two certificates share, so it is chosen by hash. With none, a self-signed
# one works too (Keychain Access › Certificate Assistant › Create a
# Certificate…, type Code Signing, named e.g. "nus local", then
# NUS_SIGN_IDENTITY="nus local").
expires() { # expires <sha1>: when that keychain certificate lapses, in epoch seconds
  local end
  end=$(security find-certificate -a -Z -p 2>/dev/null \
    | awk -v h="SHA-1 hash: $1" '$0==h{on=1;next} /^SHA-1 hash:/{on=0} on' \
    | openssl x509 -noout -enddate 2>/dev/null | sed 's/^notAfter=//')
  [[ -n "$end" ]] && date -j -f '%b %e %T %Y %Z' "$end" +%s 2>/dev/null || echo 0
}
sign="${NUS_SIGN_IDENTITY:-}"
label="$sign"
if [[ -z "$sign" ]]; then
  for kind in 'Developer ID Application' 'Apple Development'; do
    best=0
    while read -r hash name; do
      end=$(expires "$hash")
      if (( end > best )); then best=$end; sign=$hash; label="$name"; fi
    done < <(security find-identity -v -p codesigning 2>/dev/null | sed -nE "s/^ *[0-9]+\) ([0-9A-F]{40}) \"(${kind}: [^\"]*)\".*/\1 \2/p")
    [[ -n "$sign" ]] && break
  done
  [[ -n "$sign" ]] && label="$label (until $(date -r "$best" '+%b %Y'))"
fi
if [[ -n "$sign" ]]; then
  echo "· signing as $label"
else
  sign=-
  echo "· signing (ad hoc: the keychain will ask again after each rebuild; see NUS_SIGN_IDENTITY above)"
fi
seal() { # seal <path>: sign it, and stop with codesign's own words if that fails
  local out
  out=$(codesign --force --sign "$sign" "$1" 2>&1) || { printf '%s\n' "$out" >&2; echo "could not sign $1" >&2; exit 1; }
}
# Inside out: the framework, each helper, then the app.
seal "$app/Contents/Frameworks/Chromium Embedded Framework.framework"
for h in "$app/Contents/Frameworks/"*Helper*.app; do
  seal "$h"
done
seal "$app"
codesign --verify --deep --strict "$app"
# Let Finder and Dock observe a bundle update, including an in-place rebuild.
touch "$app"
if [[ "${NUS_BUNDLE_SKIP_REGISTER:-0}" != 1 ]]; then
  /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$app"
fi

echo "✓ $app ($(du -sh "$app" | cut -f1))"
echo "  open it:   open \"$app\""
echo "  or drag it to /Applications. Profiles: ~/Library/Application Support/nus/installs/<channel>/<install>/profile"
