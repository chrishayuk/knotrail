import Foundation
import KnotrailBridge

struct GraphProperty: Decodable {
  let name, type: String
  /// Written out, whatever its type is.
  let value: String

  private enum Key: CodingKey { case name, type, value, pin }
  init(from decoder: Decoder) throws {
    let fields = try decoder.container(keyedBy: Key.self)
    name = try fields.decode(String.self, forKey: .name)
    type = try fields.decode(String.self, forKey: .type)
    if let text = try? fields.decode(String.self, forKey: .value) {
      value = text
    } else if let flag = try? fields.decode(Bool.self, forKey: .value) {
      value = String(flag)
    } else {
      let resource = try fields.nestedContainer(keyedBy: Key.self, forKey: .value)
      value = "resource " + (try resource.decode(String.self, forKey: .pin))
    }
  }
}
struct GraphEdge: Decodable, Identifiable {
  let id, owner, target, label, weight, origin: String
  let slot: Int
  let port: UInt32
  let properties: [GraphProperty]
}
struct GraphNode: Decodable, Identifiable {
  let id, label, origin: String
  let properties: [GraphProperty]
  let edges, readBy: [GraphEdge]
  /// One line for a card or a row.
  var summary: String { describe(properties, origin) }
}
private func describe(_ properties: [GraphProperty], _ origin: String) -> String {
  (properties.map { $0.name + " " + $0.value } + ["origin " + origin]).joined(separator: " · ")
}
struct GraphView: Decodable {
  let commit, state: String
  let parents: [String]
  let columns: [[Int]]
  let nodes: [GraphNode]
  let occurrences, uses, objects, bytes: Int
}
/// What a query returned: a count, IDs or occurrences.
struct QueryResult: Decodable {
  struct Occurrence: Decodable {
    let id, label, origin: String
    let properties: [GraphProperty]
  }
  let rows: [String]

  init(from decoder: Decoder) throws {
    let value = try decoder.singleValueContainer()
    if let count = try? value.decode(Int.self) {
      rows = [String(count)]
    } else if let ids = try? value.decode([String].self) {
      rows = ids
    } else {
      rows = try value.decode([Occurrence].self).map {
        "#\($0.id)  \($0.label) · " + describe($0.properties, $0.origin)
      }
    }
  }
}
struct Reply: Decodable {
  let graph: GraphView?
  let commits, branches: [String]?
  let commit, branch: String?
  let active, visits, reads: Int?
  let result: QueryResult?
  /// Of a trace or a comparison.
  let lines: [String]?
  let error: String?
  let micros: UInt64

  var rows: [String]? { result?.rows ?? lines }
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
    try answer(call(fields))
  }

  /// Run one `knotrail live` command on a graph on disk.
  func live<Answer: Decodable & Sendable>(_ arguments: [String]) throws -> Answer {
    try answer(call(LiveRequest(arguments: arguments)))
  }

  private func answer<Answer: Decodable>(_ reply: Data) throws -> Answer {
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    return try decoder.decode(Answer.self, from: reply)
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
