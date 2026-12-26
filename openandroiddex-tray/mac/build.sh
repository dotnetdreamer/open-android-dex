#!/bin/bash
# Builds what the Mac app carries for "stay in the menu bar" and "a phone in Finder" (doc/tray-and-files.md):
#
#   OUT/PlugIns/OpenAndroidDeXFiles.appex   Finder's side: a phone's files         -> Contents/PlugIns
#   OUT/MacOS/oadx-phones                   puts a phone's folder into Finder      -> Contents/MacOS (nowhere else: see phones/main.swift)
#   OUT/Helpers/OpenAndroidDeXBar.app       the icon in the menu bar               -> Contents/Helpers
#   OUT/Helpers/Open Android DeX.app        a phone's screen in a window           -> Contents/Helpers (doc/phone-screen.md)
#
# Only swiftc and cargo, no Xcode project: there is one file list each, below. Needs Xcode for actool (the symbol).
#
#   build.sh OUT
#     OADX_APP_ID    the app these belong to         (com.ccrstech.openandroiddex)
#     OADX_FILES_ID  the name of Finder's side       (the app's, and ".files"; the App Store edition has another)
#     OADX_VERSION   its version                     (from tauri.conf.json)
#     OADX_ARCHS     "arm64 x86_64"                  (this Mac's own)
#     OADX_SIGN      a signing identity              ("-": none, as the app from GitHub is signed)
#     OADX_STORE     1: with the sandbox all of the App Store edition is in
#     OADX_APP_TARGET  where the app itself is built (open-android-dex-tauri/src-tauri/target)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"; ROOT="$(dirname "$HERE")"
OUT="${1:?build.sh OUT}"; mkdir -p "$OUT"; OUT="$(cd "$OUT" && pwd)"
ID="${OADX_APP_ID:-com.ccrstech.openandroiddex}"; FILES_ID="${OADX_FILES_ID:-$ID.files}"
CONF="$ROOT/../open-android-dex-tauri/src-tauri/tauri.conf.json"
VERSION="${OADX_VERSION:-$(sed -n 's/^  "version": "\(.*\)".*/\1/p' "$CONF" 2>/dev/null || true)}"; VERSION="${VERSION:-0.0.0}"
ARCHS="${OADX_ARCHS:-$(uname -m)}"; SIGN="${OADX_SIGN:--}"; STORE="${OADX_STORE:-}"
DEX="${OADX_DEX:-$ROOT/../openandroiddex-wmd/openandroiddex-wmd.dex}"
# Below this the system cannot be told to leave the Mac's own files (.DS_Store) out.
export MACOSX_DEPLOYMENT_TARGET=13.0
TARGET="${CARGO_TARGET_DIR:-$ROOT/target}"; WORK="$TARGET/mac"; mkdir -p "$WORK"
[ -f "$DEX" ] || { echo "no $DEX: npm run wmd first" >&2; exit 1; }

# one program for all processors: name, extra swiftc options, files
swift_all() {
  local name="$1" extra="$2"; shift 2; local made=()
  for a in $ARCHS; do
    local r=aarch64; [ "$a" = x86_64 ] && r=x86_64
    # shellcheck disable=SC2086
    swiftc -O -wmo -swift-version 5 -target "$a-apple-macosx$MACOSX_DEPLOYMENT_TARGET" -module-name "${name//-/_}" $extra \
      -import-objc-header "$HERE/oadx.h" "$@" "$TARGET/$r-apple-darwin/release/liboadx.a" -lsqlite3 -Xlinker -dead_strip -o "$WORK/$name-$a"
    made+=("$WORK/$name-$a")
  done
  lipo -create "${made[@]}" -output "$WORK/$name"; strip -x "$WORK/$name" 2>/dev/null || true
}

plist() { # file, then the inside of its dictionary on stdin
  { echo '<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict>'
    cat; echo '</dict></plist>'; } > "$1"; plutil -lint -s "$1"
}

for a in $ARCHS; do
  r=aarch64; [ "$a" = x86_64 ] && r=x86_64
  (cd "$ROOT" && cargo build --release --lib --target "$r-apple-darwin")
done

# ── Finder's side ────────────────────────────────────────────────────────────
swift_all OpenAndroidDeXFiles "-parse-as-library -application-extension -Xlinker -e -Xlinker _NSExtensionMain" "$HERE/Core.swift" "$HERE/Names.swift" "$HERE"/files/*.swift
X="$OUT/PlugIns/OpenAndroidDeXFiles.appex"; rm -rf "$X"; mkdir -p "$X/Contents/MacOS" "$X/Contents/Resources"
cp "$WORK/OpenAndroidDeXFiles" "$X/Contents/MacOS/"; cp "$DEX" "$X/Contents/Resources/openandroiddex-wmd.dex"
# Our mark in Finder's sidebar (icons/symbol.py), and on the phone's folder (the app's own icon, as a badge).
xcrun actool --compile "$X/Contents/Resources" --platform macosx --minimum-deployment-target "$MACOSX_DEPLOYMENT_TARGET" \
  --output-partial-info-plist "$WORK/actool.plist" "$HERE/files/Symbols.xcassets" > "$WORK/actool.txt" || { cat "$WORK/actool.txt" >&2; exit 1; }
cp "$ROOT/../open-android-dex-tauri/src-tauri/icons/icon.icns" "$X/Contents/Resources/logo.icns"
plist "$X/Contents/Info.plist" <<P
<key>CFBundleIdentifier</key><string>$FILES_ID</string>
<key>CFBundleName</key><string>OpenAndroidDeXFiles</string><key>CFBundleDisplayName</key><string>Open Android DeX</string>
<key>CFBundleExecutable</key><string>OpenAndroidDeXFiles</string><key>CFBundlePackageType</key><string>XPC!</string>
<key>CFBundleShortVersionString</key><string>$VERSION</string><key>CFBundleVersion</key><string>${OADX_BUILD:-$VERSION}</string>
<key>CFBundleSupportedPlatforms</key><array><string>MacOSX</string></array><key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
<key>CFBundleIcons</key><dict><key>CFBundlePrimaryIcon</key><dict><key>CFBundleSymbolName</key><string>openandroiddex</string></dict></dict>
<key>UTExportedTypeDeclarations</key><array><dict>
  <key>UTTypeIdentifier</key><string>$FILES_ID.logo</string><key>UTTypeDescription</key><string>Open Android DeX</string>
  <key>UTTypeConformsTo</key><array><string>com.apple.icon-decoration.badge</string></array><key>UTTypeIconFile</key><string>logo.icns</string>
</dict></array>
<key>NSExtension</key><dict>
  <key>NSFileProviderDecorations</key><array><dict>
    <key>Identifier</key><string>$FILES_ID.logo</string><key>BadgeImageType</key><string>$FILES_ID.logo</string>
    <key>Category</key><string>Badge</string><key>Label</key><string>A phone, by Open Android DeX</string>
  </dict></array>
  <key>NSExtensionPointIdentifier</key><string>com.apple.fileprovider-nonui</string>
  <key>NSExtensionPrincipalClass</key><string>OADXFiles</string>
  <key>NSExtensionFileProviderSupportsEnumeration</key><true/>
  <!-- As many as wait at once cost a thread each; the phone gets eight pieces at a time in any case (phone.rs). -->
  <key>NSExtensionFileProviderDownloadPipelineDepth</key><integer>32</integer>
  <key>NSExtensionFileProviderUploadPipelineDepth</key><integer>32</integer>
  <key>NSExtensionFileProviderMetadataOnlyUploadPipelineDepth</key><integer>16</integer>
</dict>
P

# ── the small command ────────────────────────────────────────────────────────
swift_all oadx-phones "-framework AppKit" "$HERE/Names.swift" "$HERE"/phones/*.swift
mkdir -p "$OUT/MacOS"; cp "$WORK/oadx-phones" "$OUT/MacOS/"

# ── a phone's screen in a window ─────────────────────────────────────────────
# A second program of the app's own crate (src-tauri/src/apps/screen). It is built as Tauri builds the app, into the same
# folder, so neither compiles again what the other has. It lies in an app of its own because the Dock and the menu bar have a
# program's name and picture from there. LSUIElement: it asks for its place in the Dock itself, once it is to have a window.
APP_CRATE="$ROOT/../open-android-dex-tauri/src-tauri"; APP_TARGET="${OADX_APP_TARGET:-$APP_CRATE/target}"
APP_MIN="$(plutil -extract bundle.macOS.minimumSystemVersion raw -o - "$APP_CRATE/tauri.macos.conf.json")"
MADE=()
for a in $ARCHS; do
  r=aarch64; [ "$a" = x86_64 ] && r=x86_64
  (cd "$APP_CRATE" && CARGO_TARGET_DIR="$APP_TARGET" MACOSX_DEPLOYMENT_TARGET="$APP_MIN" \
    cargo build --release --features screen,tauri/custom-protocol --bin openandroiddex-screen --target "$r-apple-darwin")
  MADE+=("$APP_TARGET/$r-apple-darwin/release/openandroiddex-screen")
done
W="$OUT/Helpers/Open Android DeX.app"; rm -rf "$W"; mkdir -p "$W/Contents/MacOS" "$W/Contents/Resources"
lipo -create "${MADE[@]}" -output "$W/Contents/MacOS/Open Android DeX"; strip -x "$W/Contents/MacOS/Open Android DeX" 2>/dev/null || true
cp "$APP_CRATE/icons/icon.icns" "$W/Contents/Resources/"
plist "$W/Contents/Info.plist" <<P
<key>CFBundleIdentifier</key><string>$ID.screen</string><key>CFBundleIconFile</key><string>icon</string>
<key>CFBundleName</key><string>Open Android DeX</string><key>CFBundleExecutable</key><string>Open Android DeX</string><key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$VERSION</string><key>CFBundleVersion</key><string>${OADX_BUILD:-$VERSION}</string>
<key>CFBundleSupportedPlatforms</key><array><string>MacOSX</string></array><key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string><key>LSUIElement</key><true/><key>NSHighResolutionCapable</key><true/>
P

# ── the icon in the menu bar ─────────────────────────────────────────────────
if ls "$HERE"/bar/*.swift >/dev/null 2>&1; then
  swift_all OpenAndroidDeXBar "" "$HERE/Core.swift" "$HERE"/bar/*.swift
  B="$OUT/Helpers/OpenAndroidDeXBar.app"; rm -rf "$B"; mkdir -p "$B/Contents/MacOS" "$B/Contents/Resources"
  cp "$WORK/OpenAndroidDeXBar" "$B/Contents/MacOS/"
  plist "$B/Contents/Info.plist" <<P
<key>CFBundleIdentifier</key><string>$ID.bar</string>
<key>CFBundleName</key><string>Open Android DeX</string><key>CFBundleExecutable</key><string>OpenAndroidDeXBar</string><key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$VERSION</string><key>CFBundleVersion</key><string>${OADX_BUILD:-$VERSION}</string>
<key>CFBundleSupportedPlatforms</key><array><string>MacOSX</string></array><key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string><key>LSUIElement</key><true/><key>NSHighResolutionCapable</key><true/>
P
fi
# When no adb server runs, the icon or the window starts one, and then macOS may ask for the local network in its name: with
# the app's own words, and only for the announcements listed here (an unlisted one is dropped without a word).
APP="$APP_CRATE/Info${STORE:+.appstore}.plist"
for b in "$OUT"/Helpers/*.app; do
  plutil -insert NSLocalNetworkUsageDescription -string "$(plutil -extract NSLocalNetworkUsageDescription raw -o - "$APP")" "$b/Contents/Info.plist"
  plutil -insert NSBonjourServices -json "$(plutil -extract NSBonjourServices json -o - "$APP")" "$b/Contents/Info.plist"
done

# ── signed, from the inside out ──────────────────────────────────────────────
S=(codesign --force --sign "$SIGN" --options runtime); [ "$SIGN" = - ] || S+=(--timestamp)
"${S[@]}" --entitlements "$HERE/files/Files.entitlements" "$X"
# These are started by the app or by the icon, and in the App Store edition are in the app's sandbox with it.
CHILD=(); [ -n "$STORE" ] && CHILD=(--entitlements "$HERE/inside.entitlements")
"${S[@]}" ${CHILD[@]+"${CHILD[@]}"} --identifier "$ID.phones" "$OUT/MacOS/oadx-phones"
for b in "$OUT"/Helpers/*.app; do "${S[@]}" ${CHILD[@]+"${CHILD[@]}"} "$b"; done
find "$OUT" -type f -perm +111 -path '*MacOS*' -exec ls -l {} \; | awk '{print $5, $9}'
