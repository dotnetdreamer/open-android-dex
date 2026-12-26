#!/bin/bash
# The Mac App Store edition of Open Android DeX, from this repo to App Store
# Connect. README.md beside this file says what a Mac needs before the first
# run, and what is left to do on Apple's site afterwards.
#
#   ./appstore.sh build    build, sign and package the app, and have Apple check it
#   ./appstore.sh test     take the app out of that package, to run on this Mac
#   ./appstore.sh upload   send that package to App Store Connect
#
# The repo itself is only read. Everything is made in ~/Library/Caches.
# With OADX_ANYWAY=1, build makes a test build: it takes any source, its package
# has _test in its name, and upload never sends it. test needs OADX_ANYWAY=1 too
# then, or it takes the package that upload sends.
set -Eeuo pipefail
export PATH="$PATH:/usr/local/bin:/opt/homebrew/bin:$HOME/.cargo/bin"

HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
TAURI="$REPO/open-android-dex-tauri/src-tauri"
PROFILE="$TAURI/embedded.provisionprofile"
FILES_PROFILE="$TAURI/embedded.files.provisionprofile" # of Finder's side, if there is one (README.md)
WORK="${OADX_APPSTORE_WORK:-$HOME/Library/Caches/open-android-dex-appstore}"
RELEASES=https://github.com/dotnetdreamer/open-android-dex/releases/download
APPLE_ID=6847154992 # the app's number in the App Store

die() { printf '\nStopped: %s\n' "$*" >&2; exit 1; }
say() { printf '\n== %s\n' "$*"; }
conf() { plutil -extract "$2" raw -o - "$TAURI/$1"; }

[ "$(uname)" = Darwin ] || die "this needs a Mac. Apple's tools run nowhere else."
NAME="$(conf tauri.conf.json productName)"
BUNDLE_ID="$(conf tauri.conf.json identifier)"
# Finder's side has another name here than in the edition from GitHub (.files). macOS keeps a folder for each such name,
# and when a program with another signature comes for it, the person is asked. Whoever changed editions would be.
FILES_ID="$BUNDLE_ID.finder"
VERSION="$(conf tauri.conf.json version)"
BUILD="$(conf tauri.appstore.conf.json bundle.macOS.bundleVersion)"
BUILT="$WORK/target/universal-apple-darwin/release/bundle/macos/$NAME.app"
APP="$WORK/out/$NAME.app"
PKG="$WORK/out/${NAME}_${VERSION}_$BUILD${OADX_ANYWAY:+_test}.pkg"
PASSED="$PKG.passed" # the checksum of the package that passed every check

# adb, scrcpy and the phone's launcher come out of the GitHub release of this
# version, so that release has to exist and its phone side has to be this one.
check_release() {
  local tag="v$VERSION"
  cd "$REPO"
  git rev-parse -q --verify "$tag^{commit}" >/dev/null ||
    git fetch -q origin "refs/tags/$tag:refs/tags/$tag" ||
    die "$tag is not released on GitHub yet. Publish it there first, then run this again."
  if [ -z "${OADX_ANYWAY:-}" ] &&
    ! git diff --quiet "$tag" -- openandroiddex-launcher openandroiddex-wmd openandroiddex-scrcpy; then
    die "the phone's side has changed since $tag, so that release no longer matches this source.
Publish a new release on GitHub first. To only try this source, set OADX_ANYWAY=1: upload never sends that build."
  fi
  [ -z "$(git status --porcelain -- open-android-dex-tauri)" ] ||
    echo "Note: changes that are not committed yet go into this build."
}

fetch_release() { # <folder> <the Mac's name in the release>
  local dir="$WORK/release/$VERSION/$1" url="$RELEASES/v$VERSION/Open.Android.DeX_${VERSION}_macos_$2.app.zip"
  [ -d "$dir/$NAME.app" ] && return
  echo "downloading $url"
  rm -rf "$dir" "$dir.part"
  mkdir -p "$dir.part"
  curl --fail --location --show-error --silent --retry 3 -o "$dir.part/app.zip" "$url" || die "could not download it."
  ditto -xk "$dir.part/app.zip" "$dir.part"
  rm "$dir.part/app.zip"
  mv "$dir.part" "$dir"
}

build() {
  local missing=""
  [ -f "$PROFILE" ] || missing+=$'\n'"- The provisioning profile is missing: $PROFILE"
  command -v npm >/dev/null || missing+=$'\n'"- Node is not installed."
  command -v cargo >/dev/null || missing+=$'\n'"- Rust is not installed."
  # Apple's check, the last step, needs the API key. Only a test build may go without.
  connect || [ -n "${OADX_ANYWAY:-}" ] || missing+=$'\n'"- $WHY"
  [ -z "$missing" ] || die "this Mac is not set up yet (README.md, Once per Mac).$missing"

  say "$NAME $VERSION, build $BUILD${OADX_ANYWAY:+, for testing only}"
  check_release
  rm -f "$PKG" "$PASSED"
  fetch_release arm apple-silicon
  fetch_release x86 intel

  say "a copy of the source, with the release's adb, scrcpy and launcher"
  local src="$WORK/src/open-android-dex-tauri" bin="$WORK/src/open-android-dex-tauri/src-tauri/resources/bin"
  local arm="$WORK/release/$VERSION/arm/$NAME.app/Contents/Resources/resources/bin"
  local x86="$WORK/release/$VERSION/x86/$NAME.app/Contents/Resources/resources/bin"
  rm -rf "$WORK/src"
  mkdir -p "$WORK/src"
  (cd "$REPO" && git ls-files -co --exclude-standard -z -- \
    open-android-dex-tauri openandroiddex-pmos openandroiddex-remote openandroiddex-scrcpy openandroiddex-tray openandroiddex-tun |
    tar -cf - --null -T -) | tar -xf - -C "$WORK/src"
  cp "$PROFILE" "$src/src-tauri/embedded.provisionprofile"
  chmod 644 "$src/src-tauri/embedded.provisionprofile"
  if [ -f "$FILES_PROFILE" ]; then
    cp "$FILES_PROFILE" "$src/src-tauri/embedded.files.provisionprofile"
    chmod 644 "$src/src-tauri/embedded.files.provisionprofile"
  fi
  mkdir -p "$bin"
  cp -a "$arm/." "$bin/"
  lipo -create "$arm/scrcpy" "$x86/scrcpy" -output "$bin/scrcpy"
  chmod 755 "$bin/scrcpy" "$bin/adb"
  "$HERE/adb-unwind/build-adb.sh" "$arm/adb" "$bin"

  say "building for both kinds of Mac"
  if command -v rustup >/dev/null; then rustup target add aarch64-apple-darwin x86_64-apple-darwin; fi
  cd "$src"
  npm ci --no-audit --no-fund
  # Unsigned here: the next step signs. Tauri would try to if it saw any of these.
  # OADX_BUILD: the parts below carry the app's own number, or Apple's check says that they do not match (90473).
  env -u APPLE_SIGNING_IDENTITY -u APPLE_ID -u APPLE_PASSWORD -u APPLE_TEAM_ID -u APPLE_API_KEY \
    -u APPLE_API_ISSUER -u APPLE_API_KEY_PATH -u APPLE_CERTIFICATE -u APPLE_CERTIFICATE_PASSWORD \
    SKIP_LAUNCHER_APK=1 SKIP_WMD_DEX=1 SKIP_SCRCPY_SERVER=1 OADX_BUILD="$BUILD" OADX_FILES_ID="$FILES_ID" CARGO_TARGET_DIR="$WORK/target" \
    nice npx tauri build --target universal-apple-darwin --config src-tauri/tauri.appstore.conf.json --bundles app

  say "signing"
  sign_job
  if [ -z "$WHY" ]; then
    say "Apple checks the package (nothing is uploaded)"
    asc --validate-app -f "$PKG" -t macos || die "the package did not pass Apple's check. The reason is above."
  else
    echo "Not checked with Apple: $WHY"
  fi
  if [ -n "${OADX_ANYWAY:-}" ]; then
    say "done, for testing only: $PKG"
    echo "Try the app with OADX_ANYWAY=1 ./appstore.sh test"
    return
  fi
  checksum > "$PASSED"
  say "done: $PKG"
  echo "Try the app with ./appstore.sh test, then send it with ./appstore.sh upload"
}

checksum() { shasum -a 256 < "$PKG"; }

# Signing runs as a one-off job of macOS itself, in the logged-in session, where
# the keychain with the certificates is open. It also keeps the package clean:
# macOS tags every file an app like VS Code writes (com.apple.provenance), and
# productbuild would put each tag in the package as a ._ file. The job works on
# the copy in ~/Library/Caches, because macOS keeps such jobs out of Documents.
sign_job() {
  local label="$BUNDLE_ID.appstore-sign" job="$WORK/sign.plist" status="$WORK/sign.status" i
  rm -f "$job" "$status" "$WORK/sign.log"
  plutil -create xml1 "$job"
  plutil -insert Label -string "$label" "$job"
  plutil -insert RunAtLoad -bool true "$job"
  plutil -insert StandardOutPath -string "$WORK/sign.log" "$job"
  plutil -insert StandardErrorPath -string "$WORK/sign.log" "$job"
  plutil -insert EnvironmentVariables -json "{}" "$job"
  plutil -insert EnvironmentVariables.OADX_APPSTORE_WORK -string "$WORK" "$job"
  plutil -insert EnvironmentVariables.OADX_ANYWAY -string "${OADX_ANYWAY:-}" "$job"
  plutil -insert ProgramArguments -json "[]" "$job"
  plutil -insert ProgramArguments.0 -string /bin/bash "$job"
  plutil -insert ProgramArguments.1 -string "$WORK/src/open-android-dex-tauri/appstore/appstore.sh" "$job"
  plutil -insert ProgramArguments.2 -string _sign "$job"
  launchctl bootstrap "gui/$(id -u)" "$job" || die "could not start the signing job. Log in on this Mac's own screen first."
  echo "If macOS asks about the keychain, type your Mac password and choose Always Allow."
  for ((i = 0; i < 900; i++)); do [ -s "$status" ] && break; sleep 1; done
  launchctl bootout "gui/$(id -u)/$label" 2>/dev/null || true
  [ "$(cat "$status" 2>/dev/null)" = OK ] || { tail -15 "$WORK/sign.log" >&2; die "signing failed. The whole log: $WORK/sign.log"; }
}

sign() {
  trap 'echo FAILED > "$WORK/sign.status"' EXIT
  local p="$WORK/profile.plist" ent="$WORK/entitlements.plist" bin="$APP/Contents/Resources/resources/bin"
  local team cert="" inst i h sha ids
  security cms -D -i "$PROFILE" > "$p"
  team="$(plutil -extract TeamIdentifier.0 raw -o - "$p")"
  [ "$(plutil -extract 'Entitlements.com\.apple\.application-identifier' raw -o - "$p")" = "$team.$BUNDLE_ID" ] ||
    die "the provisioning profile is for another app."
  ids="$(security find-identity -v)"
  for ((i = 0; i < $(plutil -extract DeveloperCertificates raw -o - "$p"); i++)); do
    sha="$(plutil -extract "DeveloperCertificates.$i" raw -o - "$p" | base64 -d | shasum -a 1 | cut -d' ' -f1 | tr a-f A-F)"
    case "$ids" in *"$sha"*) cert="$sha" ;; esac
  done
  [ -n "$cert" ] || die "the Apple Distribution certificate of this profile is not in the keychain."
  inst="$(awk -v t="($team)" '/3rd Party Mac Developer Installer/ && index($0, t) { print $2; exit }' <<<"$ids")"
  [ -n "$inst" ] || die "the 3rd Party Mac Developer Installer certificate is not in the keychain."

  mkdir -p "$WORK/out"
  rm -rf "$APP" "$PKG"
  ditto --noextattr --norsrc "$BUILT" "$APP"
  cp -X "$PROFILE" "$APP/Contents/embedded.provisionprofile"
  chmod -R a+rX "$APP"
  # App Review rejects a program that names this private function (adb-unwind/).
  if grep -rlaF _dyld_find_unwind_sections "$APP"; then die "a private function is named in the files above."; fi

  # What the app carries for the menu bar, for a phone's screen and for a phone in Finder (openandroiddex-tray/mac). Finder's
  # side is started by macOS and has a sandbox of its own; the others are started by the app or its icon and share the app's.
  local files="$APP/Contents/PlugIns/OpenAndroidDeXFiles.appex" fent="$WORK/entitlements.files.plist"
  cp "$REPO/openandroiddex-tray/mac/files/Files.entitlements" "$fent"
  # The store wants a folder shared with the app to be named (90360). Only the older kind of this extension keeps files in
  # one, so nothing is ever put there. A name that begins with the team's needs no profile. The app needs the same right
  # (below): macOS looks the folder up when a phone is put into Finder.
  plutil -insert NSExtension.NSExtensionFileProviderDocumentGroup -string "$team.$BUNDLE_ID" "$files/Contents/Info.plist"
  plutil -insert 'com\.apple\.security\.application-groups' -json "[\"$team.$BUNDLE_ID\"]" "$fent"
  if [ -f "$FILES_PROFILE" ]; then
    cp -X "$FILES_PROFILE" "$files/Contents/embedded.provisionprofile"
    plutil -insert 'com\.apple\.application-identifier' -string "$team.$FILES_ID" "$fent"
    plutil -insert 'com\.apple\.developer\.team-identifier' -string "$team" "$fent"
  fi
  codesign --force --options runtime --timestamp --entitlements "$fent" --sign "$cert" "$files"
  codesign --force --options runtime --timestamp --entitlements "$TAURI/Entitlements.helper.plist" --sign "$cert" \
    --identifier "$BUNDLE_ID.phones" "$APP/Contents/MacOS/oadx-phones"
  codesign --force --options runtime --timestamp --entitlements "$TAURI/Entitlements.helper.plist" --sign "$cert" \
    "$APP/Contents/Helpers/OpenAndroidDeXBar.app" "$APP/Contents/Helpers/Open Android DeX.app"

  # The two keys that tie the app to the profile come from the profile.
  cp "$TAURI/Entitlements.appstore.plist" "$ent"
  plutil -insert 'com\.apple\.application-identifier' -string "$team.$BUNDLE_ID" "$ent"
  plutil -insert 'com\.apple\.developer\.team-identifier' -string "$team" "$ent"
  plutil -insert 'com\.apple\.security\.application-groups' -json "[\"$team.$BUNDLE_ID\"]" "$ent"
  codesign --force --timestamp --sign "$cert" "$bin/libadbunwind.dylib"
  for h in adb scrcpy; do
    codesign --force --options runtime --timestamp --entitlements "$TAURI/Entitlements.helper.plist" --sign "$cert" "$bin/$h"
  done
  codesign --force --options runtime --timestamp --entitlements "$ent" --sign "$cert" "$APP"
  codesign --verify --deep --strict --verbose=2 "$APP"
  # A program the app starts takes the app's sandbox over with these two keys. With one more of them macOS ends it as it starts.
  local two="$WORK/entitlements.two.plist"
  plutil -convert xml1 -o "$two" "$TAURI/Entitlements.helper.plist"
  for h in "$bin/adb" "$bin/scrcpy" "$APP/Contents/MacOS/oadx-phones" "$APP/Contents/Helpers/"*.app; do
    codesign -d --entitlements - --xml "$h" 2>/dev/null | plutil -convert xml1 -o - - | cmp -s - "$two" ||
      die "$(basename "$h") does not have the app's sandbox, or more than that."
  done
  productbuild --sign "$inst" --component "$APP" /Applications "$PKG"
  pkgutil --check-signature "$PKG"
  if pkgutil --payload-files "$PKG" | grep '/\._'; then die "the package holds ._ files, the ones above."; fi
  trap - EXIT
  echo OK > "$WORK/sign.status"
}

# The app out of the package, with the permissions it has there, so what is tried
# here is what upload sends. Only its signature is another, for this Mac: as
# signed for the store, it runs nowhere until the store has installed it.
try_here() {
  packaged
  # In a folder named after the package: a test build's app never replaces this one.
  local from="${PKG##*/}"
  local dir="$WORK/test/${from%.pkg}"
  local t="$dir/$NAME.app" ent="$dir/entitlements.plist" fent="$dir/entitlements.files.plist"
  local bin="$t/Contents/Resources/resources/bin" files="$dir/$NAME.app/Contents/PlugIns/OpenAndroidDeXFiles.appex"
  rm -rf "$dir"
  mkdir -p "$dir"
  pkgutil --expand-full "$PKG" "$dir/package"
  mv "$dir/package/"*.pkg"/Payload/$NAME.app" "$t"
  rm -rf "$dir/package"
  # The two keys that tie the app to the store's profile can't be signed here. The folder shared with Finder's side goes
  # with them: this signature doesn't show whose app it is, and macOS would ask the person about that folder.
  codesign -d --entitlements - --xml "$t" > "$ent"
  plutil -remove 'com\.apple\.application-identifier' "$ent"
  plutil -remove 'com\.apple\.developer\.team-identifier' "$ent"
  plutil -remove 'com\.apple\.security\.application-groups' "$ent"
  codesign -d --entitlements - --xml "$files" > "$fent"
  plutil -remove 'com\.apple\.security\.application-groups' "$fent"
  plutil -remove NSExtension.NSExtensionFileProviderDocumentGroup "$files/Contents/Info.plist"
  # Finder's side has them only if it has a profile of its own.
  plutil -remove 'com\.apple\.application-identifier' "$fent" &>/dev/null || true
  plutil -remove 'com\.apple\.developer\.team-identifier' "$fent" &>/dev/null || true
  codesign --force --sign - "$bin/libadbunwind.dylib"
  codesign --force --sign - --preserve-metadata=entitlements "$bin/adb" "$bin/scrcpy"
  codesign --force --sign - --preserve-metadata=entitlements,identifier "$t/Contents/MacOS/oadx-phones" \
    "$t/Contents/Helpers/OpenAndroidDeXBar.app" "$t/Contents/Helpers/Open Android DeX.app"
  codesign --force --sign - --entitlements "$fent" "$files"
  codesign --force --sign - --entitlements "$ent" "$t"
  codesign --verify --deep --strict "$t"
  echo "This is the app in $from, made $(made)."
  echo "Quit $NAME if it is running, then: open \"$t\""
}

# The App Store Connect API key of this Mac (README.md, Once per Mac), or WHY there is none.
connect() {
  WHY=""
  local keys=("$HOME"/.appstoreconnect/private_keys/AuthKey_*.p8) env="$HOME/.appstoreconnect/open-android-dex.env"
  # shellcheck disable=SC1090
  if [ -f "$env" ]; then . "$env"; fi
  if [ -z "${ASC_KEY_ID:-}" ] && [ ${#keys[@]} = 1 ] && [ -f "${keys[0]}" ]; then
    ASC_KEY_ID="${keys[0]##*/AuthKey_}"
    ASC_KEY_ID="${ASC_KEY_ID%.p8}"
  fi
  [ -n "${ASC_KEY_ID:-}" ] || WHY="No App Store Connect API key was found, or more than one. "
  [ -n "${ASC_ISSUER_ID:-}" ] || WHY+="There is no ASC_ISSUER_ID in $env."
  [ -z "$WHY" ]
}

asc() {
  xcrun altool "$@" --api-key "$ASC_KEY_ID" --api-issuer "$ASC_ISSUER_ID" \
    --p8-file-path "$HOME/.appstoreconnect/private_keys/AuthKey_$ASC_KEY_ID.p8" 2>&1 | sed '/[Ii]ssuer/d'
}

# test and upload start from a package that build has made.
packaged() {
  [ -f "$PKG" ] && return
  local anyway="${OADX_ANYWAY:+OADX_ANYWAY=1 }" hint=""
  [ -n "$anyway" ] || [ ! -f "${PKG%.pkg}_test.pkg" ] || hint="
There is a test build. To try that one: OADX_ANYWAY=1 ./appstore.sh test"
  die "there is no ${anyway:+test }package for $VERSION build $BUILD yet. Run $anyway./appstore.sh build first.$hint"
}

made() { date -r "$PKG" '+%-d %b %Y at %H:%M'; }

# Only a package that passed the release check and Apple's, and is still the same.
may_upload() {
  [ -z "${OADX_ANYWAY:-}" ] || die "a test build is never uploaded. Unset OADX_ANYWAY, then run ./appstore.sh build."
  packaged
  [ "$(cat "$PASSED" 2>/dev/null)" = "$(checksum)" ] ||
    die "this package did not pass Apple's check, or changed after it. Run ./appstore.sh build again."
}

upload() {
  may_upload
  connect || die "$WHY (README.md, Once per Mac)"
  say "uploading $NAME $VERSION, build $BUILD, made $(made)"
  asc --upload-package "$PKG" -t macos --apple-id "$APPLE_ID" --bundle-id "$BUNDLE_ID" \
    --bundle-version "$BUILD" --bundle-short-version-string "$VERSION" --wait
  echo "Uploaded. What is left is on App Store Connect (README.md, Each new version)."
}

case "${1:-}" in
  build) build ;;
  test) try_here ;;
  upload) upload ;;
  _sign) sign ;;
  *) sed -n '2,13s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac
