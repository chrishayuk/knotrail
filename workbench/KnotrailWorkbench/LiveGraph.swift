import AppKit
import SwiftUI

/// Run a graph that computes, waits and edits itself.
struct LiveGraph: View {
  @StateObject var session = LiveSession()
  @State private var correction = ""
  /// More cards than this are easier to read as a list.
  private static let mostCards = 120

  var body: some View {
    VStack(spacing: 0) {
      if let status = session.status {
        HStack(spacing: 0) {
          VStack(spacing: 0) {
            ticks(status).padding(12)
            Divider()
            operations(status).frame(maxWidth: .infinity, maxHeight: .infinity)
          }
          Divider()
          side(status).frame(width: 270)
        }
        Divider()
        footer
      } else {
        welcome
      }
    }
    .navigationTitle(session.directory?.lastPathComponent ?? "Live graph")
    .toolbar {
      ToolbarItemGroup(placement: .primaryAction) {
        Button("Open…") { choose { await session.open($0) } }
        Button("New Shop…") { create("shop") { await session.demo($0) } }
        Button("New from Plan…") { startFromPlan() }
        if session.isBusy { ProgressView().controlSize(.small) }
      }
    }
    .disabled(session.isBusy)
    .onChange(of: session.selected) { correction = "" }
  }

  private var welcome: some View {
    ContentUnavailableView {
      Label("No live graph", systemImage: "hourglass")
    } description: {
      Text(
        "Create the small shop, or open a directory made with knotrail live. The command line and this window can take turns on the same graph."
      )
      if let failure = session.failure { Text(failure).foregroundStyle(.red) }
    } actions: {
      Button("Create the Shop…") { create("shop") { await session.demo($0) } }
        .buttonStyle(.borderedProminent)
      Button("Open Live Graph…") { choose { await session.open($0) } }
    }
  }

  private func ticks(_ status: LiveStatus) -> some View {
    HStack {
      Button { step(status, -1) } label: { Image(systemName: "chevron.left") }
        .disabled((status.tick ?? 0) == 0).help("Previous tick")
      Text(status.tick.map { "Tick \($0), last is \(status.ticks - 1)" } ?? "Before the first tick")
        .monospacedDigit()
      Button { step(status, 1) } label: { Image(systemName: "chevron.right") }
        .disabled(session.isAtLastTick).help("Next tick")
      Spacer()
      Text("Commit " + status.commit.prefix(9)).font(.system(.callout, design: .monospaced))
        .foregroundStyle(.secondary).textSelection(.enabled)
    }
  }

  @ViewBuilder private func operations(_ status: LiveStatus) -> some View {
    let ran = Set(status.ran?.map(\.id) ?? [])
    let kept = Set(status.keptWithNewProvenance?.map(\.id) ?? [])
    if status.operations.count <= Self.mostCards {
      ScrollView([.horizontal, .vertical]) {
        LiveDiagram(
          layout: session.layout, operations: status.operations.map(\.card),
          declared: session.declared, ran: ran, kept: kept, selected: $session.selected
        ).padding(20)
      }
    } else {
      Table(status.operations, selection: $session.selected) {
        TableColumn("Name", value: \.name)
        TableColumn("Value") { Text($0.value.map { $0.formatted() } ?? "Waiting") }
        TableColumn("This step") {
          Text(ran.contains($0.id) ? "Ran" : kept.contains($0.id) ? "Kept" : "")
        }
      }
    }
  }

  private func side(_ status: LiveStatus) -> some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 18) {
        nextTick(status)
        Divider()
        if let operation = session.operation {
          details(operation, status)
        } else {
          Text("Select an operation to see what it reads, or to change the past.")
            .foregroundStyle(.secondary)
        }
        Divider()
        VStack(alignment: .leading, spacing: 8) {
          Text("Whole graph").font(.headline)
          TextField("Most operations per change", text: $session.most)
          Button("Compare with a Run from Nothing") { Task { await session.check() } }
          Button("Try Another Plan…") {
            choose(files: true) { await session.attempt($0) }
          }.help("Runs it on the observations so far. Saves nothing")
          Button("Follow Another Plan…") {
            choose(files: true) { await session.revise($0) }
          }
          if let tried = session.tried { trial(tried.found, of: tried.plan) }
        }
      }.padding(14).textFieldStyle(.roundedBorder)
    }
  }

  private func trial(_ found: LiveTrial, of plan: URL) -> some View {
    VStack(alignment: .leading, spacing: 6) {
      Text("Tried " + plan.lastPathComponent).font(.subheadline.bold()).padding(.top, 6)
      Label(
        found.verdict,
        systemImage: found.isNoticed == false ? "checkmark.circle" : "exclamationmark.triangle")
      ForEach(found.noticed + found.replaced.filter { $0.firstDifference != nil }) { operation in
        if let first = operation.firstDifference {
          let (before, after) = (Self.show(first.before), Self.show(first.after))
          Text("\(operation.name) at tick \(first.tick): \(before) → \(after)")
        }
      }.font(.callout)
      Button("Follow This Plan") { Task { await session.revise(plan) } }
    }
  }
  private static func show(_ value: Double?) -> String { value.map { $0.formatted() } ?? "waiting" }

  private func nextTick(_ status: LiveStatus) -> some View {
    VStack(alignment: .leading, spacing: 8) {
      Text("Next tick").font(.headline)
      ForEach(status.operations.filter { $0.isInput ?? false }) { input in
        HStack {
          Text(input.name).lineLimit(1)
          Spacer()
          TextField(
            input.value.map { $0.formatted() } ?? "none yet",
            text: Binding(
              get: { session.next[input.name] ?? "" },
              set: { session.next[input.name] = $0 })
          ).frame(width: 90)
        }
      }
      Button("Run Tick \(status.ticks)") { Task { await session.observe() } }
        .buttonStyle(.borderedProminent).keyboardShortcut(.return, modifiers: .command)
    }
  }

  @ViewBuilder private func details(_ operation: LiveStatus.Operation, _ status: LiveStatus)
    -> some View
  {
    VStack(alignment: .leading, spacing: 8) {
      Text(operation.name).font(.headline)
      Text(operation.value.map { "Value \($0.formatted())" } ?? "No value yet")
      let names = operation.reads.compactMap { id in
        status.operations.first { $0.id == id }?.name
      }
      if !names.isEmpty { Text("Reads " + names.joined(separator: ", ")) }
      if let waits = operation.waitsFor {
        Label(
          "Waits for " + waits.map { "\($0.name) at tick \($0.tick)" }.joined(separator: ", "),
          systemImage: "hourglass")
      }
      if let tick = status.tick {
        Text("Change tick \(tick)").font(.subheadline.bold()).padding(.top, 6)
        HStack {
          TextField("Value", text: $correction)
          Button("Correct") { Task { await session.correct(operation.name, to: correction) } }
            .disabled(correction.isEmpty)
        }
        Button("Undo Correction") { Task { await session.correct(operation.name, to: nil) } }
        if operation.isInput ?? false {
          HStack {
            Button("Withdraw") { Task { await session.withdraw(operation.name) } }
            Button("Reinstate") { Task { await session.reinstate(operation.name) } }
          }.help("Whether what was observed at this tick counts")
        }
      }
    }
  }

  private var footer: some View {
    VStack(alignment: .leading, spacing: 4) {
      if let failure = session.failure {
        Label(failure, systemImage: "exclamationmark.triangle.fill").foregroundStyle(.red)
      } else {
        Text(session.note.isEmpty ? "Orange ran in this step. Green was kept." : session.note)
      }
      Text(session.command).font(.system(.callout, design: .monospaced))
        .foregroundStyle(.secondary).textSelection(.enabled).lineLimit(2)
    }.frame(maxWidth: .infinity, alignment: .leading).padding(12).background(.bar)
  }

  private func step(_ status: LiveStatus, _ by: Int) {
    guard let tick = status.tick else { return }
    Task { await session.go(to: tick + by) }
  }
  private func choose(files: Bool = false, then act: @escaping (URL) async -> Void) {
    let panel = NSOpenPanel()
    panel.canChooseDirectories = !files
    panel.canChooseFiles = files
    panel.message = files ? "Choose a plan" : "Choose a directory made with knotrail live"
    guard panel.runModal() == .OK, let url = panel.url else { return }
    Task { await act(url) }
  }
  private func create(_ name: String, then act: @escaping (URL) async -> Void) {
    let panel = NSSavePanel()
    panel.nameFieldStringValue = name
    panel.message = "Name a new directory for the graph"
    guard panel.runModal() == .OK, let url = panel.url else { return }
    Task { await act(url) }
  }
  private func startFromPlan() {
    choose(files: true) { plan in
      let name = plan.deletingPathExtension().lastPathComponent
      create(name) { await session.start($0, plan: plan) }
    }
  }
}
