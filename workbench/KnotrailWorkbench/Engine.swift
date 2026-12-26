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

private struct LiveRequest: Encodable {
  var op = "live"
  let arguments: [String]
}
private struct Refusal: Decodable { let error: String? }

// All bridge calls and handle ownership are confined to one actor.
actor Engine {
  private let handle = kt_new()
  deinit { kt_drop(handle) }

  func send(_ fields: [String: String]) throws -> Reply {
    try JSONDecoder().decode(Reply.self, from: call(fields))
  }

  /// Run one `knotrail live` command on a graph on disk.
  func live<Answer: Decodable & Sendable>(_ arguments: [String]) throws -> Answer {
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    return try decoder.decode(Answer.self, from: call(LiveRequest(arguments: arguments)))
  }

  private func call(_ request: some Encodable) throws -> Data {
    let request = String(decoding: try JSONEncoder().encode(request), as: UTF8.self)
    guard let text = request.withCString({ kt_request(handle, $0) }) else {
      throw EngineFailure(reason: "No response from Knotrail")
    }
    defer { kt_free(text) }
    let reply = Data(String(cString: text).utf8)
    if let reason = try JSONDecoder().decode(Refusal.self, from: reply).error {
      throw EngineFailure(reason: reason)
    }
    return reply
  }
}
