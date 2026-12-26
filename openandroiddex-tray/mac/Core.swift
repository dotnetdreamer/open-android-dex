// The Rust half (oadx.h) as Swift likes it: errors that are thrown, and things
// that are given back by themselves.

import Foundation

func log(_ line: String) { oadx_log(line) }

/// Why the phone did not do it. The numbers are oadx.h's.
struct Refused: Error, CustomStringConvertible {
  enum Kind: Int32 { case notFound = 1, exists, full, denied, changed, failed, notEmpty, gone, stopped, locked, starting, noCard }
  let kind: Kind
  let why: String
  var description: String { why }
}

/// Bytes a call made, given back when they have been copied.
private func taken(_ b: OadxBytes) -> Data {
  defer { oadx_free(b) }
  return b.length == 0 ? Data() : Data(bytes: b.at, count: b.length)
}

/// Runs a call that answers in `out`, and throws what it refused.
private func asked(_ call: (UnsafeMutablePointer<OadxBytes>) -> Int32) throws -> Data {
  let until = Date() + 12
  while true {
    var out = OadxBytes(at: nil, length: 0)
    let how = call(&out)
    let said = taken(out)
    if how == 0 { return said }
    let kind = Refused.Kind(rawValue: how) ?? .failed
    // Android starts a phone's whole storage again when a memory card is taken out in the middle of a copy. All of it is
    // back after some eight seconds: nobody needs to hear of an error.
    if kind == .starting, Date() < until {
      Thread.sleep(forTimeInterval: 1)
      continue
    }
    throw Refused(kind: kind, why: String(decoding: said, as: UTF8.self))
  }
}

/// A file or a folder, as the phone lists it.
struct Entry: Equatable {
  var name: String
  var folder: Bool
  var size: Int64
  /// Last changed, in milliseconds since 1970.
  var time: Int64
}

/// Reads what oadx.h calls entries.
private struct Reader {
  let b: Data
  var at = 0
  init(_ b: Data) { self.b = b }

  mutating func number<T: FixedWidthInteger>(_: T.Type) throws -> T {
    let n = MemoryLayout<T>.size
    guard at + n <= b.count else { throw Refused(kind: .failed, why: "a listing that ends too soon") }
    defer { at += n }
    return b.withUnsafeBytes { T(littleEndian: $0.loadUnaligned(fromByteOffset: at, as: T.self)) }
  }

  mutating func entry() throws -> Entry {
    let folder = try number(UInt8.self) != 0
    let size = try number(UInt64.self), time = try number(Int64.self), n = Int(try number(UInt16.self))
    guard at + n <= b.count else { throw Refused(kind: .failed, why: "a listing that ends too soon") }
    defer { at += n }
    let name = b.withUnsafeBytes { String(decoding: UnsafeRawBufferPointer(rebasing: $0[at..<at + n]), as: UTF8.self) }
    return Entry(name: name, folder: folder, size: Int64(clamping: size), time: time)
  }
}

/// The word that something is not wanted any more.
final class Stop {
  let p = oadx_stop_new()!
  private(set) var said = false
  func now() {
    said = true
    oadx_stop(p)
  }
  deinit { oadx_stop_free(p) }
}

/// A function handed through C.
private final class Told {
  let f: (Int64) -> Void
  init(_ f: @escaping (Int64) -> Void) { self.f = f }
}

private func toldBytes(_ of: UnsafeMutableRawPointer?, _ n: UInt64) {
  Unmanaged<Told>.fromOpaque(of!).takeUnretainedValue().f(Int64(n))
}

/// One phone's files, over adb: its own file server, for as long as this lives.
final class Phone {
  fileprivate let p: OpaquePointer

  /// `dex` is the file server's program (openandroiddex-wmd.dex), on this Mac.
  init(serial: String, dex: String) throws {
    var out = OadxBytes(at: nil, length: 0)
    guard let p = oadx_open(serial, dex, &out) else {
      throw Refused(kind: .gone, why: String(decoding: taken(out), as: UTF8.self))
    }
    self.p = p
  }

  deinit { oadx_close(p) }

  var isGone: Bool { oadx_is_gone(p) }

  func list(_ path: String) throws -> [Entry] {
    var r = Reader(try asked { oadx_list(p, path, $0) })
    let n = try r.number(UInt32.self)
    var all: [Entry] = []
    all.reserveCapacity(Int(n))
    for _ in 0..<n { all.append(try r.entry()) }
    return all
  }

  func stat(_ path: String) throws -> Entry {
    var r = Reader(try asked { oadx_stat(p, path, $0) })
    return try r.entry()
  }

  /// `length` bytes of a file from `from` on, into `fd` at the same place there.
  func get(_ path: String, _ e: Entry, from: Int64 = 0, length: Int64? = nil, into fd: Int32, first: Bool, stop: Stop, came: @escaping (Int64) -> Void) throws {
    let told = Unmanaged.passRetained(Told(came))
    defer { told.release() }
    _ = try asked {
      oadx_get(p, path, UInt64(from), UInt64(length ?? e.size - from), UInt64(e.size), e.time, fd, first, toldBytes, told.toOpaque(), stop.p, $0)
    }
  }

  func put(_ path: String, size: Int64, time: Int64, replace: Bool, from fd: Int32, stop: Stop, went: @escaping (Int64) -> Void) throws -> Entry {
    let told = Unmanaged.passRetained(Told(went))
    defer { told.release() }
    var r = Reader(try asked { oadx_put(p, path, UInt64(size), time, replace, fd, toldBytes, told.toOpaque(), stop.p, $0) })
    return try r.entry()
  }

  func mkdir(_ path: String) throws { _ = try asked { oadx_mkdir(p, path, $0) } }

  func rename(_ from: String, to: String, replace: Bool) throws { _ = try asked { oadx_rename(p, from, to, replace, $0) } }

  /// Into the phone's "Recently deleted": where it is there now.
  func toTrash(_ path: String) throws -> String { String(decoding: try asked { oadx_delete(p, path, false, $0) }, as: UTF8.self) }

  /// For good, and a folder only when nothing is in it.
  func deleteForGood(_ path: String) throws { _ = try asked { oadx_delete(p, path, true, $0) } }

  /// A JPEG, at most `px` on its longer side.
  func thumb(_ path: String, px: Int) throws -> Data { try asked { oadx_thumb(p, path, UInt32(px), $0) } }
}

/// Hears of changes in the folders it is told of.
final class Watch {
  private let p: OpaquePointer
  init?(_ phone: Phone) {
    guard let p = oadx_watch(phone.p) else { return nil }
    self.p = p
  }
  deinit { oadx_watch_free(p) }
  func add(_ path: String) { _ = oadx_watch_add(p, path) }
  /// Waits for the next folder that something changed in.
  func next() throws -> String { String(decoding: try asked { oadx_watch_next(p, $0) }, as: UTF8.self) }
  func stop() { oadx_watch_stop(p) }
}

/// The phones adb has.
final class Phones {
  struct Known: Decodable, Equatable {
    /// Its own serial number: the same over the cable and over Wi-Fi.
    let id: String, serial: String, name: String
    let state: String
    let wifi: Bool, battery: Int?, charging: Bool, free: Int64, total: Int64
    var ready: Bool { state == "ready" }
  }
  struct Now: Decodable, Equatable {
    let search: String, why: String, phones: [Known]
  }

  /// For what else is asked of these phones (bar/Screens.swift).
  private(set) var p: OpaquePointer!
  private let changed: () -> Void

  /// `changed` is called from any thread, whenever the list is another one.
  init(adb: String, remembered: String, changed: @escaping () -> Void) {
    self.changed = changed
    // Never given back: a program here looks for phones for as long as it runs.
    let me = Unmanaged.passRetained(self).toOpaque()
    p = oadx_phones(adb, remembered, { Unmanaged<Phones>.fromOpaque($0!).takeUnretainedValue().changed() }, me)
  }

  func look() { oadx_phones_look(p) }
  /// Reaches for one over Wi-Fi that did not come back by itself.
  func callBack(_ id: String) { oadx_phones_call_back(p, id) }

  var now: Now {
    var out = OadxBytes(at: nil, length: 0)
    oadx_phones_list(p, &out)
    return (try? JSONDecoder().decode(Now.self, from: taken(out))) ?? Now(search: "off", why: "", phones: [])
  }

  func serial(of id: String) -> String? {
    var out = OadxBytes(at: nil, length: 0)
    let there = oadx_serial_of(p, id, &out)
    let s = String(decoding: taken(out), as: UTF8.self)
    return there ? s : nil
  }

  /// The own number of the phone that goes by any of its names: the app may be on its Wi-Fi while the cable is in.
  func id(of name: String) -> String? {
    var out = OadxBytes(at: nil, length: 0)
    let there = oadx_find(p, name, &out)
    let s = String(decoding: taken(out), as: UTF8.self)
    return there ? s : nil
  }

  /// Large files go over its Wi-Fi too, while it is on the cable and adb has both.
  func beside(_ phone: Phone, _ id: String) { oadx_beside(p, phone.p, id) }
}
