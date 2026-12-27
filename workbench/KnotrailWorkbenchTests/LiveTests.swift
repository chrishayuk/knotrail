import SwiftUI
import XCTest

@testable import KnotrailWorkbench

final class LiveTests: XCTestCase {
  private var place = URL(fileURLWithPath: "/")
  override func setUpWithError() throws {
    place = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: place, withIntermediateDirectories: false)
  }
  override func tearDownWithError() throws { try FileManager.default.removeItem(at: place) }

  /// The commands of a recording must give here what they gave the CLI.
  private func replay(_ recording: String, start: [String], plans: String = "") async throws {
    let engine = Engine()
    let directory = place.appendingPathComponent("graph").path
    let _: LiveStatus = try await engine.live([start[0], directory] + start.dropFirst())
    for frame in try LiveRecording.read(recording).frames {
      var words = frame.command.split(separator: " ").dropFirst(2).map(String.init)
      words[1] = directory
      words = words.map { $0.hasSuffix(".json") ? plans + $0 : $0 }
      let status: LiveStatus = try await engine.live(words)
      XCTAssertEqual(status.tick, frame.tick, frame.label)
      XCTAssertEqual(status.commit, frame.commit, frame.label)
      XCTAssertEqual(Set(status.ran?.map(\.id) ?? []), frame.ran, frame.label)
      XCTAssertEqual(Set(status.keptWithNewProvenance?.map(\.id) ?? []), frame.kept, frame.label)
      for (now, told) in zip(status.operations.map(\.card), frame.operations) {
        XCTAssertEqual(now.id, told.id)
        XCTAssertEqual(now.value, told.value, frame.label)
        XCTAssertEqual(now.reads, told.reads, frame.label)
        XCTAssertEqual(now.waitsFor, told.waitsFor, frame.label)
      }
    }
  }
  func testShopRunsAsRecorded() async throws { try await replay(shopRecording, start: ["demo"]) }
  func testAuditRunsAsRecorded() async throws {
    let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .deletingLastPathComponent().deletingLastPathComponent()
    let plans = root.appendingPathComponent("cli/plans").path + "/"
    try await replay(auditRecording, start: ["start", plans + "audit.json"], plans: plans)
  }

  @MainActor func testASessionShowsWhatTheEngineAnswers() async throws {
    let session = LiveSession()
    let directory = place.appendingPathComponent("my shop")
    await session.demo(directory)
    XCTAssertNil(session.failure)
    XCTAssertNil(session.status?.tick)
    session.next = ["ada": "1", "delivery": "3", "backup": "4", "price": ""]
    await session.observe()
    XCTAssertEqual(session.next, [:])
    await session.observe()
    XCTAssertEqual(session.status?.tick, 1)
    let value = { (name: String) in session.status?.operations.first { $0.name == name }?.value }
    XCTAssertEqual(value("stock"), 7)
    XCTAssertEqual(session.declared["10"], ["8"])

    // A refusal says why and changes nothing.
    let shown = session.status?.commit
    session.most = "1"
    session.next = ["delivery": "20"]
    await session.observe()
    XCTAssertNotNil(session.failure)
    XCTAssertEqual(session.status?.commit, shown)
    XCTAssertEqual(session.next, ["delivery": "20"])
    session.most = ""

    // Changes apply to the tick that is shown.
    await session.go(to: 0)
    XCTAssertFalse(session.isAtLastTick)
    XCTAssertEqual(value("stock"), 3)
    await session.correct("delivery", to: "12")
    XCTAssertTrue(session.isAtLastTick)
    XCTAssertEqual(value("stock"), 12)
    XCTAssertTrue(session.command.hasPrefix("knotrail live correct '"))
    await session.go(to: 0)
    await session.correct("delivery", to: nil)
    XCTAssertEqual(value("stock"), 7)
    await session.go(to: 0)
    await session.withdraw("ada")
    XCTAssertNil(session.failure)
    XCTAssertNil(value("ada"))
    await session.go(to: 0)
    await session.reinstate("ada")
    XCTAssertEqual(value("ada"), 1)
    await session.check()
    XCTAssertTrue(session.note.hasPrefix("Checked 2 ticks. Every"), session.note)

    // Another process, or another window, continues where this one stopped.
    let other = LiveSession()
    await other.open(directory)
    XCTAssertEqual(other.status?.commit, session.status?.commit)
    await other.open(place)
    XCTAssertNotNil(other.failure)
    XCTAssertEqual(other.directory, directory)
  }

  @MainActor func testAPlanIsTriedWithoutFollowingIt() async throws {
    let plans = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .deletingLastPathComponent().deletingLastPathComponent()
      .appendingPathComponent("cli/plans")
    let swapped = plans.appendingPathComponent("audit-swapped.json")
    let session = LiveSession()
    await session.start(
      place.appendingPathComponent("sales"), plan: plans.appendingPathComponent("audit.json"))
    await session.attempt(swapped)
    XCTAssertNil(session.tried?.found.isNoticed)
    session.next = ["left": "3", "right": "4"]
    await session.observe()
    XCTAssertNil(session.tried)
    let commit = session.status?.commit
    await session.attempt(swapped)
    XCTAssertNil(session.failure)
    let found = try XCTUnwrap(session.tried?.found)
    XCTAssertEqual(found.replaced.map(\.name), ["total"])
    XCTAssertNil(found.replaced.first?.firstDifference)
    XCTAssertEqual(found.noticed.map(\.name), ["audit"])
    XCTAssertEqual(found.noticed.first?.firstDifference?.tick, 0)
    await session.go(to: 0)
    XCTAssertEqual(session.status?.commit, commit)
    XCTAssertNotNil(session.tried)
    await session.revise(swapped)
    XCTAssertNotEqual(session.status?.commit, commit)
    XCTAssertNil(session.tried)
  }

  func testCommandsCanBePasted() {
    XCTAssertEqual(
      LiveSession.command(["observe", "/a b/it's", "price=2.5"]),
      #"knotrail live observe '/a b/it'\''s' price=2.5"#)
  }

  func testALargePlanNeedsMoreRoom() {
    let inputs = (1...30).map {
      LiveOperation(id: String($0), name: "in", reads: [], value: nil, waitsFor: nil)
    }
    let sum = LiveOperation(
      id: "31", name: "sum", reads: inputs.map(\.id), value: nil, waitsFor: nil)
    let layout = LiveLayout([inputs + [sum]])
    XCTAssertGreaterThanOrEqual(layout.size.height, 30 * LiveLayout.card.height)
    XCTAssertEqual(Set(inputs.map { layout.points[$0.id]!.x }).count, 1)
  }
}
