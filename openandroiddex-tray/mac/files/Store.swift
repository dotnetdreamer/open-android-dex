// What this Mac knows of one phone's files: which number each goes by, and what
// changed since Finder last asked.
//
// Finder knows a file by a number that stays the same when the file is renamed
// or moved; a phone only has paths. So every file that was ever listed has a
// row here, with its folder's number and its name, and a path is put together
// from those. A row that changes gets the next number of `rev`, and "what is
// new since …" is then one question.
//
// It lies in the extension's own folder and holds names only. When it is lost
// nothing else is: Finder is told to look at everything again.

import Foundation
import SQLite3

final class Store {
  struct Row: Equatable {
    var id: Int64
    var parent: Int64
    var name: String
    var folder: Bool
    var size: Int64
    /// Last changed, in milliseconds since 1970.
    var time: Int64
    /// Where it really is, for what lies in the Trash: in the phone's "Recently deleted".
    var place: String?
  }

  /// The phone itself, and the Mac's Trash as far as it holds things of this phone's.
  static let root: Int64 = 1, trash: Int64 = 2

  private var db: OpaquePointer!
  private var ready: [String: OpaquePointer] = [:]
  private let lock = NSRecursiveLock()
  /// Which database this is: Finder's "since" of another one means nothing here.
  private(set) var name = ""

  init(at path: String) throws {
    guard sqlite3_open_v2(path, &db, SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE | SQLITE_OPEN_FULLMUTEX, nil) == SQLITE_OK else { throw wrong("open") }
    sqlite3_busy_timeout(db, 5000)
    // Losing the last second of it to a power cut costs one listing: no need to wait for the disk each time.
    for s in [
      "PRAGMA journal_mode = WAL", "PRAGMA synchronous = OFF",
      """
      CREATE TABLE IF NOT EXISTS item(
        id INTEGER PRIMARY KEY AUTOINCREMENT, parent INTEGER NOT NULL, name TEXT NOT NULL, folder INTEGER NOT NULL,
        size INTEGER NOT NULL, time INTEGER NOT NULL, place TEXT,
        rev INTEGER NOT NULL, gone INTEGER NOT NULL DEFAULT 0, listed INTEGER NOT NULL DEFAULT 0)
      """,
      "CREATE UNIQUE INDEX IF NOT EXISTS by_name ON item(parent, name) WHERE gone = 0",
      "CREATE INDEX IF NOT EXISTS by_rev ON item(rev)",
      "CREATE INDEX IF NOT EXISTS by_use ON item(listed) WHERE listed > 0",
      "CREATE TABLE IF NOT EXISTS about(key TEXT PRIMARY KEY, value)",
      "INSERT OR IGNORE INTO about VALUES('name', '\(UUID().uuidString)')",
      "INSERT OR IGNORE INTO about VALUES('rev', 1)",
      "INSERT OR IGNORE INTO item(id, parent, name, folder, size, time, rev) VALUES(1, 0, '', 1, 0, 0, 0), (2, 0, 'Trash', 1, 0, 0, 0)",
    ] {
      guard sqlite3_exec(db, s, nil, nil, nil) == SQLITE_OK else { throw wrong(String(s.prefix(30))) }
    }
    try rows("SELECT value FROM about WHERE key = 'name'") { name = String(cString: sqlite3_column_text($0, 0)) }
  }

  deinit {
    ready.values.forEach { sqlite3_finalize($0) }
    sqlite3_close(db)
  }

  private func wrong(_ what: String) -> Refused {
    Refused(kind: .failed, why: "the list of files (\(what)): \(db.map { String(cString: sqlite3_errmsg($0)) } ?? "")")
  }

  // ── plain questions ───────────────────────────────────────────────────────

  private static let copied = unsafeBitCast(-1, to: sqlite3_destructor_type.self)

  /// Runs one statement, with its row handed to `each`. A statement is prepared once.
  private func rows(_ sql: String, _ values: [Any?] = [], _ each: (OpaquePointer) throws -> Void = { _ in }) throws {
    let s: OpaquePointer
    if let old = ready[sql] {
      s = old
    } else {
      var new: OpaquePointer?
      guard sqlite3_prepare_v2(db, sql, -1, &new, nil) == SQLITE_OK, let new else { throw wrong(sql) }
      ready[sql] = new
      s = new
    }
    defer {
      sqlite3_reset(s)
      sqlite3_clear_bindings(s)
    }
    for (i, v) in values.enumerated() {
      let at = Int32(i + 1)
      switch v {
      case let n as Int64: sqlite3_bind_int64(s, at, n)
      case let n as Int: sqlite3_bind_int64(s, at, Int64(n))
      case let b as Bool: sqlite3_bind_int64(s, at, b ? 1 : 0)
      case let t as String: sqlite3_bind_text(s, at, t, -1, Store.copied)
      default: sqlite3_bind_null(s, at)
      }
    }
    while true {
      switch sqlite3_step(s) {
      case SQLITE_ROW: try each(s)
      case SQLITE_DONE: return
      default: throw wrong(sql)
      }
    }
  }

  private static let what = "id, parent, name, folder, size, time, place"

  private func row(_ s: OpaquePointer) -> Row {
    Row(
      id: sqlite3_column_int64(s, 0), parent: sqlite3_column_int64(s, 1), name: String(cString: sqlite3_column_text(s, 2)),
      folder: sqlite3_column_int64(s, 3) != 0, size: sqlite3_column_int64(s, 4), time: sqlite3_column_int64(s, 5),
      place: sqlite3_column_text(s, 6).map { String(cString: $0) })
  }

  private func one(_ sql: String, _ values: [Any?]) throws -> Row? {
    var r: Row?
    try rows(sql, values) { r = row($0) }
    return r
  }

  /// All of it, or nothing when it throws.
  private func together<T>(_ work: () throws -> T) throws -> T {
    lock.lock()
    defer { lock.unlock() }
    try rows("BEGIN IMMEDIATE")
    do {
      let r = try work()
      try rows("COMMIT")
      return r
    } catch {
      try? rows("ROLLBACK")
      throw error
    }
  }

  // ── one file ──────────────────────────────────────────────────────────────

  func item(_ id: Int64) throws -> Row? {
    lock.lock()
    defer { lock.unlock() }
    return try one("SELECT \(Store.what) FROM item WHERE id = ? AND gone = 0", [id])
  }

  func child(of parent: Int64, _ name: String) throws -> Row? {
    lock.lock()
    defer { lock.unlock() }
    return try one("SELECT \(Store.what) FROM item WHERE parent = ? AND name = ? AND gone = 0", [parent, name])
  }

  func children(of parent: Int64) throws -> [Row] {
    lock.lock()
    defer { lock.unlock() }
    var all: [Row] = []
    try rows("SELECT \(Store.what) FROM item WHERE parent = ? AND gone = 0", [parent]) { all.append(row($0)) }
    return all
  }

  /// Where it is on the phone.
  func path(_ id: Int64) throws -> String? {
    lock.lock()
    defer { lock.unlock() }
    var names: [String] = []
    var at = id
    // Deeper than any phone's folders go: a row that is its own parent would never end.
    for _ in 0..<200 {
      if at == Store.root { return names.isEmpty ? "/" : "/" + names.reversed().joined(separator: "/") }
      guard let r = try item(at) else { return nil }
      if let place = r.place { return ([place] + names.reversed()).joined(separator: "/") }
      names.append(r.name)
      at = r.parent
    }
    return nil
  }

  /// The number of a folder by its path; nil for one that was never listed.
  func number(of path: String) throws -> Int64? {
    lock.lock()
    defer { lock.unlock() }
    var at = Store.root
    for n in path.split(separator: "/") {
      guard let r = try child(of: at, String(n)) else { return nil }
      at = r.id
    }
    return at
  }

  // ── what this Mac is doing itself ─────────────────────────────────────────
  //
  // The phone is listed while files are on their way to it. A list that was asked for before one of them arrived does
  // not have it, and taken at its word Finder would remove that file again. One that has it before this Mac is done
  // with it would make it a second file of the same name.

  private var doing: [Int64: (names: [String], times: Int)] = [:]

  /// A change this Mac makes in a folder: the phone's lists say nothing about `name` until it is over.
  func own<T>(_ folder: Int64, _ name: String, _ work: () throws -> T) rethrows -> T {
    lock.lock()
    doing[folder, default: ([], 0)].names.append(name)
    lock.unlock()
    defer {
      lock.lock()
      if let at = doing[folder]?.names.firstIndex(of: name) { doing[folder]?.names.remove(at: at) }
      doing[folder]?.times += 1
      lock.unlock()
    }
    return try work()
  }

  /// How many changes this Mac has made in a folder. Asked for before the phone's list is, it tells whether that list is still right.
  func times(_ folder: Int64) -> Int {
    lock.lock()
    defer { lock.unlock() }
    return doing[folder]?.times ?? 0
  }

  // ── what changed ──────────────────────────────────────────────────────────

  private func next() throws -> Int64 {
    try rows("UPDATE about SET value = value + 1 WHERE key = 'rev'")
    return try rev()
  }

  private func rev() throws -> Int64 {
    var n: Int64 = 0
    try rows("SELECT value FROM about WHERE key = 'rev'") { n = sqlite3_column_int64($0, 0) }
    return n
  }

  /// How things stand now, as Finder keeps it.
  func anchor() throws -> String {
    lock.lock()
    defer { lock.unlock() }
    return "\(name):\(try rev())"
  }

  /// What changed since `anchor`: nil when that is not one of this database's.
  func changes(since anchor: String, most: Int) throws -> (new: [Row], gone: [Int64], upTo: String, more: Bool)? {
    lock.lock()
    defer { lock.unlock() }
    let parts = anchor.split(separator: ":")
    guard parts.count == 2, parts[0] == name, let from = Int64(parts[1]) else { return nil }
    var new: [Row] = [], gone: [Int64] = [], last = from, n = 0
    // Whole numbers of `rev` only: all that changed together goes together.
    try rows("SELECT \(Store.what), rev, gone FROM item WHERE rev > ? ORDER BY rev LIMIT ?", [from, most]) { s in
      n += 1
      last = sqlite3_column_int64(s, 7)
      if sqlite3_column_int64(s, 8) != 0 { gone.append(sqlite3_column_int64(s, 0)) } else { new.append(row(s)) }
    }
    // Finder has heard of all up to `from`: what went before that is not needed any more.
    try rows("DELETE FROM item WHERE gone = 1 AND rev <= ?", [from])
    return (new, gone, "\(name):\(n == most ? last : try rev())", n == most)
  }

  /// A folder as the phone lists it now. `heard`: Finder gets this very list, so
  /// what is new in it needs no telling. Its rows, and whether there is anything to tell.
  /// Nil when this Mac changed something there since `asOf` (`times`): then the list is to be asked for again.
  func merge(_ folder: Int64, _ entries: [Entry], asOf: Int?, heard: Bool) throws -> (rows: [Row], news: Bool)? {
    try together { () -> (rows: [Row], news: Bool)? in
      if let asOf, asOf != times(folder) { return nil }
      let own = Set(doing[folder]?.names ?? [])
      var old = Dictionary(try children(of: folder).map { ($0.name, $0) }, uniquingKeysWith: { a, _ in a })
      var now: [Row] = []
      now.reserveCapacity(entries.count)
      var news = false
      for e in entries {
        // Finder hears of this one as the answer to what it is doing.
        if own.contains(e.name) {
          if let r = old.removeValue(forKey: e.name) { now.append(r) }
          continue
        }
        if var r = old.removeValue(forKey: e.name) {
          if r.folder == e.folder {
            if r.size != e.size || r.time != e.time {
              (r.size, r.time) = (e.size, e.time)
              // A number of its own for each: `changes` hands them out in portions.
              try rows("UPDATE item SET size = ?, time = ?, rev = ? WHERE id = ?", [e.size, e.time, try next(), r.id])
              news = true
            }
            now.append(r)
            continue
          }
          // A folder where there was a file: another thing of the same name.
          try end(r.id)
          news = true
        }
        try rows("INSERT INTO item(parent, name, folder, size, time, rev) VALUES(?, ?, ?, ?, ?, ?)", [folder, e.name, e.folder, e.size, e.time, heard ? Int64(0) : try next()])
        now.append(Row(id: sqlite3_last_insert_rowid(db), parent: folder, name: e.name, folder: e.folder, size: e.size, time: e.time, place: nil))
        news = news || !heard
      }
      for r in old.values where !own.contains(r.name) {
        try end(r.id)
        news = true
      }
      try rows("UPDATE item SET listed = ? WHERE id = ?", [Int64(Date().timeIntervalSince1970), folder])
      return (now, news)
    }
  }

  /// One that this Mac made or changed itself: Finder is told of it in the same answer.
  func put(_ parent: Int64, _ e: Entry) throws -> Row {
    try together {
      if var r = try child(of: parent, e.name) {
        if r.folder == e.folder {
          (r.size, r.time) = (e.size, e.time)
          try rows("UPDATE item SET size = ?, time = ? WHERE id = ?", [e.size, e.time, r.id])
          return r
        }
        try end(r.id)
      }
      try rows("INSERT INTO item(parent, name, folder, size, time, rev) VALUES(?, ?, ?, ?, ?, 0)", [parent, e.name, e.folder, e.size, e.time])
      return Row(id: sqlite3_last_insert_rowid(db), parent: parent, name: e.name, folder: e.folder, size: e.size, time: e.time, place: nil)
    }
  }

  /// Renamed or moved; `place` is where it is when that is the phone's "Recently deleted".
  func move(_ id: Int64, to parent: Int64, _ name: String, place: String? = nil) throws -> Row {
    try together {
      if let other = try child(of: parent, name), other.id != id { try end(other.id) }
      try rows("UPDATE item SET parent = ?, name = ?, place = ? WHERE id = ?", [parent, name, place, id])
      guard let r = try item(id) else { throw Refused(kind: .notFound, why: "it is not listed any more") }
      return r
    }
  }

  /// It is not there any more, nor is what was in it.
  func remove(_ id: Int64) throws { try together { try end(id) } }

  private func end(_ id: Int64) throws {
    let n = try next()
    // The folder itself is told of; what was in it goes with it, for Finder too.
    try rows("UPDATE item SET gone = 1, listed = 0, rev = ? WHERE id = ?", [n, id])
    try rows(
      """
      WITH RECURSIVE under(id) AS (SELECT id FROM item WHERE parent = ?1 AND gone = 0 UNION ALL SELECT item.id FROM item JOIN under ON item.parent = under.id WHERE gone = 0)
      DELETE FROM item WHERE id IN under
      """, [id])
  }

  /// The folders Finder has the contents of: those are kept as the phone has them. First the ones near the top, Download
  /// and DCIM/Camera, where the phone itself puts things; then the last ones opened. So one copy of a folder with a
  /// thousand folders in it does not push the camera's out.
  func opened(most: Int) throws -> [Int64] {
    lock.lock()
    defer { lock.unlock() }
    var all: [Int64] = []
    try rows(
      """
      SELECT i.id FROM item i LEFT JOIN item p ON p.id = i.parent WHERE i.listed > 0 AND i.gone = 0
      ORDER BY (i.id = 1 OR i.parent = 1 OR p.parent = 1) DESC, i.listed DESC LIMIT ?
      """, [most]) { all.append(sqlite3_column_int64($0, 0)) }
    return all
  }

  func nothingIsOpen() throws {
    lock.lock()
    defer { lock.unlock() }
    try rows("UPDATE item SET listed = 0 WHERE listed > 0")
  }

  /// Finder has all of this folder without having asked for it: it was made here.
  func has(_ folder: Int64) throws {
    lock.lock()
    defer { lock.unlock() }
    try rows("UPDATE item SET listed = ? WHERE id = ?", [Int64(Date().timeIntervalSince1970), folder])
  }
}
