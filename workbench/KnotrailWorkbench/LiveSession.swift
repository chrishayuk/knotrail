import AppKit
import SwiftUI

/// What `knotrail live` answers.
struct LiveStatus: Decodable, Sendable {
  struct Place: Decodable, Hashable {
    let tick: Int
    let id: String
  }
  struct Wait: Decodable {
    let tick: Int
    let id, name: String
  }
  struct Operation: Decodable, Identifiable {
    let id, name: String
    let reads: [String]
    let value: Double?
    let waitsFor: [Wait]?
    let isInput: Bool?
    var card: LiveOperation {
      LiveOperation(
        id: id, name: name, reads: reads, value: value, waitsFor: waitsFor?.map(\.name))
    }
  }
  /// Nil before the first tick.
  let tick: Int?
  let ticks: Int
  let commit: String
  let operations: [Operation]
  // Only after a change.
  let ran, keptWithNewProvenance: [Place]?
  let spent: LiveSpent?
  let graphsDerived: Int?
}
struct LiveSpent: Decodable {
  struct Work: Decodable { let operations, reads, edits: Int }
  let logical, physical: Work
  let invalidated: Int
}
struct LiveCheck: Decodable, Sendable {
  let ticks: Int
  let mismatches: [LiveStatus.Place]
}

/// What another plan would change, on the observations so far.
struct LiveTrial: Decodable, Sendable {
  struct Difference: Decodable {
    let tick: Int
    // Nil while it waits.
    let before, after: Double?
  }
  struct Operation: Decodable, Identifiable {
    let id, name: String
    let isGone: Bool?
    let firstDifference: Difference?
  }
  let ticks: Int
  /// Nil without a tick to go by.
  let isNoticed: Bool?
  /// What the plan declares differently, and what only notices.
  let replaced, noticed, new: [Operation]

  var verdict: String {
    let ticks = ticks == 1 ? "1 tick" : "\(ticks) ticks"
    return switch isNoticed {
    case nil: "Run a tick first. There is nothing to compare."
    case false?: "Nothing else noticed in \(ticks)."
    case true?: "\(noticed.count) other results differ within \(ticks)."
    }
  }
}

/// Commands to one live graph. Holds no graph state of its own: after each
/// command it shows what the engine answered.
@MainActor
final class LiveSession: ObservableObject {
  private let engine = Engine()
  @Published private(set) var directory: URL?
  @Published private(set) var status: LiveStatus?
  /// What each operation read at the first tick.
  @Published private(set) var declared: [String: [String]] = [:]
  @Published private(set) var layout = LiveLayout([])
  @Published private(set) var command = ""
  @Published private(set) var note = ""
  @Published private(set) var failure: String?
  @Published private(set) var isBusy = false
  /// A plan that was tried and not followed, until the graph changes.
  @Published private(set) var tried: (plan: URL, found: LiveTrial)?
  @Published var selected: String?
  /// Values typed for the next tick, by name.
  @Published var next: [String: String] = [:]
  /// Most operations a change may take, or empty for no bound.
  @Published var most = ""

  var operation: LiveStatus.Operation? { status?.operations.first { $0.id == selected } }
  var isAtLastTick: Bool { status?.tick.map { $0 + 1 == status?.ticks } ?? true }

  func open(_ directory: URL) async { await show(["status", directory.path], in: directory) }
  func demo(_ directory: URL) async { await show(["demo", directory.path], in: directory) }
  func start(_ directory: URL, plan: URL) async {
    await show(["start", directory.path, plan.path], in: directory)
  }
  func go(to tick: Int) async {
    guard let directory else { return }
    await show(["status", directory.path, String(tick)], in: directory)
  }
  func observe() async {
    let values = next.filter { !$0.value.isEmpty }.sorted { $0.key < $1.key }
    await change("observe", values.map { "\($0.key)=\($0.value)" })
    if failure == nil { next = [:] }
  }
  /// `original` takes an earlier correction back.
  func correct(_ name: String, to value: String?) async {
    await changeTick("correct", [name, value ?? "original"])
  }
  func withdraw(_ name: String) async { await changeTick("withdraw", [name]) }
  func reinstate(_ name: String) async { await changeTick("reinstate", [name]) }
  func revise(_ plan: URL) async { await change("revise", [plan.path]) }

  /// Nothing is saved. `revise` with the same plan makes it real.
  func attempt(_ plan: URL) async {
    guard let directory else { return }
    let bound = most.isEmpty ? [] : ["--most", most]
    await run(bound + ["try", directory.path, plan.path]) { (found: LiveTrial) in
      tried = (plan, found)
      note = found.verdict
    }
  }
  func check() async {
    guard let directory else { return }
    await run(["check", directory.path]) { (found: LiveCheck) in
      note =
        found.mismatches.isEmpty
        ? "Checked \(found.ticks) ticks. Every result equals a run from nothing."
        : "\(found.mismatches.count) results differ from a run from nothing."
    }
  }

  private func changeTick(_ verb: String, _ rest: [String]) async {
    guard let tick = status?.tick else { return }
    await change(verb, [String(tick)] + rest)
  }
  private func change(_ verb: String, _ rest: [String]) async {
    guard let directory else { return }
    let bound = most.isEmpty ? [] : ["--most", most]
    await show(bound + [verb, directory.path] + rest, in: directory)
  }
  private func show(_ arguments: [String], in directory: URL) async {
    await run(arguments) { (status: LiveStatus) in
      var first = status
      if status.ticks > 0 {
        first = try await engine.live(["status", directory.path, "0"])
      }
      if directory != self.directory {
        (selected, next, most) = (nil, [:], "")
      }
      // Looking at another tick changes nothing, so a trial still holds.
      if directory != self.directory || status.ran != nil { tried = nil }
      self.directory = directory
      self.status = status
      declared = Dictionary(uniqueKeysWithValues: first.operations.map { ($0.id, $0.reads) })
      layout = LiveLayout([first.operations.map(\.card), status.operations.map(\.card)])
      note = status.spent.map(Self.describe) ?? ""
    }
  }
  /// Nothing shown changes if the engine refuses.
  private func run<Answer: Decodable & Sendable>(
    _ arguments: [String], then show: (Answer) async throws -> Void
  ) async {
    guard !isBusy else { return }
    isBusy = true
    defer { isBusy = false }
    failure = nil
    command = Self.command(arguments)
    do {
      try await show(engine.live(arguments))
    } catch { failure = error.localizedDescription }
  }
  private static func describe(_ spent: LiveSpent) -> String {
    let (logical, physical) = (spent.logical, spent.physical)
    return "Looked at \(logical.operations) operations and ran \(physical.operations)."
      + (physical.edits > 0 ? " The graph made \(physical.edits) edits to itself." : "")
  }
  /// The same command for a terminal.
  nonisolated static func command(_ arguments: [String]) -> String {
    let quoted = arguments.map { argument in
      let isPlain = argument.allSatisfy { $0.isLetter || $0.isNumber || "-_./=".contains($0) }
      return isPlain && !argument.isEmpty
        ? argument : "'" + argument.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }
    return (["knotrail", "live"] + quoted).joined(separator: " ")
  }
}
