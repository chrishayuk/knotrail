import AppKit
import SwiftUI

@MainActor
final class Studio: ObservableObject {
  let engine = Engine()
  @Published var graph: GraphView?
  @Published var selection: String?
  @Published var title = "Power grid"
  @Published var commits: [String] = []
  @Published var branch = ""
  @Published var branches: [String] = []
  @Published var active = 0
  @Published var query = "MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id"
  @Published var budget = "4096"
  @Published var results: [String] = []
  @Published var caption = "Open the example to explore ordered connections."
  @Published var failure: String?
  @Published var busy = false
  @Published var filter = ""
  @Published var saved: [String] = UserDefaults.standard.stringArray(forKey: "savedQueries") ?? []

  var selected: GraphNode? { graph?.nodes.first { $0.id == selection } }
  func perform(_ op: String, _ args: [String: String] = [:], title newTitle: String? = nil) {
    guard !busy else { return }
    busy = true
    failure = nil
    results = []
    let request = args.merging(["op": op, "commit": graph?.commit ?? ""]) { _, new in new }
    Task {
      defer { busy = false }
      do {
        let reply = try await engine.send(request)
        let time = "\(reply.micros) µs in Rust"
        if let next = reply.graph, let list = reply.commits, let index = reply.active {
          if let name = newTitle {
            title = name
            filter = ""
            selection = nil
          }
          graph = next
          commits = list
          branch = reply.branch ?? ""
          branches = reply.branches ?? []
          active = index
          if selected == nil { selection = next.nodes.first?.id }
          caption =
            op == "save"
            ? "Saved a new repository  ·  \(time)"
            : "Commit \(index + 1)  ·  \(next.bytes.formatted()) bytes  ·  \(time)"
        } else if reply.commit == graph?.commit, let rows = reply.rows {
          results = rows
          let what = op == "trace" ? "contributions" : op == "changes" ? "changes" : "rows"
          let visits = reply.visits.map { "  ·  \($0) visits" } ?? ""
          caption = "\(rows.count.formatted()) \(what)\(visits)  ·  \(time)"
        } else {
          throw EngineFailure(reason: "Unexpected commit")
        }
      } catch {
        failure = error.localizedDescription
        caption = "Request refused"
      }
    }
  }
  func open() {
    let panel = NSOpenPanel()
    panel.message = "Open a Knotrail repository"
    guard panel.runModal() == .OK, let url = panel.url else { return }
    perform("open", ["path": url.path], title: url.lastPathComponent)
  }
  func save() {
    let panel = NSSavePanel()
    panel.nameFieldStringValue = "graph.db"
    panel.message = "Save everything to a new repository. An existing file cannot be overwritten."
    guard panel.runModal() == .OK, let url = panel.url else { return }
    perform("save", ["path": url.path])
  }
  func execute() { perform("query", ["text": query, "visits": budget]) }
  func remember() {
    guard !query.isEmpty, query.utf8.count <= 4096 else { return }
    saved.removeAll { $0 == query }
    saved.insert(query, at: 0)
    saved = Array(saved.prefix(20))
    UserDefaults.standard.set(saved, forKey: "savedQueries")
  }
}
