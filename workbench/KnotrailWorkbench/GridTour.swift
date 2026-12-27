import SwiftUI

/// Presentation-only replay. The labels, costs, edges and values come from Rust.
struct GridRecording: Decodable {
  struct Line: Decodable, Identifiable {
    let id, owner, target: Int
    let role: String
    let weight: Double
  }
  struct Frame: Decodable {
    let step, commit, label, reason, formula: String
    let tick: Int
    let values: [Double?]
    let ran: [[Int]]
    let outcomes: [String]
    let edges: [Line]
  }
  let names: [String]
  let frames: [Frame]

  static func read() throws -> Self {
    try JSONDecoder().decode(Self.self, from: Data(gridRecording.utf8))
  }
}

struct GridTour: View {
  @Environment(\.dismiss) private var dismiss
  @State private var lab = false
  @State private var position = 0
  @State private var selected = 5
  private let recording = try? GridRecording.read()

  var body: some View {
    VStack(alignment: .leading, spacing: 16) {
      HStack {
        Label("How a grid computes", systemImage: "bolt.fill").font(.title)
        Spacer()
        Text("Recorded Rust example").foregroundStyle(.secondary)
        Button("Done") { dismiss() }.keyboardShortcut(.cancelAction)
      }
      Divider()
      if let data = recording {
        let step = data.frames[position]
        HStack(spacing: 20) {
          VStack(alignment: .leading, spacing: 6) {
            ForEach(data.frames.indices, id: \.self) { index in
              Button {
                withAnimation(.easeInOut(duration: 0.18)) { position = index }
              } label: {
                HStack {
                  Text(String(format: "%02d", index + 1)).monospacedDigit()
                  Text(data.frames[index].label)
                  if ["west","merge"].contains(data.frames[index].step) {
                    Image(systemName: "arrow.triangle.branch").foregroundStyle(.purple)
                  }
                  Spacer()
                  if index == position { Image(systemName: "chevron.right") }
                }
                .padding(8)
                .background(index == position ? Color.blue.opacity(0.16) : Color.clear,
                  in: RoundedRectangle(cornerRadius: 6))
              }.buttonStyle(.plain)
            }
          }.frame(width: 195)
          Divider()
          VStack(alignment: .leading, spacing: 12) {
            HStack {
              Text(step.label).font(.title2.bold())
              Spacer()
              Text("Tick \(step.tick)  ·  \(step.ran.count) runs  ·  \(step.commit.prefix(9))")
                .font(.system(.body, design: .monospaced))
            }
            Text(step.reason).frame(height: 54, alignment: .topLeading)
            diagram(data, step)
            Text("Supply flows left to right. Three delayed self-reads are hidden.")
              .font(.caption).foregroundStyle(.secondary)
            Text(data.names[selected] + " · " + step.outcomes[selected]).font(.headline)
            Text(inputs(data, step)).font(.callout).foregroundStyle(.secondary)
            Text(step.values[5] == nil ? step.formula : step.formula + "   →   " + value(step.values[5]))
              .font(.system(.title3, design: .monospaced))
            Text(step.ran.isEmpty ? "No operations ran" : step.ran.map {
              "t\($0[0]) " + data.names[$0[1] - 1]
            }.joined(separator: "  ·  ")).font(.caption)
          }.frame(width: 630)
        }
        Divider()
        HStack {
          Button("Query original grid…") { lab = true }
            .popover(isPresented: $lab) { GridLab() }
          Button("Reset") { position = 0; selected = 5 }
          Spacer()
          Button("Back") { position -= 1 }.disabled(position == 0)
          Button("Next") { position += 1 }.disabled(position == data.frames.count - 1)
            .keyboardShortcut(.defaultAction)
        }
      } else {
        Text("The bundled recording could not be read.").foregroundStyle(.red)
      }
    }.padding(24)
  }

  private func inputs(_ data: GridRecording, _ frame: GridRecording.Frame) -> String {
    let terms = frame.edges.filter { $0.owner == selected + 1 }.map { edge in
      if edge.role == "KEEPS" { return "previous " + data.names[selected] }
      let name = data.names[edge.target - 1]
      return name + " × " + String(edge.weight) + (edge.role == "RESERVE" ? " (conditional)" : "")
    }
    return "Declared inputs in order · " + terms.joined(separator: "   ·   ")
  }

  private func value(_ number: Double?) -> String {
    number.map { String(format: "%.1f", $0) } ?? "Pending"
  }

  private func diagram(_ data: GridRecording, _ frame: GridRecording.Frame) -> some View {
    let points = [CGPoint(x: 75, y: 43), CGPoint(x: 75, y: 247), CGPoint(x: 75, y: 145),
                  CGPoint(x: 315, y: 91), CGPoint(x: 315, y: 224), CGPoint(x: 555, y: 145)]
    let active = ["reserve","resume","correct","undo"].contains(frame.step)
    return ZStack(alignment: .topLeading) {
      ForEach(frame.edges.filter { $0.role != "KEEPS" }) { line in
        let a = points[line.target - 1]
        let b = points[line.owner - 1]
        let spare = line.role == "RESERVE"
        let tint: Color = spare && active ? .green : .secondary
        Path { p in p.move(to: a); p.addLine(to: b) }
          .stroke(tint, style: StrokeStyle(lineWidth: 2, dash: spare && !active ? [5, 4] : []))
        Text(spare && !active ? "Standby" : String(line.weight) + " →")
          .font(.caption.monospaced()).padding(3).background(.regularMaterial)
          .position(x: (a.x+b.x)/2, y: (a.y+b.y)/2)
      }
      ForEach(data.names.indices, id: \.self) { i in
        let failed = i == 0 && (frame.step == "fail" || active)
        let state = frame.outcomes[i]
        let tint: Color = failed ? .red : i == 2 && active ? .green : state == "ran" ? .orange : .secondary
        Button { selected = i } label: {
          VStack(spacing: 3) {
            Text(data.names[i]).bold()
            Text(failed && frame.values[i] == nil ? "10 input" : value(frame.values[i])).monospacedDigit()
            Text(failed ? "Low supply" : i == 2 && active ? "Active" : state).font(.caption)
          }.frame(width: 132, height: 72)
            .background(.background, in: RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(tint, lineWidth: 2))
            .overlay(RoundedRectangle(cornerRadius: 11).inset(by: -4)
              .stroke(selected == i ? Color.blue : .clear, lineWidth: 2))
        }.buttonStyle(.plain).position(points[i])
      }
    }.frame(width: 630, height: 290)
  }
}

/// Open a separate Rust engine so exploring the fixture never replaces the user's graph.
enum GridQuestion: String, CaseIterable {
  case east = "One hop"
  case town = "Two hops"
  case suppliers = "Reverse"

  var query: String {
    switch self {
    case .east: return "MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id"
    case .town: return "MATCH (s {id:1})-[:FEEDS*2..2]->(t) RETURN t.id"
    case .suppliers: return "MATCH (s {id:6})<-[:FEEDS]-(t) RETURN t.id"
    }
  }

  func run(_ file: URL, budget: Int) async throws -> Reply {
    let engine = Engine()
    let opened = try await engine.send(["op": "open", "path": file.path])
    guard let commit = opened.graph?.commit else { throw EngineFailure(reason: "Missing graph") }
    return try await engine.send([
      "op": "query", "commit": commit, "text": query, "visits": String(budget)
    ])
  }
}

private struct GridLab: View {
  @State private var question = GridQuestion.town
  @State private var budget = 3
  @State private var output = ""
  @State private var running = false

  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      Text("Query the original grid").font(.title2.bold())
      Text("Live Rust query · North 1, East 4, West 5, Town 6").foregroundStyle(.secondary)
      Picker("Route", selection: $question) {
        ForEach(GridQuestion.allCases, id: \.self) { Text($0.rawValue).tag($0) }
      }.pickerStyle(.segmented)
      Text(question.query).font(.system(.body, design: .monospaced)).textSelection(.enabled)
      Stepper("Visit limit · \(budget)", value: $budget, in: 1...6)
      Text("Predict the endpoint. Then try two hops with a limit of two. Each start and inspected slot costs one visit.")
        .fixedSize(horizontal: false, vertical: true)
      HStack {
        Button("Run query") {
          running = true
          Task {
            defer { running = false }
            guard let file = Bundle.main.url(forResource: "supply", withExtension: "db") else {
              output = "Missing supply.db. Rebuild with workbench/build.sh."
              return
            }
            do {
              let reply = try await question.run(file, budget: budget)
              let ids = (reply.rows ?? []).joined(separator: ", ")
              output = "IDs [\(ids)] · \(reply.visits ?? 0) visits"
            } catch {
              output = "Refused · " + error.localizedDescription
            }
          }
        }.buttonStyle(.borderedProminent)
        Text(output).monospacedDigit()
      }
    }.padding(20).frame(width: 490).disabled(running)
      .onChange(of: question) { output = "" }
      .onChange(of: budget) { output = "" }
  }
}
