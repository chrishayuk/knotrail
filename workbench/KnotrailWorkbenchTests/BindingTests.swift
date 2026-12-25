import XCTest

@testable import KnotrailWorkbench

final class BindingTests: XCTestCase {
  func testPublicationOrderAndReplay() async throws {
    let session = Engine()
    let a = try await session.send(["op": "state"])
    let first = try XCTUnwrap(a.graph)
    XCTAssertEqual(first.root, "7a39d372347530a61260636f63fe9b30c648cd2ba425171c66274313d4657a77")
    XCTAssertEqual(first.nodes.count, 12)
    XCTAssertEqual(first.nodes[3].incoming.count, 3)
    let query = "MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id"
    let request = ["op": "query", "text": query, "root": first.root, "budget": "4"]
    var short = request
    short["budget"] = "3"
    do {
      _ = try await session.send(short)
      XCTFail("budget")
    } catch { XCTAssertEqual(error.localizedDescription, "Limit") }
    let r = try await session.send(request)
    XCTAssertEqual(r.results, ["4", "4", "5"])
    let edit = ["op": "edit", "source": "1", "slot": "1", "target": "5", "root": first.root]
    let next = try await session.send(edit)
    let b = try XCTUnwrap(next.graph)
    XCTAssertEqual(b.parent, first.root)
    do {
      _ = try await session.send(edit)
      XCTFail("stale")
    } catch { XCTAssertEqual(error.localizedDescription, "Stale selection") }
    var revised = request
    revised["root"] = b.root
    let s = try await session.send(revised)
    XCTAssertEqual(s.results, ["4", "5", "5"])
    let changes = try await session.send(["op": "changes", "root": b.root, "index": "0"])
    XCTAssertEqual(changes.results?.count, 1)
    XCTAssertEqual(first.columns, [[0, 1, 2], [3, 4], [5, 6, 7], [8, 9, 10, 11]])
    let snapshot = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: snapshot) }
    _ = try await session.send(["op": "save", "root": b.root, "path": snapshot.path])
    let reopened = try await Engine().send(["op": "open", "path": snapshot.path])
    XCTAssertEqual(reopened.graph?.root, b.root)
    _ = try await session.send(["op": "select", "root": b.root, "index": "0"])
    let restored = try await session.send(request)
    XCTAssertEqual(restored.results, r.results)
    let paths = try await session.send(["op": "trace", "root": first.root, "source": "1"])
    XCTAssertEqual(paths.visits, 9)
  }
}
