// The way to one phone, for as long as Finder needs this program: made when
// something is first asked of the phone, made again when the phone went and
// came back, and moved to the cable when it was on Wi-Fi and gets one.
//
// It also keeps what a person has opened as the phone has it. The phone tells
// of every change in those folders; the folder is then listed once more, and
// Finder hears of what is different.

import FileProvider
import Foundation

final class Link {
  /// The phones adb has. One list for all folders this program shows; it starts
  /// no adb server (a sandbox could not), it waits for the app's or the icon's.
  private static let phones = Phones(adb: "", remembered: "") {
    links.withLock { $0.compactMap(\.it) }.forEach { $0.listChanged() }
  }
  private struct Weak { weak var it: Link? }
  private static let links = Locked<[Weak]>([])
  private static let dex = Bundle.main.path(forResource: "openandroiddex-wmd", ofType: "dex") ?? ""

  private let id: String
  private let store: Store
  private let manager: NSFileProviderManager
  private let turn = NSCondition()
  private var phone: Phone?
  private var serial = ""
  private var opening = false
  private var failed: (at: Date, why: Refused)?
  private var watch: Watch?
  /// How many folders it was told of.
  private var added = 0
  private var ended = false
  /// When it was connected.
  private var since = Date.distantPast
  /// How often that was tried in vain since, and which of the tries still to come counts: the last that was planned.
  private var vain = 0
  private var planned = 0

  /// Folders the phone said something of, until they are listed again.
  private let changed = Locked<Set<String>>([])
  private let later = DispatchQueue(label: "changes")
  /// Finder waits with something this phone could not take, though the phone itself is there: its memory card is out, or
  /// it was started and nobody has unlocked it since.
  private let waiting = Locked(false)

  init(id: String, store: Store, manager: NSFileProviderManager) {
    (self.id, self.store, self.manager) = (id, store, manager)
    Link.links.withLock { l in
      l.removeAll { $0.it == nil }
      l.append(Weak(it: self))
    }
    _ = Link.phones
  }

  func end() {
    turn.lock()
    ended = true
    watch?.stop()
    (phone, watch) = (nil, nil)
    turn.broadcast()
    turn.unlock()
  }

  /// Remembers what Finder waits with, to tell it when it may try again.
  func refused(_ e: Refused) {
    if [.locked, .starting, .noCard].contains(e.kind) { waiting.withLock { $0 = true } }
  }

  // ── the connection ────────────────────────────────────────────────────────

  /// The phone, connected. Waits for it when it is only just being reached, and
  /// throws "gone" when it is not there.
  func now() throws -> Phone {
    turn.lock()
    defer { turn.unlock() }
    while true {
      if let phone, !phone.isGone { return phone }
      if ended { throw Refused(kind: .gone, why: "this folder was closed") }
      if !opening {
        // A hundred files that all fail ask once, not a hundred times.
        if let failed, failed.at.timeIntervalSinceNow > -2 { throw failed.why }
        reach()
      }
      turn.wait()
      if !opening, let failed { throw failed.why }
    }
  }

  /// Connects in good time, without waiting for it.
  func wake() {
    turn.lock()
    defer { turn.unlock() }
    if phone.map({ $0.isGone }) ?? true, !opening, !ended, failed.map({ $0.at.timeIntervalSinceNow < -2 }) ?? true { reach() }
  }

  /// Starts connecting. Called with `turn` held.
  private func reach() {
    opening = true
    failed = nil
    Thread.detachNewThread { [self] in
      // In the first moments of this program the list of phones is still on its way.
      var way = Link.phones.serial(of: id)
      let until = Date() + 5
      while way == nil, Date() < until {
        Thread.sleep(forTimeInterval: 0.05)
        way = Link.phones.serial(of: id)
      }
      let began = Date()
      let r = Result<(Phone, Watch), Error> {
        guard let way else { throw Refused(kind: .gone, why: "it is not connected") }
        let p = try Phone(serial: way, dex: Link.dex)
        // Without it nobody would hear of changes, nor that its program on the phone ended.
        guard let w = Watch(p) else { throw Refused(kind: .gone, why: "it ended as soon as it was there") }
        return (p, w)
      }
      var next: Double?
      turn.lock()
      opening = false
      switch r {
      case .success(let (p, w)) where !ended:
        log("files: \(id) is there after \(Int(Date().timeIntervalSince(began) * 1000)) ms, as \(way ?? "")")
        let old = watch
        (phone, serial, watch, since, vain) = (p, way ?? "", w, Date(), 0)
        follow(p, w)
        old?.stop()
      case .success: break
      case .failure(let e):
        let why = e as? Refused ?? Refused(kind: .gone, why: "\(e)")
        log("files: \(id) is not there: \(why)")
        // Whatever it was: to Finder a phone that cannot be reached is one that may come back.
        failed = (Date(), Refused(kind: .gone, why: why.why))
        // adb has it all the same, as while Android starts its storage again. Finder asks only when a person does
        // something, so it is tried again without that: ever more seldom, and at least once a minute.
        if way != nil, !ended {
          vain += 1
          next = min(60, 5 * Double(vain))
        }
      }
      turn.broadcast()
      turn.unlock()
      if let next { startAgain(after: next) }
    }
  }

  /// adb has other phones than a moment ago.
  private func listChanged() {
    guard let way = Link.phones.serial(of: id) else { return }
    turn.lock()
    defer { turn.unlock() }
    if ended || opening { return }
    let there = phone.map { !$0.isGone } ?? false
    // There, and by the same way as before.
    if there && way == serial { return }
    // From Wi-Fi to the cable: what runs goes on over the old way, everything new takes this one.
    failed = nil
    reach()
    if !there { mayTryAgain() }
  }

  /// Nothing more is heard of changes, and not because this Mac ended that itself: the program on the phone is gone. The
  /// phone counts as gone only a moment later, when its other way ends too, so that is not asked here.
  private func lost(_ w: Watch) {
    turn.lock()
    let mine = watch === w && !ended
    // What still runs over it has it in its own hands, and ends by itself.
    if mine { (phone, watch) = (nil, nil) }
    turn.unlock()
    if mine { startAgain() }
  }

  /// The program on the phone ended. When the phone itself is still there, Android ended it: it does so with everything
  /// that has a file open on a memory card that is taken out. It is started once more, and Finder goes on.
  private func startAgain(after: Double? = nil) {
    turn.lock()
    // One that ends as soon as it runs is not started again and again.
    let wait = after ?? (since.timeIntervalSinceNow < -10 ? 0.5 : 30)
    planned += 1
    let mine = planned
    turn.unlock()
    later.asyncAfter(deadline: .now() + wait) { [weak self] in
      guard let self else { return }
      turn.lock()
      defer { turn.unlock() }
      // Somebody was quicker; or the phone is away, and `listChanged` does this when it is back.
      guard mine == planned, !ended, !opening, phone?.isGone ?? true, Link.phones.serial(of: id) != nil else { return }
      failed = nil
      reach()
      mayTryAgain()
    }
  }

  /// Finder keeps what it could not do while the phone was away, and does it now.
  private func mayTryAgain(_ then: @escaping () -> Void = {}) {
    waiting.withLock { $0 = false }
    manager.signalErrorResolved(NSFileProviderError(.serverUnreachable)) { _ in then() }
  }

  /// Large files go over Wi-Fi too while the phone is on the cable.
  func bothWays(_ p: Phone) { Link.phones.beside(p, id) }

  // ── what changes on the phone ─────────────────────────────────────────────

  /// Hears of changes in all folders a person has opened, and looks at each of
  /// them once: it may have changed while nobody was listening.
  private func follow(_ p: Phone, _ w: Watch) {
    Thread.detachNewThread { [weak self] in
      guard let folders = try? self?.store.opened(most: 200).compactMap({ try? self?.store.path($0) }) else { return }
      folders.forEach(w.add)
      self?.later.async { self?.look(at: folders, p) }
      while let path = try? w.next() {
        guard let self else { return }
        // Many files in one folder are one change: it is listed once they have come to rest for a moment.
        if self.changed.withLock({ $0.insert(path).inserted }) {
          self.later.asyncAfter(deadline: .now() + 0.25) { self.look(at: [path], p) }
        }
      }
      self?.lost(w)
    }
  }

  /// A folder is about to be listed for the first time: from now on its changes are heard of.
  func watch(_ path: String) {
    turn.lock()
    let w = watch
    added += 1
    // The phone watches some 250 and lets go of the ones it was told of longest ago.
    let again = added % 100 == 0
    turn.unlock()
    if again { (try? store.opened(most: 100).compactMap { try store.path($0) })?.forEach { w?.add($0) } }
    w?.add(path)
  }

  /// A folder that was made here. Finder never asks what is in it, so it has to be told: also of what was there already,
  /// where the phone had a folder of that name.
  func keep(_ folder: Int64, _ path: String, _ p: Phone) {
    try? store.has(folder)
    watch(path)
    later.asyncAfter(deadline: .now() + 0.25) { self.look(at: [path], p) }
  }

  /// A folder has another path now, and with it everything in it that is watched.
  func moved(to path: String) {
    turn.lock()
    let w = watch
    turn.unlock()
    (try? store.opened(most: 200).compactMap { try store.path($0) })?.filter { $0 == path || $0.hasPrefix(path + "/") }.forEach { w?.add($0) }
  }

  private func look(at folders: [String], _ p: Phone) {
    var news = false
    for path in folders {
      changed.withLock { _ = $0.remove(path) }
      do {
        guard let folder = try store.number(of: path) else { continue }
        let asOf = store.times(folder)
        guard let all = try store.merge(folder, p.list(path), asOf: asOf, heard: false) else {
          // This Mac was at work in it meanwhile: once more, in a moment.
          if changed.withLock({ $0.insert(path).inserted }) { later.asyncAfter(deadline: .now() + 0.5) { self.look(at: [path], p) } }
          continue
        }
        news = all.news || news
      } catch let e as Refused where e.kind == .notFound || e.kind == .noCard {
        // Its own folder tells of it.
      } catch let e as Refused where [.gone, .locked, .starting].contains(e.kind) {
        // The phone or its storage went. Everything is looked at when that is back.
        break
      } catch {
        log("files: a folder could not be looked at again: \(error)")
      }
    }
    let tell = { [manager] in if news { manager.signalEnumerator(for: .workingSet) { _ in } } }
    // Memory cards come and go in the top folder, and it is told of when the storage is back. What waited for either goes
    // first: a folder Finder is about to make must not meet the same one among the news.
    if folders.contains("/"), waiting.withLock({ $0 }) { mayTryAgain(tell) } else { tell() }
  }
}

/// A value only one thread has at a time.
final class Locked<T> {
  private var value: T
  private let lock = NSLock()
  init(_ value: T) { self.value = value }
  func withLock<R>(_ work: (inout T) throws -> R) rethrows -> R {
    lock.lock()
    defer { lock.unlock() }
    return try work(&value)
  }
}
