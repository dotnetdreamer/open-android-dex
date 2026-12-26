// Small pictures of files, made on the phone; and films that begin before all of
// them is here.

import FileProvider
import Foundation
import UniformTypeIdentifiers

extension Files: NSFileProviderThumbnailing {
  private static let drawing: OperationQueue = {
    let q = OperationQueue()
    // As many as a phone makes at once without what a person opens having to wait.
    q.maxConcurrentOperationCount = 4
    q.qualityOfService = .userInitiated
    return q
  }()

  func fetchThumbnails(
    for all: [NSFileProviderItemIdentifier], requestedSize size: CGSize,
    perThumbnailCompletionHandler each: @escaping (NSFileProviderItemIdentifier, Data?, Error?) -> Void, completionHandler: @escaping (Error?) -> Void
  ) -> Progress {
    let progress = Progress(totalUnitCount: Int64(all.count))
    let px = Int(max(size.width, size.height, 64)), done = DispatchGroup()
    for i in all {
      done.enter()
      Files.drawing.addOperation { [self] in
        defer {
          progress.completedUnitCount += 1
          done.leave()
        }
        if progress.isCancelled { return each(i, nil, CocoaError(.userCancelled)) }
        do {
          guard let n = i.number, let r = try store.item(n), let path = try store.path(n) else { throw NSFileProviderError(.noSuchItem) }
          // Neither a picture nor a film nor a song: the Mac has a better icon for it than the phone.
          guard !r.folder, let t = UTType(filenameExtension: (r.name as NSString).pathExtension), t.conforms(to: .image) || t.conforms(to: .audiovisualContent) else {
            return each(i, nil, nil)
          }
          each(i, try link.now().thumb(path, px: px), nil)
        } catch let e as Refused where e.kind != .gone {
          // One the phone cannot draw either.
          each(i, nil, nil)
        } catch { each(i, nil, Files.asFinder(error)) }
      }
    }
    done.notify(queue: .global()) { completionHandler(nil) }
    return progress
  }
}

extension Files: NSFileProviderPartialContentFetching {
  func fetchPartialContents(
    for i: NSFileProviderItemIdentifier, version: NSFileProviderItemVersion, request: NSFileProviderRequest, minimalRange: NSRange, aligningTo alignment: Int,
    options: NSFileProviderFetchContentsOptions = [],
    completionHandler: @escaping (URL?, NSFileProviderItem?, NSRange, NSFileProviderMaterializationFlags, Error?) -> Void
  ) -> Progress {
    let none = NSRange(location: 0, length: 0)
    let progress = Progress(totalUnitCount: 1)
    return part(progress, i, version, minimalRange, Int64(alignment), first: request.isFileViewerRequest) { r in
      switch r {
      case .success(let (u, item, range)): completionHandler(u, item, range, [], nil)
      case .failure(let e): completionHandler(nil, nil, none, [], e)
      }
    }
  }
}

/// How much of a file is fetched at a time for a program that reads only parts of it, as a player does with a film: what the
/// phone sends in about a second as things are now, so that the film goes on soon. While the program reads straight on it
/// is two seconds' worth and then four, because every piece costs macOS a moment of its own. Copying asks for whole files.
final class Pieces {
  private var pace = Double(1 << 20)
  private var last: [Int64: (end: Int64, seconds: Double)] = [:]
  private let lock = NSLock()

  func next(_ file: Int64, from: Int64) -> Int64 {
    lock.lock()
    defer { lock.unlock() }
    let straight = last[file].map { from <= $0.end && from > $0.end - (1 << 20) } ?? false
    let seconds = straight ? min(last[file]!.seconds * 2, 4) : 1
    if last.count > 50 { last = [:] }
    last[file] = (from, seconds)
    return min(max(Int64(pace * seconds), 1 << 20), 64 << 20)
  }

  func came(_ file: Int64, _ part: Range<Int64>, after seconds: TimeInterval) {
    lock.lock()
    defer { lock.unlock() }
    last[file]?.end = part.upperBound
    // A small one says how long a question takes, not how fast the phone is.
    if part.count >= 1 << 19 { pace = Double(part.count) / max(seconds, 0.01) }
  }
}
