import XCTest

@testable import KnotrailWorkbench

final class LabTests: XCTestCase {
  private let sample = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    .deletingLastPathComponent().appendingPathComponent("Fixtures/learning.json")

  func testSampleAndRewind() throws {
    let recording = try LabRecording.load(sample)
    let history = try XCTUnwrap(recording.histories.first)
    let panel = try XCTUnwrap(history.panels.first)
    let item = panel.capabilities[0]
    XCTAssertEqual(
      [0, 1, 2, 3, 1].map(item.event), ["Absent", "Acquired", "Lost", "Recovered", "Acquired"])
    XCTAssertFalse(panel.capabilities[1].changed)
    XCTAssertEqual(panel.capabilities[1].event(at: 1), "Retained")
    XCTAssertEqual(panel.changes(from: 1, to: 2), .init(losses: 1))
    XCTAssertEqual(history.conflicts[0].loss.after, "Keep right")
    let total = LabRecording.Summary(recording.histories)
    XCTAssertEqual(total.steps, .init(gains: 2, losses: 1))
    XCTAssertEqual(total.endpoints, .init(gains: 1))
    XCTAssertEqual(total.cancelledPairs, 1)
  }

  func testPairedEvaluationCountsOneStepOnce() throws {
    let data = Data(
      """
      {"title":"Test","version":1,"source":"Test","histories":[{
      "id":"A","revisions":[{"id":"0","evidence":"a"},{"id":"1","evidence":"b"},{"id":"2","evidence":"c"}],
      "conflicts":[],"panels":[
      {"id":"A","evidence":"test","capabilities":[{"id":"a","observation":"a","held":[false,true,true]}]},
      {"id":"B","evidence":"test","capabilities":[{"id":"a","observation":"b","held":[true,false,true]}]},
      {"id":"C","evidence":"test","capabilities":[{"id":"a","observation":"c","held":[false,true,true]}]}]}]}
      """.utf8)
    let total = LabRecording.Summary(try LabRecording.read(data).histories)
    XCTAssertEqual(total.improvedSomewhere, 2)
    XCTAssertEqual(total.losslessAcrossPanels, 1)
    XCTAssertEqual(total.cancelledPairs, 1)
  }

  func testRefuseUnalignedOrAmbiguousHistories() throws {
    let original = try String(contentsOf: sample, encoding: .utf8)
    for (from, to) in [
      ("\"version\": 1", "\"version\": 2"), ("Order distinct keys", "Preserve ties"),
      ("R2", "R1"), ("[false, true, false, true]", "[true]"),
      ("\"A2 A1\", \"A1 A2\", ", ""), ("\"compare\"", "\"\""),
    ] {
      let invalid = original.replacingOccurrences(of: from, with: to)
      XCTAssertNotEqual(original, invalid)
      XCTAssertThrowsError(try LabRecording.read(Data(invalid.utf8)))
    }
    XCTAssertThrowsError(try LabRecording.read(Data(count: (16 << 20) + 1)))
  }
}
