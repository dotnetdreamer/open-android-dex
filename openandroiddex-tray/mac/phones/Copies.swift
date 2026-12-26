// What stays on this Mac when a phone's folder is taken out of Finder.
//
// macOS keeps what the phone does not have yet, in a folder of its own beside the
// others. But it can also keep a file that was in use the moment it came: macOS
// could not mark that one as "may go" then, and does not try again. Such a file is
// only a copy of what is on the phone. It would look like one that never arrived,
// and lie on the disk for good.
//
// So before a folder goes, macOS is asked to let go of every file it holds. It does
// that only for one the phone has just as it is here. One that was changed it
// refuses, even when that was this very moment, and to the same size and time.

import FileProvider

/// Has macOS let go of what is only a copy in this folder.
func letGo(_ d: NSFileProviderDomain) {
  let m = manager(d), g = DispatchGroup()
  for i in everything(m.enumeratorForMaterializedItems()) where i.contentType != .folder {
    g.enter()
    m.evictItem(identifier: i.itemIdentifier) { _ in g.leave() }
  }
  // Thousands take a while. What is still held then, macOS sorts out itself, all but the few of above.
  _ = g.wait(timeout: .now() + 8)
}

/// Where macOS kept something of the person's, or nil: it names a place even when it had nothing to put there, and what only
/// the Mac itself put into a folder, such as a .DS_Store, is nobody's.
func kept(_ place: URL) -> String? {
  var s = stat()
  let inside = FileManager.default.enumerator(at: place, includingPropertiesForKeys: nil)?.compactMap { $0 as? URL } ?? []
  for u in inside where isOfTheMac(u.lastPathComponent) {
    guard lstat(u.path, &s) == 0, s.st_mode & S_IFMT == S_IFREG, unlink(u.path) == 0 else { continue }
    // The folders it was in go with it, when there is nothing else in them.
    var up = u.deletingLastPathComponent()
    while up.path.hasPrefix(place.path), rmdir(up.path) == 0 { up.deleteLastPathComponent() }
  }
  // One this program may not look into counts as "something".
  return lstat(place.path, &s) != 0 && errno == ENOENT ? nil : place.path
}

/// All that one of macOS' lists has; nothing when it could not be read in a few seconds.
private func everything(_ list: NSFileProviderEnumerator) -> [NSFileProviderItem] {
  let g = Gather(list)
  list.enumerateItems(for: g, startingAt: NSFileProviderPage(Data()))
  return g.done.wait(timeout: .now() + 8) == .success ? g.items : []
}

private final class Gather: NSObject, NSFileProviderEnumerationObserver {
  let done = DispatchSemaphore(value: 0)
  private(set) var items: [NSFileProviderItem] = []
  private let list: NSFileProviderEnumerator
  init(_ list: NSFileProviderEnumerator) { self.list = list }

  func didEnumerate(_ more: [NSFileProviderItemProtocol]) { items += more }
  func finishEnumerating(upTo next: NSFileProviderPage?) {
    if let next { list.enumerateItems(for: self, startingAt: next) } else { done.signal() }
  }
  func finishEnumeratingWithError(_: Error) { done.signal() }
}
