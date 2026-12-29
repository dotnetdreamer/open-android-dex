// The icon in the menu bar: what stays when the app's window is closed
// (doc/tray-and-files.md). It keeps adb running, knows which phones are there,
// and opens a phone's files in Finder. Finder's side of that is a program of
// its own (files/), which macOS runs when it is needed.
//
//   OpenAndroidDeXBar                 stay in the menu bar
//   OpenAndroidDeXBar --stay          and say so: the app's window has just been closed
//   OpenAndroidDeXBar --files [id]    and open a phone's files
//   OpenAndroidDeXBar --screen [id]   and show a phone's own screen in a window
//   OpenAndroidDeXBar --hush <id>     a window of that kind does without the sound: the phone's desktop sends it now
//   OpenAndroidDeXBar --unhush <id>   that desktop has ended, and the window has the sound again
//   OpenAndroidDeXBar --quit          go, once what is on its way to a phone is there
//   OpenAndroidDeXBar --end           go now
//
// One runs at a time: a second start hands over what it was told and ends.

import AppKit

/// The app this one lies in: Open Android DeX.app/Contents/Helpers/OpenAndroidDeXBar.app
let app = Bundle.main.bundleURL.deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
let appId = Bundle(url: app)?.bundleIdentifier ?? "com.ccrstech.openandroiddex"
/// Finder's side. In the App Store edition it has another name (appstore/appstore.sh), so its own bundle is asked.
let filesId = Bundle(url: app.appendingPathComponent("Contents/PlugIns/OpenAndroidDeXFiles.appex"))?.bundleIdentifier ?? appId + ".files"
/// The App Store edition: this program is in the app's sandbox.
let sandboxed = ProcessInfo.processInfo.environment["APP_SANDBOX_CONTAINER_ID"] != nil

oadx_log_to(FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask)[0].appendingPathComponent("Logs/\(appId)/tray.log").path)

let bar = Bar()
let words = CommandLine.arguments.dropFirst().joined(separator: "\t")
let only = oadx_only_one(
  NSTemporaryDirectory() + appId, words,
  { _, words in
    let said = String(cString: words!)
    DispatchQueue.main.async { bar.told(said) }
  }, nil)
if !only { exit(0) }
log("tray: started (\(Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") ?? "?"), \(ProcessInfo.processInfo.operatingSystemVersionString))")

if sandboxed {
  // The App Store wants nothing left running once the person has quit: this edition's adb ends with the program named here (store.rs).
  setenv("OADX_ENDS_WITH", "\(getpid())", 1)
}

NSApplication.shared.setActivationPolicy(.accessory)
NSApplication.shared.delegate = bar
NSApplication.shared.run()
