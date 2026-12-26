// A file as Finder wants it told.

import FileProvider
import Foundation
import UniformTypeIdentifiers

extension NSFileProviderItemIdentifier {
  /// The number it has in Store; nil for what is no file of a phone's.
  var number: Int64? {
    switch self {
    case .rootContainer: return Store.root
    case .trashContainer: return Store.trash
    default: return Int64(rawValue)
    }
  }

  init(number: Int64) {
    switch number {
    case Store.root: self = .rootContainer
    case Store.trash: self = .trashContainer
    default: self.init(String(number))
    }
  }
}

extension NSFileProviderItem {
  /// Its name as phones write names. macOS hands over an é as an e and an accent, which on a phone is another name:
  /// nothing there would find it, and a second copy would come to lie beside it.
  var nameForPhone: String { filename.precomposedStringWithCanonicalMapping }
}

final class Item: NSObject, NSFileProviderItem, NSFileProviderItemDecorating {
  let row: Store.Row
  init(_ row: Store.Row) { self.row = row }

  var itemIdentifier: NSFileProviderItemIdentifier { .init(number: row.id) }
  var parentItemIdentifier: NSFileProviderItemIdentifier { row.id == Store.root ? .rootContainer : .init(number: row.parent) }
  /// The two at the top have no name on the phone. Finder shows the phone's name and never these, but ends a provider
  /// that gives an item without one.
  var filename: String { row.id == Store.root ? "phone" : row.id == Store.trash ? "trash" : row.name }

  var contentType: UTType {
    let ending = (row.name as NSString).pathExtension
    if row.folder {
      // A folder that is one document to the Mac (a .pages, an .app) stays one.
      let t = UTType(filenameExtension: ending, conformingTo: .directory)
      return t.flatMap { !$0.isDynamic && $0.conforms(to: .package) ? $0 : nil } ?? .folder
    }
    return UTType(filenameExtension: ending) ?? .data
  }

  var capabilities: NSFileProviderItemCapabilities {
    if row.id == Store.root { return [.allowsReading, .allowsContentEnumerating, .allowsAddingSubItems] }
    return row.folder
      ? [.allowsReading, .allowsContentEnumerating, .allowsAddingSubItems, .allowsRenaming, .allowsReparenting, .allowsTrashing, .allowsDeleting]
      : [.allowsReading, .allowsWriting, .allowsRenaming, .allowsReparenting, .allowsTrashing, .allowsDeleting]
  }

  var documentSize: NSNumber? { row.folder ? nil : NSNumber(value: row.size) }
  var contentModificationDate: Date? { row.time == 0 ? nil : Date(timeIntervalSince1970: Double(row.time) / 1000) }
  var creationDate: Date? { nil }

  /// The same state is always the same version, whoever asks and whenever: size and time are all a phone tells of a file.
  var itemVersion: NSFileProviderItemVersion {
    let content = row.folder ? "folder" : "\(row.size):\(row.time)"
    // Names can be longer than a version may be.
    var h: UInt64 = 0xcbf2_9ce4_8422_2325
    for b in "\(row.parent)/\(row.name)/\(row.time)/\(row.size)".utf8 { h = (h ^ UInt64(b)) &* 0x100_0000_01b3 }
    return .init(contentVersion: Data(content.utf8), metadataVersion: withUnsafeBytes(of: h.littleEndian) { Data($0) })
  }

  /// Nothing comes here before it is opened, and what changed on the phone is not fetched anew by itself.
  var contentPolicy: NSFileProviderContentPolicy { row.id == Store.root ? .downloadLazilyAndEvictOnRemoteUpdate : .inherited }

  /// Our logo on the phone's own folder (Info.plist, NSFileProviderDecorations).
  var decorations: [NSFileProviderItemDecorationIdentifier]? {
    row.id == Store.root ? [.init((Bundle.main.bundleIdentifier ?? "") + ".logo")] : nil
  }
}

extension Store.Row {
  var entry: Entry { Entry(name: name, folder: folder, size: size, time: time) }
}
