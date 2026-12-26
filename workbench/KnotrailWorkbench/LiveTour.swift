import SwiftUI

/// Presentation-only replay. Every value, wait and connection comes from the CLI.
struct LiveRecording: Decodable {
  struct Operation: Decodable, Identifiable {
    let id, name: String
    let reads: [String]
    let value: Double?
    let waitsFor: [String]?
  }
  struct Frame: Decodable {
    let label, command, reason, root: String
    let tick: Int
    let operations: [Operation]
    /// Names of the operations that ran for this step, at any tick.
    let ran: Set<String>
    /// Names of those that were kept although something behind them changed.
    let kept: Set<String>

    private enum Key: CodingKey { case label, command, reason, root, tick, operations, ran, kept }
    private struct Run: Decodable {
      let id: String
      init(from decoder: Decoder) throws {
        var pair = try decoder.unkeyedContainer()
        _ = try pair.decode(Int.self)
        id = try pair.decode(String.self)
      }
    }
    init(from decoder: Decoder) throws {
      let fields = try decoder.container(keyedBy: Key.self)
      label = try fields.decode(String.self, forKey: .label)
      command = try fields.decode(String.self, forKey: .command)
      reason = try fields.decode(String.self, forKey: .reason)
      root = try fields.decode(String.self, forKey: .root)
      tick = try fields.decode(Int.self, forKey: .tick)
      operations = try fields.decode([Operation].self, forKey: .operations)
      ran = Set(try fields.decode([Run].self, forKey: .ran).map(\.id))
      kept = Set(try fields.decode([Run].self, forKey: .kept).map(\.id))
    }
    func operation(_ id: String) -> Operation? { operations.first { $0.id == id } }
  }
  let frames: [Frame]

  static func read(_ recording: String) throws -> Self {
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    return try decoder.decode(Self.self, from: Data(recording.utf8))
  }
}

/// Inputs on the left, then what reads them. Works for any small plan.
struct LiveLayout {
  static let size = CGSize(width: 640, height: 390)
  static let card = CGSize(width: 138, height: 50)
  let points: [String: CGPoint]

  /// Each operation stands one column after the last of those it ever reads.
  init(_ frames: [LiveRecording.Frame]) {
    let operations = frames.first?.operations ?? []
    var reads: [String: Set<String>] = [:]
    for operation in frames.flatMap(\.operations) {
      reads[operation.id, default: []].formUnion(operation.reads)
    }
    var column: [String: Int] = [:]
    for _ in operations {
      for (id, from) in reads {
        column[id] = (from.map { column[$0, default: 0] }.max() ?? -1) + 1
      }
    }
    let last = max(column.values.max() ?? 0, 1)
    var points: [String: CGPoint] = [:]
    for index in 0...last {
      let ids = operations.map(\.id).filter { column[$0] == index }
      for (row, id) in ids.enumerated() {
        let span = Self.size.width - Self.card.width - 8
        points[id] = CGPoint(
          x: Self.card.width / 2 + 4 + span * CGFloat(index) / CGFloat(last),
          y: Self.size.height * (CGFloat(row) + 0.5) / CGFloat(ids.count))
      }
    }
    self.points = points
  }
}

struct LiveTour: View {
  let title, symbol: String
  @Environment(\.dismiss) private var dismiss
  @State private var position = 0
  @State private var selected: String?
  private let recording: LiveRecording?

  init(title: String, symbol: String, recording: String) {
    self.title = title
    self.symbol = symbol
    self.recording = try? LiveRecording.read(recording)
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 16) {
      HStack {
        Label(title, systemImage: symbol).font(.title)
        Spacer()
        Text("Recorded CLI session").foregroundStyle(.secondary)
        Button("Done") { dismiss() }.keyboardShortcut(.cancelAction)
      }
      Divider()
      if let frames = recording?.frames {
        let step = frames[position]
        HStack(alignment: .top, spacing: 20) {
          steps(frames).frame(width: 205)
          Divider()
          VStack(alignment: .leading, spacing: 12) {
            HStack {
              Text(step.label).font(.title2.bold())
              Spacer()
              Text("Tick \(step.tick)  ·  \(step.ran.count) ran  ·  \(step.root.prefix(9))")
                .font(.system(.body, design: .monospaced))
            }
            Text(step.reason).frame(height: 40, alignment: .topLeading)
            diagram(LiveLayout(frames), step)
            Text(explain(step)).font(.callout).frame(height: 20, alignment: .leading)
            Text(step.command).font(.system(.callout, design: .monospaced)).textSelection(.enabled)
              .padding(8).background(.quaternary, in: RoundedRectangle(cornerRadius: 6))
          }.frame(width: LiveLayout.size.width)
        }
        Divider()
        HStack {
          Button("Reset") { position = 0; selected = nil }
          Spacer()
          Button("Back") { position -= 1 }.disabled(position == 0)
          Button("Next") { position += 1 }.disabled(position == frames.count - 1)
            .keyboardShortcut(.defaultAction)
        }
      } else {
        Text("The bundled recording could not be read.").foregroundStyle(.red)
      }
    }.padding(24)
  }

  private func steps(_ frames: [LiveRecording.Frame]) -> some View {
    VStack(alignment: .leading, spacing: 6) {
      ForEach(frames.indices, id: \.self) { index in
        Button {
          withAnimation(.easeInOut(duration: 0.18)) { position = index }
        } label: {
          HStack {
            Text(String(format: "%02d", index + 1)).monospacedDigit()
            Text(frames[index].label)
            Spacer()
          }
          .padding(8).contentShape(Rectangle())
          .background(index == position ? Color.blue.opacity(0.16) : Color.clear,
            in: RoundedRectangle(cornerRadius: 6))
        }.buttonStyle(.plain)
      }
    }
  }

  private func explain(_ step: LiveRecording.Frame) -> String {
    guard let id = selected, let operation = step.operation(id) else {
      return "Select an operation to see what it reads and what it waits for."
    }
    let names = operation.reads.compactMap { step.operation($0)?.name }
    let reads = names.isEmpty ? "is told its value" : "reads " + names.joined(separator: ", ")
    guard let waits = operation.waitsFor else { return "\(operation.name) \(reads)." }
    return "\(operation.name) \(reads). It waits for \(waits.joined(separator: ", "))."
  }

  private func diagram(_ layout: LiveLayout, _ step: LiveRecording.Frame) -> some View {
    let first = recording?.frames.first
    return ZStack(alignment: .topLeading) {
      ForEach(step.operations) { reader in
        let declared = first?.operation(reader.id)?.reads ?? []
        ForEach(reader.reads, id: \.self) { from in
          if let a = layout.points[from], let b = layout.points[reader.id] {
            let isAdded = !declared.contains(from)
            Path { path in
              path.move(to: CGPoint(x: a.x + LiveLayout.card.width / 2, y: a.y))
              path.addLine(to: CGPoint(x: b.x - LiveLayout.card.width / 2, y: b.y))
            }.stroke(isAdded ? Color.purple : Color.secondary, lineWidth: isAdded ? 3 : 1.5)
            if isAdded {
              Text("Added by buyer").font(.caption).padding(3).background(.regularMaterial)
                .position(x: (a.x + b.x) / 2, y: (a.y + b.y) / 2)
            }
          }
        }
      }
      ForEach(step.operations) { operation in
        if let point = layout.points[operation.id] {
          card(operation, step).position(point)
        }
      }
    }.frame(width: LiveLayout.size.width, height: LiveLayout.size.height)
  }

  private func card(_ operation: LiveRecording.Operation, _ step: LiveRecording.Frame) -> some View {
    let didRun = step.ran.contains(operation.id)
    let wasKept = !didRun && step.kept.contains(operation.id)
    let isWaiting = operation.waitsFor != nil
    let state = isWaiting ? "Waiting" : operation.value.map { $0.formatted() } ?? "Not computed"
    return Button { selected = operation.id } label: {
      VStack(spacing: 2) {
        Text(operation.name).bold()
        HStack(spacing: 4) {
          if isWaiting { Image(systemName: "hourglass") }
          Text(state).monospacedDigit()
          if didRun { Text("· ran") }
          if wasKept { Text("· kept") }
        }.font(.caption)
      }
      .frame(width: LiveLayout.card.width, height: LiveLayout.card.height)
      .background(.background, in: RoundedRectangle(cornerRadius: 8))
      .overlay(
        RoundedRectangle(cornerRadius: 8).stroke(
          didRun ? Color.orange : wasKept ? .green : .secondary,
          style: StrokeStyle(lineWidth: 2, dash: isWaiting ? [5, 4] : [])))
      .overlay(
        RoundedRectangle(cornerRadius: 11).inset(by: -4)
          .stroke(selected == operation.id ? Color.blue : .clear, lineWidth: 2))
    }.buttonStyle(.plain)
  }
}
