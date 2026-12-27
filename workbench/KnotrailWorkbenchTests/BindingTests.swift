import XCTest

@testable import KnotrailWorkbench

final class BindingTests: XCTestCase {
  func testGridLab() async throws {
    let file = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .deletingLastPathComponent().appendingPathComponent("Fixtures/supply.db")
    for (q, ids, budget) in [(GridQuestion.east, ["4"], 2), (.town, ["6"], 3), (.suppliers, ["4", "5"], 3)] {
      let reply = try await q.run(file, budget: budget)
      XCTAssertEqual(reply.rows, ids)
      XCTAssertEqual(reply.visits, budget)
      do {
        _ = try await q.run(file, budget: budget - 1)
        XCTFail("Should refuse a short visit limit")
      } catch {
        XCTAssertEqual(
          error.localizedDescription, "the query needs more than \(budget - 1) visits")
      }
    }
  }

  func testGridRecording() throws {
    let grid = try GridRecording.read()
    XCTAssertEqual(grid.names.count, 6)
    XCTAssertEqual(grid.frames.count, 10)
    for frame in grid.frames {
      XCTAssertEqual(frame.values.count, 6)
      XCTAssertEqual(frame.outcomes.count, 6)
      XCTAssertEqual(frame.edges.filter { $0.role != "KEEPS" }.count, 5)
      XCTAssertTrue(frame.edges.allSatisfy { (1...6).contains($0.owner) && (1...6).contains($0.target) })
    }
    XCTAssertEqual(grid.frames[1].ran, [[0, 6]])
    XCTAssertNil(grid.frames[2].values[5])
    XCTAssertEqual(grid.frames[3].outcomes[4], "new provenance")
    XCTAssertEqual(grid.frames[4].ran, [])
    XCTAssertEqual(grid.frames[5].values[5], 99.9)
    XCTAssertEqual(grid.frames.first?.commit, grid.frames.last?.commit)
  }

  func testShopRecording() throws {
    let frames = try LiveRecording.read(shopRecording).frames
    XCTAssertEqual(frames.count, 8)
    let find = { (frame: Int, name: String) in
      try XCTUnwrap(frames[frame].operations.first { $0.name == name })
    }
    for frame in frames {
      for operation in frame.operations {
        XCTAssertNotEqual(operation.value == nil, operation.waitsFor == nil)
        XCTAssertTrue(operation.reads.allSatisfy { frame.operation($0) != nil })
      }
    }
    XCTAssertEqual(try find(1, "payment").waitsFor, ["grace", "edsger"])
    XCTAssertEqual(try find(2, "payment").value, 30)
    XCTAssertNotNil(try find(3, "payment").waitsFor)
    let stock = try (5...7).map { try find($0, "stock") }
    XCTAssertEqual(stock.map(\.value), [3, 7, 12])
    XCTAssertEqual(stock.map(\.reads), [["8"], ["9", "8"], ["8"]])

    // No reader may stand left of what it reads, and no two cards may overlap.
    let points = LiveLayout(frames.map(\.operations)).points
    XCTAssertEqual(points.count, 11)
    for operation in frames.flatMap(\.operations) {
      let own = try XCTUnwrap(points[operation.id])
      for from in operation.reads { XCTAssertLessThan(try XCTUnwrap(points[from]).x, own.x) }
    }
    for (a, p) in points {
      for (b, q) in points where a < b {
        XCTAssertTrue(
          abs(p.x - q.x) >= LiveLayout.card.width || abs(p.y - q.y) >= LiveLayout.card.height,
          "\(a) overlaps \(b)")
      }
    }
  }

  func testAuditRecording() throws {
    let frames = try LiveRecording.read(auditRecording).frames
    XCTAssertEqual(frames.count, 4)
    let values = frames.map { frame in
      Dictionary(uniqueKeysWithValues: frame.operations.map { ($0.name, $0.value) })
    }
    XCTAssertEqual(values[1]["bill"], values[0]["bill"])
    XCTAssertNotEqual(values[1]["audit"], values[0]["audit"])
    XCTAssertEqual(frames[1].ran, ["3", "5"])
    XCTAssertEqual(frames[1].kept, ["4"])
    XCTAssertEqual(frames[1].operation("3")?.reads, ["2", "1"])
    XCTAssertEqual(values[2], values[0])
    XCTAssertTrue(frames[2].ran.isEmpty)
    XCTAssertEqual(LiveLayout(frames.map(\.operations)).points.count, 5)
  }

  func testPublicationOrderAndReplay() async throws {
    let session = Engine()
    let a = try await session.send(["op": "state"])
    let first = try XCTUnwrap(a.graph)
    XCTAssertEqual(first.commit, "bf868066043d5d3aecc2e0987583e9463f8fc5ce7e036be860767fababc7382c")
    XCTAssertEqual(first.nodes.count, 12)
    XCTAssertEqual(first.nodes[3].readBy.count, 3)
    let query = "MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id"
    let request = ["op": "query", "text": query, "commit": first.commit, "visits": "4"]
    var short = request
    short["visits"] = "3"
    do {
      _ = try await session.send(short)
      XCTFail("visits")
    } catch {
      XCTAssertEqual(error.localizedDescription, "the query needs more than 3 visits")
    }
    let r = try await session.send(request)
    XCTAssertEqual(r.rows, ["4", "4", "5"])
    let edit = ["op": "edit", "source": "1", "slot": "1", "target": "5", "commit": first.commit]
    let next = try await session.send(edit)
    let b = try XCTUnwrap(next.graph)
    XCTAssertEqual(b.parents, [first.commit])
    do {
      _ = try await session.send(edit)
      XCTFail("stale")
    } catch { XCTAssertEqual(error.localizedDescription, "another commit is shown now") }
    var revised = request
    revised["commit"] = b.commit
    let s = try await session.send(revised)
    XCTAssertEqual(s.rows, ["4", "5", "5"])
    let changes = try await session.send(["op": "changes", "commit": b.commit, "index": "0"])
    XCTAssertEqual(changes.rows?.count, 1)
    XCTAssertEqual(first.columns, [[0, 1, 2], [3, 4], [5, 6, 7], [8, 9, 10, 11]])
    let saved = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: saved) }
    _ = try await session.send(["op": "save", "commit": b.commit, "path": saved.path])
    let reopened = try await Engine().send(["op": "open", "path": saved.path])
    XCTAssertEqual(reopened.graph?.commit, b.commit)
    _ = try await session.send(["op": "select", "commit": b.commit, "index": "0"])
    let restored = try await session.send(request)
    XCTAssertEqual(restored.rows, r.rows)
    let paths = try await session.send(["op": "trace", "commit": first.commit, "source": "1"])
    XCTAssertEqual(paths.lines?.count, 9)
  }
}
