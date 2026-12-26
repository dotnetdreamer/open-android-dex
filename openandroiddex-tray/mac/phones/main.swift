// Puts a phone's folder into Finder and takes it out again, for the icon in the
// menu bar (bar/). One short run for each: macOS lets only the app itself do
// this, which a program is when it lies in the app's Contents/MacOS, and the
// icon is an app of its own.
//
//   oadx-phones show <id> <name>   the folder is there, and open in Finder
//   oadx-phones add <id> <name>    the same without opening it
//   oadx-phones away <id> <why>    the phone is not there now; Finder says why
//   oadx-phones back <id>          it is again
//   oadx-phones hide <id>|all      no folder any more. What has not reached the phone yet stays on this Mac, in the
//                                  person's own CloudStorage folder, and its path is answered as "kept"
//   oadx-phones news               macOS asks every phone that is there what is new on it
//   oadx-phones list               all there are
//   oadx-phones busy               lines each half second while files are on their way to a phone or from it
//   oadx-phones settle             the same until the phones have everything that is in their folders now, for Quit. Ends
//                                  with 1 when not all of it got there
//   oadx-phones until <icon> <window>   sleeps until one of these two programs, named by their numbers, has ended, and
//                                  ends the window's when it was the icon
//
// Each answers with lines of JSON. Ends with 0 when it went well.

import AppKit
import FileProvider

setvbuf(stdout, nil, _IOLBF, 0)

func answer(_ what: [String: Any]) {
  print(String(decoding: try! JSONSerialization.data(withJSONObject: what, options: [.sortedKeys]), as: UTF8.self))
}

func fail(_ why: String) -> Never {
  answer(["error": why])
  exit(1)
}

/// One of the system's calls, waited for. Its answers come on another thread, so this one may sleep.
func waited<T>(_ what: String, _ seconds: Double = 30, _ call: (@escaping (T) -> Void) -> Void) -> T {
  let done = DispatchSemaphore(value: 0), box = Box<T>()
  call {
    box.it = $0
    done.signal()
  }
  guard done.wait(timeout: .now() + seconds) == .success, let it = box.it else { fail("\(what): macOS did not answer") }
  return it
}
final class Box<T> { var it: T? }

func domains() -> [NSFileProviderDomain] {
  for tries in 1... {
    let (all, e): ([NSFileProviderDomain], Error?) = waited("the list of folders") { done in NSFileProviderManager.getDomainsWithCompletionHandler { done(($0, $1)) } }
    guard let e else { return all }
    guard refused(e, .providerNotFound), tries < 6 else { fail(words(e)) }
    // Just put in the place of another version, the app may not be known to macOS yet. Told once more, it is within seconds.
    if tries == 1 { LSRegisterURL(Bundle.main.bundleURL as CFURL, true) }
    Thread.sleep(forTimeInterval: 1)
  }
  fatalError("a loop without an end")
}

func refused(_ e: Error, _ why: NSFileProviderError.Code) -> Bool { (e as NSError).domain == NSFileProviderErrorDomain && (e as NSError).code == why.rawValue }

/// Why macOS would not, and what helps, where the person can do something: these come up beside the icon.
func words(_ e: Error) -> String {
  let other = ((e as NSError).userInfo[NSFilePathErrorKey] as? String).map { ": \($0)" } ?? ""
  if refused(e, .providerNotFound) { return "macOS does not know this copy of the app. Move Open Android DeX to the Applications folder and open it there." }
  if refused(e, .providerTranslocated) { return "macOS runs this copy of the app from a place of its own. Move Open Android DeX to the Applications folder and open it there." }
  if refused(e, .olderExtensionVersionRunning) { return "macOS still uses an older copy of the app\(other). Remove that one and open this one again." }
  if refused(e, .newerExtensionVersionFound) { return "There is a newer copy of the app, and macOS uses that one\(other). Open that one instead." }
  return "\(e.localizedDescription) (\((e as NSError).domain) \((e as NSError).code))"
}

func manager(_ d: NSFileProviderDomain) -> NSFileProviderManager {
  guard let m = NSFileProviderManager(for: d) else { fail("no manager for this folder") }
  return m
}

func tell(_ d: NSFileProviderDomain, _ more: [String: Any] = [:]) {
  answer(["id": d.identifier.rawValue, "name": d.displayName, "enabled": d.userEnabled, "away": d.isDisconnected].merging(more) { $1 })
}

/// The folder for a phone, made when there is none, or when the phone goes by another name now.
func add(_ id: String, _ name: String) -> NSFileProviderDomain {
  let wanted = NSFileProviderDomain(identifier: .init(id), displayName: name)
  let old = domains().first { $0.identifier == wanted.identifier }
  if let old, old.displayName == name {
    if old.isDisconnected { back(old) }
    return old
  }
  // Added once more under another name, the same folder is renamed.
  let e: Error? = waited("a new folder") { done in NSFileProviderManager.add(wanted) { done($0) } }
  if let e { fail(words(e)) }
  return domains().first { $0.identifier == wanted.identifier } ?? wanted
}

func back(_ d: NSFileProviderDomain) {
  let m = manager(d)
  let _: Error? = waited("the phone is back") { done in m.reconnect { done($0) } }
  let _: Error? = waited("what waited for it") { done in m.signalErrorResolved(NSFileProviderError(.serverUnreachable)) { done($0) } }
  news(m)
}

func news(_ m: NSFileProviderManager) {
  let _: Error? = waited("what is new on it") { done in m.signalEnumerator(for: .workingSet) { done($0) } }
}

func place(_ d: NSFileProviderDomain) -> URL? {
  let m = manager(d)
  let (u, _): (URL?, Error?) = waited("where the folder is") { done in m.getUserVisibleURL(for: .rootContainer) { done(($0, $1)) } }
  return u
}

/// How much is on its way, a line for each phone and direction where there is something. macOS counts it, and knows of files
/// the extension was not told of yet.
func onTheWay() -> (up: Bool, down: Bool) {
  // A phone that went away is not waited for: its files go when it is back, whenever that is.
  if looked.timeIntervalSinceNow < -2 { (there, looked) = (domains().filter { !$0.isDisconnected }, Date()) }
  var some = (up: false, down: false)
  lines = []
  for d in there {
    for (way, kind) in [("up", Progress.FileOperationKind.uploading), ("down", .downloading)] {
      let key = "\(way) \(d.identifier.rawValue)", p = counts[key] ?? manager(d).globalProgress(for: kind)
      counts[key] = p
      let files = p.fileTotalCount ?? 0, done = p.fileCompletedCount ?? 0, bytes = p.totalUnitCount
      guard files > done || (bytes > 0 && !p.isFinished && p.completedUnitCount < bytes) else { continue }
      if way == "up" { some.up = true } else { some.down = true }
      // After a file's last byte, and before macOS is through with it, macOS counts from nothing again.
      let before = said[key], sent = max(p.completedUnitCount, before.map { $0.of == bytes && $0.files == done ? $0.bytes : 0 } ?? 0)
      said[key] = (done, sent, bytes)
      lines.append("\(key) \(done) \(files) \(sent) \(bytes)")
      answer(["id": d.identifier.rawValue, "way": way, "files": files, "filesDone": done, "bytes": bytes, "bytesDone": sent])
    }
  }
  return some
}
var counts: [String: Progress] = [:], there: [NSFileProviderDomain] = [], looked = Date.distantPast
var said: [String: (files: Int, bytes: Int64, of: Int64)] = [:]
/// What the last look found.
var lines: [String] = []

let args = Array(CommandLine.arguments.dropFirst())
let id = args.count > 1 ? args[1] : ""

switch args.first ?? "list" {
case "show", "add":
  guard args.count == 3, !id.isEmpty else { fail("show <id> <name>") }
  let d = add(id, args[2])
  guard let u = place(d) else { fail("macOS made no folder for this phone") }
  if args[0] == "show" {
    // A window that shows it already comes to the front; Finder opens no second one for the same folder.
    let inside = u.startAccessingSecurityScopedResource()
    let e: Error? = waited("Finder") { done in NSWorkspace.shared.open(u, configuration: .init()) { done($1) } }
    if inside { u.stopAccessingSecurityScopedResource() }
    if let e { fail("Finder did not open it: \(e.localizedDescription)") }
  }
  tell(d, ["path": u.path])

case "away":
  guard args.count == 3, let d = domains().first(where: { $0.identifier.rawValue == id }) else { exit(0) }
  let m = manager(d)
  let e: Error? = waited("the phone went") { done in m.disconnect(reason: args[2], options: .temporary) { done($0) } }
  if let e { fail(e.localizedDescription) }

case "back":
  if let d = domains().first(where: { $0.identifier.rawValue == id }) { back(d) }

case "hide":
  for d in domains() where id == "all" || d.identifier.rawValue == id {
    letGo(d)
    let (place, e): (URL?, Error?) = waited("taking the folder out", 60) { done in NSFileProviderManager.remove(d, mode: .preserveDirtyUserData) { done(($0, $1)) } }
    if let e { fail(e.localizedDescription) }
    tell(d, ["kept": place.flatMap(kept) ?? ""])
  }

case "news":
  for d in domains() where d.userEnabled && !d.isDisconnected { news(manager(d)) }

case "list":
  domains().forEach { tell($0) }

case "busy":
  // It is over after three seconds with nothing: a program that copies many files is between two of them now and then.
  var last = Date()
  while last.timeIntervalSinceNow > -3 {
    let some = onTheWay()
    if some.up || some.down { last = Date() }
    RunLoop.current.run(until: Date() + 0.5)
  }

case "settle":
  // Finder is through with a file before macOS has told the extension of it, and for that moment nothing seems to be on its
  // way. So macOS is asked to say when it has handed over all that is new in the folders now. These have not heard yet:
  var owed: Set<String> = [], refused = false, away = false
  func ask(_ d: NSFileProviderDomain, again: Int) {
    owed.insert(d.identifier.rawValue)
    manager(d).waitForChanges(below: .rootContainer) { e in
      // On the main thread, which the run loop below serves.
      DispatchQueue.main.async {
        owed.remove(d.identifier.rawValue)
        if e == nil { return }
        // It says so for a thing that never goes to a phone too, such as the .DS_Store Finder has just written; asked once
        // more, macOS passes over that one.
        if again > 0 { ask(d, again: again - 1) } else { refused = true }
      }
    }
  }
  for d in domains() where d.userEnabled { if d.isDisconnected { away = true } else { ask(d, again: 3) } }
  var came = Date.distantPast, moved = Date(), last = lines
  while true {
    let some = onTheWay()
    if some.down { came = Date() }
    if lines != last { (last, moved) = (lines, Date()) }
    // What waits for a phone that has gone goes when it is back, whenever that is.
    let gone = owed.subtracting(there.map(\.identifier.rawValue))
    if !gone.isEmpty { (owed, away) = (owed.subtracting(gone), true) }
    // What was put in after it was asked is in macOS' count. What comes from a phone a program asks for file by file, so
    // there it takes three seconds with nothing, as above.
    if owed.isEmpty, lines.isEmpty, came.timeIntervalSinceNow < -3 { exit(refused || away ? 1 : 0) }
    // On a slow Wi-Fi all of it can stand still for a while, and the person can say "Quit Now". Waiting is of no use only when
    // macOS will not hand over what is left, or says nothing at all.
    if moved.timeIntervalSinceNow < (lines.isEmpty ? -25 : refused ? -40 : -.infinity) { exit(1) }
    // Until something is heard, or half a second.
    _ = RunLoop.current.run(mode: .default, before: Date() + 0.5)
  }

case "until":
  guard args.count == 3, let icon = pid_t(id), let window = pid_t(args[2]) else { fail("until <icon> <window>") }
  let q = kqueue()
  for p in [window, icon] {
    var ask = kevent(ident: UInt(p), filter: Int16(EVFILT_PROC), flags: UInt16(EV_ADD), fflags: UInt32(NOTE_EXIT), data: 0, udata: nil)
    if kevent(q, &ask, 1, nil, 0, nil) < 0 {
      // Gone already.
      if p == icon { kill(window, SIGKILL) }
      exit(0)
    }
  }
  var first = kevent()
  while kevent(q, nil, 0, &first, 1, nil) < 1 { if errno != EINTR { exit(1) } }
  if first.ident == UInt(icon) { kill(window, SIGKILL) }

default: fail("show, add, away, back, hide, news, list, busy, settle or until")
}
