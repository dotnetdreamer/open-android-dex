// The phones that are folders in Finder, by way of the small command that may
// make them (phones/main.swift).

import Foundation

final class Folders {
  struct Folder: Decodable {
    let id: String, name: String
    /// The person has clicked Enable in Finder, which macOS asks for once.
    let enabled: Bool
    var away: Bool
    var path: String?
    var kept: String?
  }
  /// What is on its way to one phone ("up"), or from it.
  struct Moving: Decodable, Equatable {
    let id: String, way: String, files: Int, filesDone: Int, bytes: Int64, bytesDone: Int64
  }
  private struct Failed: Decodable { let error: String }

  private(set) var all: [String: Folder] = [:]
  /// What is on its way, by "up" or "down" and the phone. Finder is through with a file long before the phone has it, so the
  /// icon shows what goes to one; what comes from a phone Finder shows itself.
  private(set) var moving: [String: Moving] = [:]
  /// Something is on its way, in either direction, or was until a moment ago.
  private(set) var busy = false
  /// Called on the main thread when one of these is different.
  var changed: () -> Void = {}

  private let command = app.appendingPathComponent("Contents/MacOS/oadx-phones")
  /// One at a time: a phone that goes and comes in the same second must end as "there".
  private let turn = DispatchQueue(label: "folders")

  /// Runs the command. `done` hears on the main thread what it said: its lines, or why it failed.
  private func run(_ args: [String], _ done: @escaping (Result<[Folder], Error>) -> Void) {
    turn.async { [command] in
      let r = Result<[Folder], Error> {
        let p = Process(), out = Pipe()
        (p.executableURL, p.arguments, p.standardOutput, p.standardError) = (command, args, out, FileHandle.nullDevice)
        try p.run()
        let said = out.fileHandleForReading.readDataToEndOfFile()
        p.waitUntilExit()
        let lines = said.split(separator: UInt8(ascii: "\n"))
        if p.terminationStatus != 0 {
          let why = lines.last.flatMap { try? JSONDecoder().decode(Failed.self, from: $0).error } ?? "it ended with \(p.terminationStatus)"
          throw Refused(kind: .failed, why: why)
        }
        return lines.compactMap { try? JSONDecoder().decode(Folder.self, from: $0) }
      }
      if case .failure(let e) = r { log("files: \(args[0]): \(e)") }
      DispatchQueue.main.async { done(r) }
    }
  }

  /// macOS would not say what is in Finder: it does not know this copy of the app. Then there is no folder to wait for or to
  /// take out at Quit, and asking again would take it five seconds each time.
  private var none: Bool { refused && all.isEmpty }
  private var refused = false

  /// What is in Finder already: this program may have ended without tidying up.
  func look(_ then: @escaping () -> Void = {}) {
    run(["list"]) { [self] r in
      switch r {
      case .success(let l): all = Dictionary(l.map { ($0.id, $0) }, uniquingKeysWith: { $1 })
      case .failure: refused = true
      }
      changed()
      then()
    }
  }

  /// The phone's folder, and Finder showing it. `done` hears why not, or the folder.
  func show(_ id: String, _ name: String, open: Bool, _ done: @escaping (Result<Folder, Error>) -> Void) {
    let began = Date()
    run([open ? "show" : "add", id, name]) { [self] r in
      done(r.flatMap { l in
        guard let f = l.last else { return .failure(Refused(kind: .failed, why: "macOS made no folder")) }
        log("files: \(id) is in Finder after \(Int(Date().timeIntervalSince(began) * 1000)) ms\(f.enabled ? "" : ", and waits for the click on Enable")")
        all[id] = f
        changed()
        return .success(f)
      })
    }
  }

  /// Finder is in front again. What changes on a phone is heard by the program that macOS runs for its folder, and macOS
  /// may have ended that one meanwhile to save memory: so it is asked for the news once, at most every five seconds.
  func news() {
    if all.isEmpty || asked.timeIntervalSinceNow > -5 { return }
    asked = Date()
    run(["news"]) { _ in }
  }
  private var asked = Date.distantPast

  func away(_ id: String, _ why: String) {
    all[id]?.away = true
    run(["away", id, why]) { _ in }
  }
  func back(_ id: String) {
    all[id]?.away = false
    run(["back", id]) { _ in }
  }

  /// Out of Finder. `done` hears where files are that had not reached the phone yet.
  func hide(_ id: String, _ done: @escaping ([String]) -> Void = { _ in }) {
    if none { return done([]) }
    run(["hide", id]) { [self] r in
      if id == "all" { all = [:] } else { all[id] = nil }
      changed()
      done((try? r.get())?.compactMap { $0.kept }.filter { !$0.isEmpty } ?? [])
    }
  }

  /// Something is on its way: how much, until it is there. A process of its own, for as long as it takes.
  func follow() {
    heard = Date()
    if busy { return }
    busy = true
    watch("busy") { [self] _ in
      busy = false
      // Something began in the moment that process was ending, which it did not see.
      if heard.timeIntervalSinceNow > -1 { follow() }
    }
  }
  private var heard = Date.distantPast

  /// For Quit: waits until the phones have all that is in their folders now. In the first moments after a copy nothing seems to
  /// be on its way yet, so `busy` is not enough to go by. `done` hears whether everything got there. Answers what ends the
  /// waiting; `done` hears nothing then.
  func settle(_ done: @escaping (Bool) -> Void) -> () -> Void {
    var wanted = true
    if none {
      DispatchQueue.main.async { if wanted { done(true) } }
      return { wanted = false }
    }
    let p = watch("settle") { if wanted { done($0) } }
    return {
      wanted = false
      p.terminate()
    }
  }

  /// Runs one of the two that say how much is on its way, and hears it. `ended` comes on the main thread: whether it went well.
  @discardableResult
  private func watch(_ how: String, _ ended: @escaping (Bool) -> Void) -> Process {
    let p = Process(), out = Pipe()
    (p.executableURL, p.arguments, p.standardOutput, p.standardError) = (command, [how], out, FileHandle.nullDevice)
    var rest = Data()
    out.fileHandleForReading.readabilityHandler = { [weak self] h in
      let new = h.availableData
      if new.isEmpty {
        h.readabilityHandler = nil
        return
      }
      rest.append(new)
      while let end = rest.firstIndex(of: UInt8(ascii: "\n")) {
        let m = try? JSONDecoder().decode(Moving.self, from: rest[rest.startIndex..<end])
        rest.removeSubrange(rest.startIndex...end)
        guard let m else { continue }
        DispatchQueue.main.async {
          if self?.moving["\(m.way) \(m.id)"] == m { return }
          self?.moving["\(m.way) \(m.id)"] = m
          self?.changed()
        }
      }
    }
    watching += 1
    let over = { [self] (well: Bool) in
      watching -= 1
      if watching == 0 { moving = [:] }
      ended(well)
      changed()
    }
    p.terminationHandler = { p in DispatchQueue.main.async { over(p.terminationStatus == 0) } }
    do { try p.run() } catch {
      log("files: how much is on its way is not known: \(error)")
      DispatchQueue.main.async { over(false) }
    }
    return p
  }
  private var watching = 0
}
