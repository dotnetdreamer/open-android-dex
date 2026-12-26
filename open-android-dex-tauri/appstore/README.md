# Mac App Store edition

The same app, built from the same source, in Apple's sandbox.
`src-tauri/src/store.rs` lists what it does differently. Everything below needs a
Mac: Apple's tools run nowhere else.

## Once per Mac

1. Install Xcode, Node 20 or newer, and Rust.
2. **Certificates.** On a Mac that has them, open Keychain Access → My
   Certificates, select "Apple Distribution" and "3rd Party Mac Developer
   Installer", and choose File → Export Items. Open the `.p12` file on the new
   Mac.
3. **Provisioning profile.** Download the app's Mac App Store profile from
   developer.apple.com and save it as `src-tauri/embedded.provisionprofile`. Git
   ignores it. The part of the app that shows a phone in Finder has an identifier
   of its own, `com.ccrstech.openandroiddex.finder` (`.files` in the edition from
   GitHub, see FILES_ID in `appstore.sh`). A profile for that one may go to
   `src-tauri/embedded.files.provisionprofile`. Without it that part is signed
   with no identifier, and Apple's check takes it like that.
4. **API key**, from App Store Connect → Users and Access → Integrations. Put
   `AuthKey_….p8` in `~/.appstoreconnect/private_keys/`, and the issuer ID in
   `~/.appstoreconnect/open-android-dex.env`:

   ```
   ASC_ISSUER_ID=…
   ```

   With more than one key in that folder, add a line `ASC_KEY_ID=…`.

Keep all of these out of this repo: it is public.

## Each new version

1. Publish the version on GitHub as usual. The store build takes adb, scrcpy and
   the phone's launcher from that release, and stops if the source for the
   phone's side has changed since.
2. Raise `bundleVersion` in `src-tauri/tauri.appstore.conf.json` by one. Apple
   takes each number only once. Commit it.
3. Run these from this folder:

   ```
   ./appstore.sh build
   ./appstore.sh test
   ./appstore.sh upload
   ```

   `build` ends with Apple's own check of the package. `test` takes the app out of
   that package and signs it to run on this Mac, to try with a phone before
   uploading. `upload` sends the same package, and only if it passed the check and
   hasn't changed since.
   macOS keeps the folders of a sandboxed program for its signature. So on a Mac
   where the copy from `test` has run, it may ask once whether the app from the
   store may access data from other apps. Choose Allow. Nobody else is asked.
4. On App Store Connect, choose the new build for the version, paste
   `review-notes.txt` into the App Review notes, and submit.

Between releases, `OADX_ANYWAY=1 ./appstore.sh build` makes a test build, to try
with `OADX_ANYWAY=1 ./appstore.sh test`. It skips the release check, and Apple's if
this Mac has no API key. `upload` never sends it.

## Why adb is changed

App Review rejects any program that names the private macOS function
`_dyld_find_unwind_sections` (build 1 of 0.3.37, December 2026). Every adb since
platform-tools 35.0.2 does, because Google links LLVM's unwinder into it.
`adb-unwind/` points adb's one call at a small library of ours that gives the same
answer with public functions. `patch-adb.py` stops if a newer adb is laid out
differently, and `appstore.sh` stops if any file in the app still has the name.

That library also sets `RUST_LIB_BACKTRACE=0`. adb 37.0.1 records a backtrace for
every Bonjour record that isn't a phone's, and Google's release notes say this
crashes adb's server on M6 Macs with macOS 27. 37.0.3 fixes it.

And it makes every adb end when the app does. App Review lets nothing keep running
after the app has quit (guideline 2.4.5), and adb's server would. Other apps on the
Mac, such as Android Studio, use the same server. If this app started it, an adb
command they are running stops when this app quits, and their next one starts a
server of their own.
