import SwiftUI

/// Presentation-only replay. Every value, wait and connection comes from the CLI.
struct LiveRecording: Decodable {
  typealias Operation = LiveOperation
  struct Frame: Decodable {
    let label, command, reason, commit: String
    let tick: Int
    let operations: [Operation]
    /// Names of the operations that ran for this step, at any tick.
    let ran: Set<String>
    /// Names of those that were kept although something behind them changed.
    let kept: Set<String>

    private enum Key: CodingKey { case label, command, reason, commit, tick, operations, ran, kept }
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
      commit = try fields.decode(String.self, forKey: .commit)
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
              Text("Tick \(step.tick)  ·  \(step.ran.count) ran  ·  \(step.commit.prefix(9))")
                .font(.system(.body, design: .monospaced))
            }
            Text(step.reason).frame(height: 40, alignment: .topLeading)
            LiveDiagram(
              layout: LiveLayout(frames.map(\.operations)), operations: step.operations,
              declared: Dictionary(
                uniqueKeysWithValues: frames[0].operations.map { ($0.id, $0.reads) }),
              ran: step.ran, kept: step.kept, selected: $selected)
            Text(explain(step)).font(.callout).frame(height: 20, alignment: .leading)
            Text(step.command).font(.system(.callout, design: .monospaced)).textSelection(.enabled)
              .padding(8).background(.quaternary, in: RoundedRectangle(cornerRadius: 6))
          }.frame(width: 640)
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
}
