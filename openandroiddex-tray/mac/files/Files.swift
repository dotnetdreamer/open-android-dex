// A phone as a folder in Finder: the extension macOS runs for it
// (doc/tray-and-files.md). One of these for each phone that is shown.
//
// macOS keeps a folder of its own on this Mac and asks here for what is
// missing in it: a folder's list when it is opened, a file when it is read. What
// a person changes there it hands over, and tries again by itself while the
// phone is away. So this only has to do each thing once, and say truly how it
// went: "not there now" is tried again when the phone is back, and nothing
// else is.
//
// macOS makes one of these for every burst of questions. What lasts longer is in
// Kept.swift.
//
// The program runs in a sandbox in every edition of the app. It may speak to
// this Mac's adb server and to nothing else, and starts none.

import FileProvider
import Foundation

@objc(OADXFiles)
final class Files: NSObject, NSFileProviderReplicatedExtension {
  let manager: NSFileProviderManager
  private let id: String
  private var kept: Kept { Kept.of(id, manager) }
  var store: Store { kept.store }
  var link: Link { kept.link }

  /// A request waits for the phone on a thread of its own, up to as many as macOS hands over at once (Info.plist).
  private static let work: OperationQueue = {
    let q = OperationQueue()
    q.maxConcurrentOperationCount = 96
    q.qualityOfService = .userInitiated
    return q
  }()

  required init(domain: NSFileProviderDomain) {
    id = domain.identifier.rawValue
    manager = NSFileProviderManager(for: domain)!
    super.init()
    _ = kept
  }

  /// Seconds after the last question, or because the folder is gone. Which of the two, macOS knows a moment later.
  func invalidate() { DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + 1) { Kept.look() } }

  // ── how a request runs ────────────────────────────────────────────────────

  /// Runs `job` on a thread that may wait, with the word that it is not wanted any more.
  private func run<T>(_ progress: Progress, _ job: @escaping (Stop) throws -> T, done: @escaping (Result<T, Error>) -> Void) -> Progress {
    let stop = Stop()
    progress.isCancellable = true
    progress.cancellationHandler = { stop.now() }
    Files.work.addOperation { [self] in
      let r = Result { try job(stop) }
      if case .failure(let e as Refused) = r { link.refused(e) }
      done(r.mapError(Files.asFinder))
    }
    return progress
  }

  /// What went wrong, in the words Finder knows.
  static func asFinder(_ e: Error) -> Error {
    guard let r = e as? Refused else { return e }
    switch r.kind {
    case .notFound: return NSFileProviderError(.noSuchItem)
    case .exists: return NSFileProviderError(.filenameCollision)
    case .full: return NSFileProviderError(.insufficientQuota)
    case .notEmpty: return NSFileProviderError(.directoryNotEmpty)
    // Not unlocked since it was started, its storage being started again, the memory card out: as good as not there. Finder
    // keeps what waits, and tries again when it hears that it may (Link).
    case .gone, .locked, .starting, .noCard: return NSFileProviderError(.serverUnreachable)
    case .denied: return CocoaError(.fileWriteNoPermission)
    case .stopped: return CocoaError(.userCancelled)
    case .changed, .failed:
      log("files: \(r.why)")
      return NSFileProviderError(.cannotSynchronize, userInfo: [NSLocalizedDescriptionKey: r.why])
    }
  }

  /// A file Finder names, and where it is on the phone.
  private func place(_ i: NSFileProviderItemIdentifier) throws -> (Store.Row, String) {
    guard let n = i.number, let r = try store.item(n), let path = try store.path(n) else {
      throw NSError.fileProviderErrorForNonExistentItem(withIdentifier: i)
    }
    return (r, path)
  }

  static func join(_ folder: String, _ name: String) -> String { folder == "/" ? "/" + name : folder + "/" + name }

  // ── what is there ─────────────────────────────────────────────────────────

  func item(for i: NSFileProviderItemIdentifier, request: NSFileProviderRequest, completionHandler: @escaping (NSFileProviderItem?, Error?) -> Void) -> Progress {
    // From the list here, whether the phone is there or not: Finder asks this of everything it shows.
    do { completionHandler(Item(try place(i).0), nil) } catch { completionHandler(nil, Files.asFinder(error)) }
    return Progress()
  }

  func enumerator(for container: NSFileProviderItemIdentifier, request: NSFileProviderRequest) throws -> NSFileProviderEnumerator {
    if container == .workingSet { return News(self) }
    guard let n = container.number else { throw NSError.fileProviderErrorForNonExistentItem(withIdentifier: container) }
    return Listing(self, n)
  }

  /// A folder as the phone has it now.
  func list(_ folder: Int64) throws -> [Item] {
    // The Trash is this Mac's own view of what it put into the phone's "Recently deleted".
    if folder == Store.trash { return try store.children(of: folder).map(Item.init) }
    guard let path = try store.path(folder) else { throw NSError.fileProviderErrorForNonExistentItem(withIdentifier: .init(number: folder)) }
    let phone = try link.now()
    link.watch(path)
    var all: (rows: [Store.Row], news: Bool)?
    for tries in 1...5 where all == nil {
      let asOf = store.times(folder)
      all = try store.merge(folder, phone.list(path), asOf: tries < 5 ? asOf : nil, heard: true)
    }
    guard let all else { return [] }
    // Finder has this very list, so only what is gone or different from an earlier one is news.
    if all.news { manager.signalEnumerator(for: .workingSet) { _ in } }
    return all.rows.map(Item.init)
  }

  // ── from the phone ────────────────────────────────────────────────────────

  /// An empty file beside the system's own, for what is on its way; and its end when that did not come.
  private func arriving<T>(_ work: (URL, Int32) throws -> T) throws -> T {
    let u = try manager.temporaryDirectoryURL().appendingPathComponent(UUID().uuidString)
    let fd = open(u.path, O_CREAT | O_EXCL | O_RDWR, 0o600)
    guard fd >= 0 else { throw CocoaError(.fileWriteUnknown) }
    defer { close(fd) }
    do { return try work(u, fd) } catch {
      unlink(u.path)
      throw error
    }
  }

  /// A file from `from` to `to`, into `fd` at the same place there. A phone that goes for a moment (a cable that is moved,
  /// Wi-Fi that drops) is waited for, or the program that reads would hear of an error; and what had come by then stays.
  private func get(_ path: String, _ e: Entry, _ from: Int64, _ to: Int64, into fd: Int32, first: Bool, _ stop: Stop, _ came: Counted) throws {
    var at = from, gone: Date?
    repeat {
      let end = min(to, at + 64 << 20), had = came.now
      do {
        try link.now().get(path, e, from: at, length: end - at, into: fd, first: first, stop: stop, came: came.more)
        (at, gone) = (end, nil)
      } catch let e as Refused where e.kind == .gone && !stop.said {
        gone = gone ?? Date()
        if gone!.timeIntervalSinceNow < -Files.patience { throw e }
        came.back(to: had)
        Thread.sleep(forTimeInterval: 0.3)
      }
    } while at < to
  }
  /// The icon says that the phone is away a moment after this, and then macOS waits for nothing any more (bar/Bar.swift).
  private static let patience = 20.0

  func fetchContents(
    for i: NSFileProviderItemIdentifier, version: NSFileProviderItemVersion?, request: NSFileProviderRequest,
    completionHandler: @escaping (URL?, NSFileProviderItem?, Error?) -> Void
  ) -> Progress {
    let progress = Progress(totalUnitCount: 1)
    return run(progress) { [self] stop in
      var (r, path) = try place(i)
      Busy.tell()
      defer { Busy.tell() }
      for tries in 1... {
        do {
          return try arriving { u, fd in
            progress.totalUnitCount = max(r.size, 1)
            try get(path, r.entry, 0, r.size, into: fd, first: request.isFileViewerRequest, stop, Counted(progress))
            return (u, Item(r))
          }
        } catch let e as Refused where e.kind == .changed && tries == 1 {
          // Another file than the one that was listed: as it is now, then.
          r = try store.put(r.parent, link.now().stat(path))
          (r, path) = try place(i)
        }
      }
      fatalError("a loop without an end")
    } done: { r in
      switch r {
      case .success(let (u, item)): completionHandler(u, item, nil)
      case .failure(let e): completionHandler(nil, nil, e)
      }
    }
  }

  /// A part of a file: what a program reads now and some way ahead. The rest of it stays a hole, and is asked for when it is read.
  func part(
    _ progress: Progress, _ i: NSFileProviderItemIdentifier, _ version: NSFileProviderItemVersion, _ wanted: NSRange, _ step: Int64, first: Bool,
    done: @escaping (Result<(URL, Item, NSRange), Error>) -> Void
  ) -> Progress {
    run(progress, { [self] stop in
      let (r, path) = try place(i), item = Item(r)
      // Parts of two states of a file must never be put together.
      guard item.itemVersion.contentVersion == version.contentVersion else { throw NSFileProviderError(.versionNoLongerAvailable) }
      let from = Int64(wanted.location) / step * step
      let to = min(r.size, (max(Int64(wanted.location + wanted.length), from + kept.pieces.next(r.id, from: from)) + step - 1) / step * step)
      let began = Date()
      Busy.tell()
      defer { Busy.tell() }
      do {
        return try arriving { u, fd in
          // The piece lies where it does in the whole file, and the file must end with it: macOS says that more is ignored,
          // and refuses it ("extent length is not as expected").
          guard ftruncate(fd, to) == 0 else { throw CocoaError(.fileWriteOutOfSpace) }
          progress.totalUnitCount = max(to - from, 1)
          try get(path, r.entry, from, to, into: fd, first: first, stop, Counted(progress))
          kept.pieces.came(r.id, from..<to, after: -began.timeIntervalSinceNow)
          return (u, item, NSRange(location: Int(from), length: Int(to - from)))
        }
      } catch let e as Refused where e.kind == .changed {
        throw NSFileProviderError(.versionNoLongerAvailable)
      }
    }, done: done)
  }

  // ── to the phone ──────────────────────────────────────────────────────────

  /// A file from this Mac at `path`, as the phone then has it.
  private func send(_ u: URL, to path: String, time: Date?, replace: Bool, _ progress: Progress, _ stop: Stop) throws -> Entry {
    let fd = open(u.path, O_RDONLY)
    guard fd >= 0 else { throw CocoaError(.fileReadUnknown) }
    defer { close(fd) }
    var s = stat()
    guard fstat(fd, &s) == 0 else { throw CocoaError(.fileReadUnknown) }
    let ms = time.map { Int64($0.timeIntervalSince1970 * 1000) } ?? Int64(s.st_mtimespec.tv_sec) * 1000
    progress.totalUnitCount = max(s.st_size, 1)
    let phone = try link.now()
    if s.st_size > 16 << 20 { link.bothWays(phone) }
    let went = Counted(progress)
    Busy.tell()
    defer { Busy.tell() }
    return try phone.put(path, size: s.st_size, time: ms, replace: replace, from: fd, stop: stop, went: went.more)
  }

  func createItem(
    basedOn t: NSFileProviderItem, fields: NSFileProviderItemFields, contents: URL?, options: NSFileProviderCreateItemOptions, request: NSFileProviderRequest,
    completionHandler: @escaping (NSFileProviderItem?, NSFileProviderItemFields, Bool, Error?) -> Void
  ) -> Progress {
    let progress = Progress(totalUnitCount: 1)
    let name = t.nameForPhone, folder = t.contentType?.conforms(to: .directory) ?? false
    if isOfTheMac(name) || t.contentType == .symbolicLink {
      completionHandler(nil, [], false, NSFileProviderError(.excludedFromSync))
      return progress
    }
    return run(progress) { [self] stop -> Item? in
      let (parent, at) = try place(t.parentItemIdentifier)
      return try store.own(parent.id, name) { try create(t, folder, in: parent, Files.join(at, name), contents, options, progress, stop) }
    } done: { r in
      switch r {
      case .success(let i): completionHandler(i, [], false, nil)
      case .failure(let e): completionHandler(nil, [], false, e)
      }
    }
  }

  private func create(
    _ t: NSFileProviderItem, _ folder: Bool, in parent: Store.Row, _ path: String, _ contents: URL?, _ options: NSFileProviderCreateItemOptions, _ progress: Progress,
    _ stop: Stop
  ) throws -> Item? {
    let phone = try link.now()
    /// The one that is there already, when it may be this very one.
    func same() -> Entry? {
      guard let e = try? phone.stat(path), e.folder == folder else { return nil }
      return folder || (contents == nil || e.size == t.documentSize??.int64Value) && options.contains(.mayAlreadyExist) ? e : nil
    }
    do {
      if folder {
        // Two folders of one name are one: what is in them is merged, as the Mac's own copying does.
        do { try phone.mkdir(path) } catch let e as Refused where e.kind == .exists && same() != nil {}
        let r = try store.put(parent.id, phone.stat(path))
        link.keep(r.id, path, phone)
        return Item(r)
      }
      guard let contents else { return try same().map { Item(try store.put(parent.id, $0)) } }
      return Item(try store.put(parent.id, send(contents, to: path, time: t.contentModificationDate ?? nil, replace: false, progress, stop)))
    } catch let e as Refused where e.kind == .exists {
      if let e = same() { return Item(try store.put(parent.id, e)) }
      // Somebody made one of that name on the phone meanwhile. Finder gives this one another name.
      throw try NSError.fileProviderErrorForCollision(with: Item(store.put(parent.id, phone.stat(path))))
    }
  }

  func modifyItem(
    _ i: NSFileProviderItem, baseVersion: NSFileProviderItemVersion, changedFields: NSFileProviderItemFields, contents: URL?, options: NSFileProviderModifyItemOptions,
    request: NSFileProviderRequest, completionHandler: @escaping (NSFileProviderItem?, NSFileProviderItemFields, Bool, Error?) -> Void
  ) -> Progress {
    let progress = Progress(totalUnitCount: 1)
    return run(progress) { [self] stop -> Item in
      var (r, path) = try place(i.itemIdentifier)
      if changedFields.contains(.filename) || changedFields.contains(.parentItemIdentifier) {
        let phone = try link.now()
        if i.parentItemIdentifier == .trashContainer {
          // Into the phone's own "Recently deleted", for thirty days; "Put Back" in the Mac's Trash brings it from there.
          r = try store.own(r.parent, r.name) {
            let there = r.place == nil ? try phone.toTrash(path) : path
            return try store.move(r.id, to: Store.trash, i.nameForPhone, place: there)
          }
        } else {
          let (parent, at) = try place(i.parentItemIdentifier)
          let new = Files.join(at, i.nameForPhone)
          r = try store.own(r.parent, r.name) {
            try store.own(parent.id, i.nameForPhone) {
              if new != path {
                do { try phone.rename(path, to: new, replace: false) } catch let e as Refused where e.kind == .exists {
                  throw try NSError.fileProviderErrorForCollision(with: Item(store.put(parent.id, phone.stat(new))))
                }
              }
              return try store.move(r.id, to: parent.id, i.nameForPhone)
            }
          }
          if r.folder && new != path { link.moved(to: new) }
          path = new
        }
      }
      if changedFields.contains(.contents), let contents, !r.folder, r.place == nil {
        r = try store.own(r.parent, r.name) {
          try store.put(r.parent, send(contents, to: path, time: i.contentModificationDate ?? nil, replace: true, progress, stop))
        }
      }
      // Everything else (dates, tags, a colour) is this Mac's: the phone has no place for it.
      return Item(r)
    } done: { r in
      switch r {
      case .success(let i): completionHandler(i, [], false, nil)
      case .failure(let e): completionHandler(nil, [], false, e)
      }
    }
  }

  func deleteItem(
    identifier i: NSFileProviderItemIdentifier, baseVersion: NSFileProviderItemVersion, options: NSFileProviderDeleteItemOptions, request: NSFileProviderRequest,
    completionHandler: @escaping (Error?) -> Void
  ) -> Progress {
    run(Progress(totalUnitCount: 1)) { [self] _ in
      // One that is not listed is gone already, which is what was asked for.
      guard let n = i.number, let r = try store.item(n), let path = try store.path(n) else { return }
      let phone = try link.now()
      try store.own(r.parent, r.name) {
        do {
          if r.parent == Store.trash {
            // The Mac's Trash was emptied. Only what lies in the phone's own "Recently deleted" is ever deleted
            // for good, one thing at a time; a folder with something in it goes there by itself after its thirty days.
            try phone.deleteForGood(path)
          } else {
            _ = try phone.toTrash(path)
          }
        } catch let e as Refused where e.kind == .notFound || e.kind == .notEmpty {}
        try store.remove(n)
      }
    } done: { r in
      if case .failure(let e) = r { completionHandler(e) } else { completionHandler(nil) }
    }
  }
}

/// Bytes counted from several threads, for the ring Finder shows.
final class Counted {
  private let n = Locked<Int64>(0)
  private let progress: Progress
  init(_ progress: Progress) { self.progress = progress }
  var now: Int64 { n.withLock { $0 } }
  func more(_ bytes: Int64) {
    n.withLock {
      $0 += bytes
      // One that had to begin again counts its first pieces twice.
      progress.completedUnitCount = min($0, max(progress.totalUnitCount, 1))
    }
  }
  func back(to: Int64) {
    n.withLock {
      $0 = to
      progress.completedUnitCount = to
    }
  }
}

/// The word to the icon in the menu bar that something is on its way to a phone or from it. How much there is it finds out
/// for itself (phones/main.swift): it draws a bar, and does not quit in the middle of a copy.
enum Busy {
  /// This extension is named after the app: com.ccrstech.openandroiddex.files, and .finder in the App Store edition.
  static let name = (Bundle.main.bundleIdentifier ?? "") + ".busy"
  private static let last = Locked(Date.distantPast)
  static func tell() {
    let now = last.withLock { l -> Bool in
      guard l.timeIntervalSinceNow < -0.5 else { return false }
      l = Date()
      return true
    }
    if now { notify_post(name) }
  }
}
