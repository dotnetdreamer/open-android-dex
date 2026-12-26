// A phone's own screen in a window, to look at and to use with mouse and keyboard (doc/phone-screen.md). The window is
// another program's: our own, or scrcpy's. The same code as in Windows starts it, follows it and ends it
// (../../src/screen.rs); here is what only the Mac knows: where there is room for it, where it is now, and how it comes to
// the front.

import AppKit

final class Screens {
  enum Standing: Int32 { case closed, opening, open }

  /// The window of a phone stands in another way than before, or, with a text, there is something a person has to know of it.
  var news: (_ id: String, _ problem: String?) -> Void = { _, _ in }
  private var p: OpaquePointer!
  /// Asked for by the person just now: these come to the front once they are there. One that comes back by itself, because
  /// its phone does, stays where it is: somebody may be typing elsewhere.
  private var asked: Set<String> = []

  init(_ phones: Phones) {
    _ = titleBar
    // Never given back: there is one for as long as this program runs.
    let me = Unmanaged.passRetained(self).toOpaque()
    p = oadx_screens(phones.p, Paths.bin, Paths.home.path, whereIs, { of, id, problem in
      let me = Unmanaged<Screens>.fromOpaque(of!).takeUnretainedValue()
      let id = String(cString: id!), problem = problem.map { String(cString: $0) }
      DispatchQueue.main.async { me.heard(id, problem) }
    }, me)
  }

  /// Opens it, or brings it to the front when it is open: there is never a second one.
  func show(_ id: String, _ name: String) {
    asked.insert(id)
    oadx_screen_show(p, id, name, Self.room)
    front(id)
  }

  /// The desktop of this phone is about to send the sound: the window does without from now on.
  func hush(_ phone: String) { oadx_screen_hush(p, phone) }

  /// That desktop has ended: the window has the sound again.
  func unhush(_ phone: String) { oadx_screen_unhush(p, phone) }

  /// The menu with the phones opens: the window of one may be asked for in a moment.
  func lookedAt() { oadx_screens_looked_at(p) }

  func standing(_ id: String) -> Standing { Standing(rawValue: oadx_screen_is(p, id, nil)) ?? .closed }

  /// All of them, before this program goes: nothing of it runs on without it.
  func close() { oadx_screens_close(p) }

  private func heard(_ id: String, _ problem: String?) {
    front(id)
    if standing(id) == .closed { asked.remove(id) }
    news(id, problem)
  }

  private func front(_ id: String) {
    var pid: UInt32 = 0
    guard asked.contains(id), oadx_screen_is(p, id, &pid) == Standing.open.rawValue else { return }
    asked.remove(id)
    let done = NSRunningApplication(processIdentifier: pid_t(pid))?.activate(options: .activateAllWindows) ?? false
    if !done { log("screen: its window could not be brought to the front") }
  }

  /// What there is for windows on the screen the person is at: all but the menu bar and the Dock.
  private static var room: OadxPlace {
    let all = NSScreen.screens
    guard let main = all.first else { return OadxPlace(x: 0, y: 0, w: 1280, h: 720) }
    let v = (all.first { NSMouseInRect(NSEvent.mouseLocation, $0.frame, false) } ?? main).visibleFrame
    // AppKit counts upwards from the bottom of the main screen, and windows of other programs are placed from its top.
    return OadxPlace(x: Int32(v.minX), y: Int32(main.frame.maxY - v.maxY), w: Int32(v.width), h: Int32(v.height))
  }
}

/// Where the picture in a program's window is. A window that fills a screen has no place to come back to.
private func whereIs(_ pid: UInt32, _ out: UnsafeMutablePointer<OadxPlace>?) -> Bool {
  let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
  guard let w = all.first(where: { $0[kCGWindowOwnerPID as String] as? UInt32 == pid && $0[kCGWindowLayer as String] as? Int == 0 }),
    let b = w[kCGWindowBounds as String], let r = CGRect(dictionaryRepresentation: b as! CFDictionary),
    !fillsAScreen(r.size)
  else { return false }
  out?.pointee = OadxPlace(x: Int32(r.minX), y: Int32(r.minY + titleBar), w: Int32(r.width), h: Int32(r.height - titleBar))
  return true
}

/// How high the bar with a window's name is. AppKit is asked for it once, on the main thread (`Screens.init`).
private let titleBar = NSWindow.frameRect(forContentRect: .zero, styleMask: [.titled, .closable, .miniaturizable, .resizable]).height

private func fillsAScreen(_ size: CGSize) -> Bool {
  var all = [CGDirectDisplayID](repeating: 0, count: 16), n: UInt32 = 0
  CGGetActiveDisplayList(16, &all, &n)
  return all.prefix(Int(n)).contains { CGDisplayBounds($0).size == size }
}
