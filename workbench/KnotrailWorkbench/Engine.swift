import Foundation
import KnotrailBridge

struct GraphEdge: Decodable {
  let target, role, weight, origin: String
  let port: UInt32
}
struct Incoming: Decodable {
  let id: String
  let slot: Int
}
struct GraphNode: Decodable, Identifiable {
  let id, label, value, origin: String
  let edges: [GraphEdge]
  let incoming: [Incoming]
}
struct GraphView: Decodable {
  let root, parent: String
  let columns: [[Int]]
  let nodes: [GraphNode]
  let edges, bytes, directory, forward, reverse, records: Int
}
struct Reply: Decodable {
  let graph: GraphView?
  let roots: [String]?
  let root: String?
  let active, visits: Int?
  let results: [String]?
  let error: String?
  let micros: UInt64
}
struct EngineFailure: LocalizedError {
  let reason: String
  var errorDescription: String? { reason }
}

// All bridge calls and handle ownership are confined to one actor.
actor Engine {
  private let handle = kt_new()
  deinit { kt_drop(handle) }

  func send(_ fields: [String: String]) throws -> Reply {
    let data = try JSONEncoder().encode(fields)
    let request = String(decoding: data, as: UTF8.self)
    guard let text = request.withCString({ kt_request(handle, $0) }) else {
      throw EngineFailure(reason: "No response from Knotrail")
    }
    defer { kt_free(text) }
    let reply = try JSONDecoder().decode(Reply.self, from: Data(String(cString: text).utf8))
    if let failure = reply.error { throw EngineFailure(reason: failure) }
    return reply
  }
}
