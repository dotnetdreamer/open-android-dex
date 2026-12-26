// How Finder learns what is in a folder, and what changed anywhere.

import FileProvider
import Foundation

/// A folder, when Finder opens it for the first time. From then on Finder keeps
/// it itself, and hears of changes from [`News`].
final class Listing: NSObject, NSFileProviderEnumerator {
  private let files: Files, folder: Int64
  init(_ files: Files, _ folder: Int64) { (self.files, self.folder) = (files, folder) }
  func invalidate() {}

  func enumerateItems(for o: NSFileProviderEnumerationObserver, startingAt page: NSFileProviderPage) {
    // On a thread of its own: it waits for the phone, and other folders may be opened meanwhile.
    Thread.detachNewThread { [files, folder] in
      do {
        let all = try files.list(folder)
        // In portions: one message with ten thousand files in it is refused.
        for from in stride(from: 0, to: all.count, by: 500) { o.didEnumerate(Array(all[from..<min(from + 500, all.count)])) }
        o.finishEnumerating(upTo: nil)
      } catch { o.finishEnumeratingWithError(Files.asFinder(error)) }
    }
  }
}

/// Everything that changed on the phone in the folders a person has opened.
final class News: NSObject, NSFileProviderEnumerator {
  private let files: Files
  init(_ files: Files) { self.files = files }
  func invalidate() {}

  /// At the very beginning there is nothing Finder would have to know: it asks for folders as they are opened.
  /// It is the beginning too when the phone was taken out of Finder and is back: the folders of that time are not open now.
  func enumerateItems(for o: NSFileProviderEnumerationObserver, startingAt page: NSFileProviderPage) {
    try? files.store.nothingIsOpen()
    o.finishEnumerating(upTo: nil)
  }

  func currentSyncAnchor(completionHandler: @escaping (NSFileProviderSyncAnchor?) -> Void) {
    completionHandler((try? files.store.anchor()).map { NSFileProviderSyncAnchor(Data($0.utf8)) })
  }

  func enumerateChanges(for o: NSFileProviderChangeObserver, from anchor: NSFileProviderSyncAnchor) {
    do {
      // Connects when that has not happened yet: changes are heard of from the moment Finder wants to know of them.
      files.link.wake()
      guard let c = try files.store.changes(since: String(decoding: anchor.rawValue, as: UTF8.self), most: 500) else {
        return o.finishEnumeratingWithError(NSFileProviderError(.syncAnchorExpired))
      }
      if !c.new.isEmpty { o.didUpdate(c.new.map(Item.init)) }
      if !c.gone.isEmpty { o.didDeleteItems(withIdentifiers: c.gone.map(NSFileProviderItemIdentifier.init(number:))) }
      o.finishEnumeratingChanges(upTo: NSFileProviderSyncAnchor(Data(c.upTo.utf8)), moreComing: c.more)
    } catch { o.finishEnumeratingWithError(Files.asFinder(error)) }
  }
}
