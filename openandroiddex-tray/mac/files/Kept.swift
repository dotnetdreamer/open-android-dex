// What this program keeps of one phone, for as long as the phone's folder is in
// Finder and the phone is there.
//
// macOS makes a new `Files` for every burst of questions, lets go of it seven
// seconds after the last one, and ends the program half a minute later. But
// Finder keeps an eye on every folder's Trash and has the program started again
// five seconds after its end: over and over, and each start is work for the
// phone as well. So the program stays (`Staying` below): one start instead of a
// hundred an hour. It keeps the connection, and hears what changes on the phone
// when nobody has asked for a while.
//
// It goes when there is nothing to stay for: the folder was taken out of
// Finder, the phone is away, or another version of the app is in its place.

import FileProvider
import Foundation

final class Kept {
  let store: Store
  let link: Link
  let pieces = Pieces()
  /// Held for as long as this program shall go on.
  private let stay = Locked<NSFileProviderService?>(nil)

  private static let all = Locked<[String: Kept]>([:])

  static func of(_ id: String, _ manager: NSFileProviderManager) -> Kept {
    _ = clock
    return all.withLock { a in
      if let p = a[id] { return p }
      let p = Kept(id, manager)
      a[id] = p
      return p
    }
  }

  private init(_ id: String, _ manager: NSFileProviderManager) {
    let at = Kept.home.appendingPathComponent("\(id).db").path
    do {
      store = try Store(at: at)
    } catch {
      // A damaged one is no loss: Finder then looks at everything again.
      log("files: a new list for \(id): \(error)")
      ["", "-wal", "-shm"].forEach { try? FileManager.default.removeItem(atPath: at + $0) }
      store = (try? Store(at: at)) ?? (try! Store(at: ":memory:"))
    }
    link = Link(id: id, store: store, manager: manager)
    manager.getService(named: Staying.name, for: .rootContainer) { [weak self] service, e in
      // Without it all still works, only with a new start every half minute.
      if service == nil { log("files: nothing to stay for \(id) with: \(e.map { "\($0)" } ?? "no answer")") }
      self?.stay.withLock { $0 = service }
    }
  }

  private static let home: URL = {
    let u = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
    try? FileManager.default.createDirectory(at: u, withIntermediateDirectories: true)
    oadx_log_to(FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask)[0].appendingPathComponent("Logs/files.log").path)
    log("files: started (\(Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") ?? "?"), \(ProcessInfo.processInfo.operatingSystemVersionString))")
    return u
  }()

  // ── whether to stay ───────────────────────────────────────────────────────

  /// Looks whether there is still something to stay for: when macOS let go of a `Files`, when the icon starts, and once a minute.
  static func look() {
    if number(of: program) != born {
      log("files: another version is in this one's place")
      exit(0)
    }
    NSFileProviderManager.getDomainsWithCompletionHandler { domains, e in
      if e != nil { return }
      let there = Set(domains.filter { !$0.isDisconnected }.map(\.identifier.rawValue))
      let gone = all.withLock { a -> [Kept] in
        let g = a.filter { !there.contains($0.key) }
        g.keys.forEach { a[$0] = nil }
        return Array(g.values)
      }
      gone.forEach {
        $0.link.end()
        $0.stay.withLock { $0 = nil }
      }
    }
  }

  /// This program's own file, by the number the disk has for it: another version at the same place has another one.
  private static let program = Bundle.main.executablePath ?? ""
  private static let born = number(of: program)
  private static func number(of path: String) -> UInt64 {
    var s = stat()
    return stat(path, &s) == 0 ? UInt64(s.st_ino) : 0
  }

  private static let clock: DispatchSourceTimer = {
    _ = born
    var token: Int32 = 0
    notify_register_dispatch((Bundle.main.bundleIdentifier ?? "") + ".look", &token, .global(qos: .utility)) { _ in look() }
    let t = DispatchSource.makeTimerSource(queue: .global(qos: .utility))
    t.schedule(deadline: .now() + 60, repeating: 60, leeway: .seconds(30))
    t.setEventHandler { look() }
    t.resume()
    return t
  }()
}

/// How a program macOS runs for a folder can go on running. macOS ends it when no question to it is open any more, and
/// a service somebody holds counts as one. This one is only ever held, by this program itself; nobody can call it.
final class Staying: NSObject, NSFileProviderServiceSource, NSXPCListenerDelegate {
  static let name = NSFileProviderServiceName((Bundle.main.bundleIdentifier ?? "") + ".stay")
  let serviceName = Staying.name
  private let listener = NSXPCListener.anonymous()

  func makeListenerEndpoint() throws -> NSXPCListenerEndpoint {
    listener.delegate = self
    listener.resume()
    return listener.endpoint
  }
  func listener(_: NSXPCListener, shouldAcceptNewConnection _: NSXPCConnection) -> Bool { false }
}

extension Files: NSFileProviderServicing {
  func supportedServiceSources(for _: NSFileProviderItemIdentifier, completionHandler: @escaping ([NSFileProviderServiceSource]?, Error?) -> Void) -> Progress {
    completionHandler([Staying()], nil)
    return Progress()
  }
}
