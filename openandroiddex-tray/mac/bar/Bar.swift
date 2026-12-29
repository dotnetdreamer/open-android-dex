// The icon, its menu, and what happens when a phone comes or goes.

import AppKit

final class Bar: NSObject, NSApplicationDelegate, NSMenuDelegate {
  private var icon: NSStatusItem!
  private let menu = NSMenu()
  private var phones: Phones!
  private let folders = Folders()
  private var screens: Screens!
  private let settings = Settings()
  /// How the phones stood when they were last looked at: who came and who went follows from it.
  private var now = Phones.Now(search: "looking", why: "", phones: [])
  /// Quit was chosen, and it goes when everything is where it belongs. This ends the waiting.
  private var stopWaiting: (() -> Void)?
  private var leaving: Bool { stopWaiting != nil }
  private var pace = Pace()
  /// What is wanted of a phone as soon as it is there: the app was closed or the phone plugged in this very moment.
  private var wanted: (id: String, act: (Phones.Known) -> Void)?
  /// Counts what was wanted, so that the end of one waiting is not taken for the end of a later one.
  private var turn = 0
  private let hint = Hint()
  private var parts: [NSMenuItem: () -> Void] = [:]

  func applicationDidFinishLaunching(_: Notification) {
    let first = CommandLine.arguments.dropFirst().joined(separator: "\t")
    if first.contains("--hush") || first.contains("--unhush") { exit(0) }  // for the window of one that runs, and none does
    if ["--quit", "--end", "--close"].contains(where: first.contains) {
      // Nothing of this runs: only what an earlier run left in Finder is taken out.
      return folders.hide("all") { [self] kept in told(kept) { exit(0) } }
    }
    icon = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
    icon.button?.image = Drawing.mark()
    icon.button?.setAccessibilityLabel("Open Android DeX")
    icon.button?.toolTip = "Open Android DeX"
    icon.behavior = .terminationOnRemoval
    menu.delegate = self
    menu.autoenablesItems = false
    icon.menu = menu

    folders.changed = { [weak self] in self?.redraw() }
    phones = Phones(adb: Paths.adb, remembered: Paths.remembered) { [weak self] in DispatchQueue.main.async { self?.phonesChanged() } }
    screens = Screens(phones)
    screens.news = { [weak self] id, problem in
      guard let self, let problem else { return }
      let name = now.phones.first { $0.id == id }?.name
      hint.show(on: icon, name.map { "The screen of \($0)" } ?? "The phone’s screen", problem)
    }
    folders.look { [weak self] in self?.phonesChanged() }

    NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main) { [weak self] n in
      guard (n.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication)?.bundleIdentifier == "com.apple.finder" else { return }
      self?.folders.news()
    }

    // Finder's side may still run from before an update. It makes room then (files/Kept.swift).
    notify_post(filesId + ".look")

    // Finder's side says that something is on its way to a phone or from it.
    var token: Int32 = 0
    notify_register_dispatch(filesId + ".busy", &token, DispatchQueue.main) { [weak self] _ in self?.folders.follow() }
    told(first)
  }

  // ── what it is told ───────────────────────────────────────────────────────

  /// By the app, or by a second start: the same words either way.
  func told(_ words: String) {
    var w = words.split(separator: "\t").map(String.init)[...]
    while let verb = w.popFirst() {
      // What follows it, when that is no verb of its own.
      func more() -> String { w.first.map { !$0.hasPrefix("--") } ?? false ? w.removeFirst() : "" }
      switch verb {
      case "--stay": stayed()
      case "--files": files(more(), open: true)
      case "--folder": files(more(), open: false)
      case "--screen": screen(more())
      case "--hush": screens.hush(more())
      case "--unhush": screens.unhush(more())
      case "--close": folders.hide(more())
      case "--quit": quit(asked: true)
      case "--end": end()
      case "--app": _ = more()
      default: break
      }
    }
  }

  /// The app's window has just been closed, and this icon is what is left of it: without a word the app would seem to have
  /// gone, and to have been ended. In a moment, as a new icon is not in its place yet, and the card comes under it.
  private func stayed() {
    if leaving { dontQuit() }
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { [self] in
      hint.show(on: icon, "Open Android DeX is still running", "Click its icon in the menu bar for your phone’s files and screen, to open the app, or to quit.")
    }
  }

  /// Whether a phone goes by this name: its own number, or any of adb's for it.
  private func isCalled(_ p: Phones.Known, _ name: String) -> Bool {
    !name.isEmpty && (p.id == name || p.serial == name || p.id == phones.id(of: name))
  }

  /// Does something with a phone, by its own number or by adb's. With none given: the only phone there is, or the menu to
  /// choose one.
  private func with(_ id: String, _ act: @escaping (Phones.Known) -> Void) {
    let ready = now.phones.filter(\.ready)
    turn += 1
    wanted = nil
    if let p = ready.first(where: { isCalled($0, id) }) ?? (id.isEmpty && ready.count == 1 ? ready[0] : nil) { return act(p) }
    if id.isEmpty, ready.count > 1 { return icon.button?.performClick(nil) ?? () }
    // Not there yet: this program may only just have started. After a while that has to be said.
    wanted = (id, act)
    let mine = turn
    DispatchQueue.main.asyncAfter(deadline: .now() + 20) { [self] in
      guard turn == mine, wanted != nil else { return }
      wanted = nil
      let p = now.phones.first { isCalled($0, id) }
      if p?.state == "unauthorized" { return hint.show(on: icon, "\(p!.name) is not ready", "Tap Allow on its screen, and try again.") }
      let name = p?.name ?? folders.all[id]?.name
      hint.show(on: icon, name.map { "\($0) is not connected" } ?? "No phone is connected", "Plug it in, or connect it over Wi-Fi in the app.")
    }
  }

  /// A phone's files in Finder.
  private func files(_ id: String, open: Bool) {
    with(id) { [self] p in
      folders.show(p.id, p.name, open: open) { [self] r in
        switch r {
        case .success(let f) where !f.enabled:
          hint.show(on: icon, "Click Enable in the Finder window", "macOS asks once whether Open Android DeX may show a phone's files.", holds: true)
          waitForEnable(p.id, 150)
        case .success: hint.close()
        case .failure(let e): hint.show(on: icon, "\(p.name) could not be opened in Finder", "\(e)")
        }
      }
    }
  }

  /// A phone's own screen, in a window here.
  private func screen(_ id: String) {
    with(id) { [self] p in
      hint.close()
      screens.show(p.id, p.name)
    }
  }

  /// The hint goes when the click has come.
  private func waitForEnable(_ id: String, _ times: Int) {
    if times == 0 { return }
    DispatchQueue.main.asyncAfter(deadline: .now() + 2) { [self] in
      folders.look { [self] in
        if folders.all[id]?.enabled ?? true { hint.close() } else { waitForEnable(id, times - 1) }
      }
    }
  }

  // ── phones that come and go ───────────────────────────────────────────────

  /// Since when a phone whose folder is in Finder has not been there.
  private var missing: [String: Date] = [:]

  private func phonesChanged() {
    let new = phones.now
    let was = Set(now.phones.filter(\.ready).map(\.id)), `is` = Set(new.phones.filter(\.ready).map(\.id))
    now = new
    for id in `is`.subtracting(was) where folders.all[id] != nil { folders.back(id) }
    for (id, f) in folders.all {
      if `is`.contains(id) {
        missing[id] = nil
        continue
      }
      if missing[id] != nil { continue }
      let since = Date()
      missing[id] = since
      callBack(id, since)
      if f.away { continue }
      // A cable that is moved, or a phone that changes to Wi-Fi, is back in a moment. From this word on macOS waits for
      // nothing from the phone, and a copy that is running ends with an error, so it comes when nobody waits any more
      // (`patience`, files/Files.swift).
      DispatchQueue.main.asyncAfter(deadline: .now() + 22) { [self] in
        if missing[id] == since { folders.away(id, "\(f.name) is not connected.") }
      }
    }
    if let w = wanted, new.phones.contains(where: { $0.ready && (w.id.isEmpty || isCalled($0, w.id)) }) { with(w.id, w.act) }
    redraw()
  }

  /// A phone that was only on the Wi-Fi does not come back by itself on every network, and adb gives up after a minute and a
  /// half. So it is reached for while its folder is in Finder: often at first, and then once a minute.
  private func callBack(_ id: String, _ since: Date) {
    guard missing[id] == since else { return }
    if folders.all[id] == nil { return missing[id] = nil }
    phones.callBack(id)
    // While adb is only just starting there is nothing yet to reach it with.
    let wait: Double = now.search == "looking" ? 1.5 : since.timeIntervalSinceNow > -300 ? 12 : 60
    DispatchQueue.main.asyncAfter(deadline: .now() + wait) { [self] in callBack(id, since) }
  }

  private func redraw() {
    guard icon != nil else { return }
    let all = folders.moving.values.filter { leaving || $0.way == "up" }
    let bytes = all.reduce(0) { $0 + $1.bytes }, done = all.reduce(0) { $0 + $1.bytesDone }
    icon.button?.image = Drawing.mark(part: all.isEmpty ? nil : Double(done) / Double(max(bytes, 1)))
    if leaving { hint.set(copying()) }
    // An open menu goes with what happens; the thing under the pointer stays where it is.
    if menu.highlightedItem == nil, !menu.items.isEmpty, open { menuNeedsUpdate(menu) }
  }

  // ── the menu ──────────────────────────────────────────────────────────────

  private var open = false
  func menuWillOpen(_: NSMenu) {
    open = true
    hint.close()
    phones.look()
    screens.lookedAt()
  }
  func menuDidClose(_: NSMenu) { open = false }

  func menuNeedsUpdate(_ menu: NSMenu) {
    menu.removeAllItems()
    parts = [:]
    for p in now.phones where p.state != "away" { add(p) }
    if menu.items.isEmpty {
      switch now.search {
      case "on": note("No phone is connected", "Plug one in, or connect it over Wi-Fi in the app.")
      case "failed": note("Can't look for phones", now.why)
      default: note("Looking for phones…", nil)
      }
    }
    for f in folders.all.values where !now.phones.contains(where: { $0.id == f.id }) {
      note(f.name, "Not connected. What was put into its folder is copied when it is back.", image: Drawing.phone(battery: nil, there: false))
    }
    menu.addItem(.separator())
    item("Open the App") { [self] in openApp() }
    let stay = item("Stay Here When the App Is Closed") { [self] in settings.stays.toggle() }
    stay.state = settings.stays ? .on : .off
    menu.addItem(.separator())
    if leaving {
      note("Quits when everything is copied", nil)
      item("Quit Now") { [self] in end() }
      item("Don’t Quit") { [self] in dontQuit() }
    } else {
      item("Quit Open Android DeX", key: "q") { [self] in quit(asked: false) }
    }
  }

  private func add(_ p: Phones.Known) {
    guard p.ready else {
      note(p.name, "Waiting for “Allow USB debugging” on its screen.", image: Drawing.phone(battery: nil, there: false))
      return
    }
    // What can be done with it is in a menu of its own, so its name stands here once and not in every line.
    let i = item(p.name) {}
    i.image = Drawing.phone(battery: p.battery, there: true)
    sub(i, folders.moving["up \(p.id)"].map(Self.words) ?? Self.words(p))
    let own = NSMenu()
    own.autoenablesItems = false
    item("Open Files in Finder", in: own) { [self] in files(p.id, open: true) }.image = Self.sign("folder")
    item("Open Phone Screen", in: own) { [self] in screen(p.id) }.image = Self.sign("iphone")
    if folders.all[p.id] != nil {
      own.addItem(.separator())
      item("Take Out of Finder", in: own) { [self] in folders.hide(p.id) { [self] in told($0) } }.image = Self.sign("eject")
    }
    i.submenu = own
  }

  private static func sign(_ name: String) -> NSImage? { NSImage(systemSymbolName: name, accessibilityDescription: nil) }

  static func words(_ p: Phones.Known) -> String {
    [
      p.battery.map { "\($0)%\(p.charging ? ", charging" : "")" },
      p.total > 0 ? "\(size(p.free)) free" : nil,
      p.wifi ? "Wi-Fi" : "Cable",
    ].compactMap { $0 }.joined(separator: " · ")
  }

  static func words(_ m: Folders.Moving) -> String {
    let left = max(m.files - m.filesDone, 1)
    return "Copying \(left == 1 ? "1 file" : "\(left) files") · \(size(m.bytesDone)) of \(size(m.bytes))"
  }

  static func size(_ n: Int64) -> String { ByteCountFormatter.string(fromByteCount: n, countStyle: .file) }

  @discardableResult
  private func item(_ title: String, key: String = "", in own: NSMenu? = nil, _ act: @escaping () -> Void) -> NSMenuItem {
    let i = NSMenuItem(title: title, action: #selector(chosen(_:)), keyEquivalent: key)
    i.target = self
    parts[i] = act
    (own ?? menu).addItem(i)
    return i
  }

  private func note(_ title: String, _ more: String?, image: NSImage? = nil) {
    let i = NSMenuItem(title: title, action: nil, keyEquivalent: "")
    i.isEnabled = false
    i.image = image
    if let more { sub(i, more) }
    menu.addItem(i)
  }

  /// The second, smaller line. Before macOS 14.4 a menu has none, and it goes behind the name.
  private func sub(_ i: NSMenuItem, _ text: String) {
    if #available(macOS 14.4, *) { i.subtitle = text } else { i.title += "  (\(text))" }
  }

  @objc private func chosen(_ i: NSMenuItem) { parts[i]?() }

  private func openApp() {
    let c = NSWorkspace.OpenConfiguration()
    NSWorkspace.shared.openApplication(at: app, configuration: c) { _, e in
      if let e { log("tray: the app did not open: \(e.localizedDescription)") }
    }
  }

  // ── going ─────────────────────────────────────────────────────────────────

  /// `asked`: by the app, which has gone or is going. From the menu here, the app is told, and asks about what is open;
  /// it then tells this program to go, so "Cancel" there leaves everything as it is.
  private func quit(asked: Bool) {
    if !asked, let a = NSRunningApplication.runningApplications(withBundleIdentifier: appId).first, !a.isTerminated {
      a.activate(options: [])
      notify_post(appId + ".quit")
      return
    }
    if leaving { return }
    // macOS can take seconds to answer what is asked below, also when nothing is on its way. A phone's window does not
    // stand there for that long after Quit; while files are copied it stays for as long as this program does.
    if folders.moving.isEmpty { screens.close() }
    pace = Pace()
    stopWaiting = folders.settle { [self] all in
      stopWaiting = nil
      if all { copied() } else { end() }
    }
    // Mostly there is nothing on its way, or only the last moment of it, and then there is nothing to say.
    DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { [self] in
      guard leaving else { return }
      hint.show(on: icon, copying(), note: "Open Android DeX quits by itself after that.", buttons: [
        ("Quit Now", { [self] in end() }),
        ("Don’t Quit", { [self] in dontQuit() }),
      ])
    }
    redraw()
  }

  private func dontQuit() {
    stopWaiting?()
    stopWaiting = nil
    redraw()
  }

  /// The copy that Quit waits for, in the words of the card under the icon.
  private func copying() -> Hint.Copying {
    let all = Array(folders.moving.values)
    let files = all.reduce(0) { $0 + max($1.files - $1.filesDone, 0) }
    let bytes = all.reduce(0) { $0 + $1.bytes }, done = all.reduce(0) { $0 + $1.bytesDone }
    var title = files == 0 ? "Files are still being copied" : files == 1 ? "Still copying 1 file" : "Still copying \(files) files"
    // With several phones, or both ways at once, there is no one place to name.
    if files > 0, all.filter({ $0.files > $0.filesDone }).count == 1, let m = all.first(where: { $0.files > $0.filesDone }), let f = folders.all[m.id] {
      title += (m.way == "up" ? " to " : " from ") + f.name
    }
    if bytes == 0 { return .init(title: title, part: nil, detail: "") }
    let left = pace.left(done, bytes)
    return .init(title: title, part: Double(done) / Double(bytes), detail: "\(Self.size(done)) of \(Self.size(bytes))" + (left.map { ", \($0)" } ?? ""))
  }

  /// Everything is there. The card, when it is still up, says so for a moment.
  private func copied() {
    let seen = hint.done("Everything is copied", "Open Android DeX quits now.")
    DispatchQueue.main.asyncAfter(deadline: .now() + (seen ? 1.2 : 0)) { [self] in end() }
  }

  private func end() {
    stopWaiting?()
    stopWaiting = nil
    screens.close()
    folders.hide("all") { [self] kept in
      hint.close()
      told(kept) {
        log("tray: ended")
        NSApp.terminate(nil)
      }
    }
  }

  /// Files that had not reached a phone are the person's: where they are now.
  private func told(_ kept: [String], _ then: @escaping () -> Void = {}) {
    if kept.isEmpty { return then() }
    // Not from the main queue, which would stand still until there is an answer.
    RunLoop.main.perform {
      let a = NSAlert()
      // This program has no picture of its own.
      a.icon = NSWorkspace.shared.icon(forFile: app.path)
      a.messageText = "Some files had not reached the phone yet"
      a.informativeText = "They are still on this Mac, in a folder of their own."
      a.addButton(withTitle: "Show in Finder")
      a.addButton(withTitle: "OK")
      NSApp.activate(ignoringOtherApps: true)
      if a.runModal() == .alertFirstButtonReturn { NSWorkspace.shared.activateFileViewerSelecting(kept.map { URL(fileURLWithPath: $0) }) }
      then()
    }
  }
}

/// Where the app keeps what this needs.
enum Paths {
  /// What the app brings along: adb, and scrcpy for a phone's own screen.
  static let bin = app.appendingPathComponent("Contents/Resources/resources/bin").path
  static let adb = bin + "/adb"
  /// In the App Store edition this is inside the app's container, as this program is.
  static let home = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent(appId)
  static let remembered = home.appendingPathComponent("wireless-devices.json").path
}

/// Whether this icon is here when the app's window is closed: it is until the person says otherwise, and in the App Store
/// edition once they have said so. The app keeps the answer in this file too (its tray.rs).
final class Settings {
  private let file = Paths.home.appendingPathComponent("tray.json")
  var stays: Bool {
    get {
      let all = (try? Data(contentsOf: file)).flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
      return (all?["onClose"] as? String).map { $0 == "tray" } ?? !sandboxed
    }
    set {
      try? FileManager.default.createDirectory(at: Paths.home, withIntermediateDirectories: true)
      try? JSONSerialization.data(withJSONObject: ["onClose": newValue ? "tray" : "quit"], options: .prettyPrinted).write(to: file, options: .atomic)
    }
  }
}
