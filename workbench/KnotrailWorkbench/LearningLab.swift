import SwiftUI
import UniformTypeIdentifiers

struct LearningLab: View {
  @State private var recording: LabRecording?
  @State private var generation = UUID()
  @State private var importing = false
  @State private var busy = false
  @State private var failure: String?

  var body: some View {
    VStack(spacing: 0) {
      if let failure {
        HStack {
          Label(failure, systemImage: "exclamationmark.triangle").foregroundStyle(.red)
          Spacer()
          Button("Dismiss") { self.failure = nil }
        }.padding()
      }
      if let recording {
        ExperimentView(recording: recording).id(generation)
      } else {
        ContentUnavailableView {
          Label("Learning Lab", systemImage: "flask")
        } description: {
          Text(
            "Import a recording to follow a capability across revisions and inspect conflicting decisions."
          )
        } actions: {
          Button("Import Recording…") { importing = true }.buttonStyle(.borderedProminent)
          Button("Explore Sample") { openSample() }
        }
      }
    }
    .navigationSubtitle("Read-only recording")
    .toolbar {
      if busy { ProgressView().controlSize(.small) }
      Button("Sample", systemImage: "play.circle") { openSample() }
      Button("Import Recording…", systemImage: "square.and.arrow.down") { importing = true }
        .labelStyle(.titleAndIcon)
    }
    .disabled(busy)
    .fileImporter(isPresented: $importing, allowedContentTypes: [.json]) { result in
      do { load(try result.get()) } catch { failure = error.localizedDescription }
    }
  }

  private func openSample() {
    guard let url = Bundle.main.url(forResource: "learning", withExtension: "json") else {
      failure = "The sample is missing. Build the app with workbench/build.sh."
      return
    }
    load(url)
  }

  private func load(_ url: URL) {
    busy = true
    failure = nil
    Task {
      defer { busy = false }
      do {
        let value = try await Task.detached { try LabRecording.load(url) }.value
        generation = UUID()
        recording = value
      } catch {
        failure = error.localizedDescription
      }
    }
  }
}

private struct ExperimentView: View {
  let recording: LabRecording
  let totals: LabRecording.Summary
  @State private var history = 0
  @State private var conflicts = false

  init(recording: LabRecording) {
    self.recording = recording
    totals = .init(recording.histories)
  }

  var body: some View {
    let current = recording.histories[history]
    VStack(alignment: .leading, spacing: 10) {
      HStack {
        Text(recording.title).font(.title2.bold()).lineLimit(1)
        Spacer()
        Picker("History", selection: $history) {
          ForEach(recording.histories.indices, id: \.self) { i in
            Text(recording.histories[i].id).tag(i)
          }
        }.frame(width: 180)
        Picker("Instrument", selection: $conflicts) {
          Text("Capability history").tag(false)
          Text("Interference Explorer").tag(true)
        }.pickerStyle(.segmented).labelsHidden().frame(width: 328)
      }
      Text(recording.source).foregroundStyle(.secondary).lineLimit(2)
        .help(recording.source).textSelection(.enabled)
      HStack(spacing: 24) {
        metric("All histories · steps", "+\(totals.steps.gains)   −\(totals.steps.losses)")
        metric("First to last", "+\(totals.endpoints.gains)   −\(totals.endpoints.losses)")
        metric("Pairs cancelled", "\(totals.cancelledPairs)")
          .help("One gain and one loss of the same capability cancel in the endpoint comparison.")
        metric("Lossless gains on any panel", "\(totals.improvedSomewhere)")
        metric("Of those, lossless across panels", "\(totals.losslessAcrossPanels)")
          .help(
            "A gain on at least one panel and no losses anywhere in that history at the same step.")
      }.frame(maxWidth: .infinity, alignment: .leading)
    }.padding().background(.bar)
    Divider()
    if conflicts {
      InterferenceExplorer(conflicts: current.conflicts).id(current.id)
    } else {
      CapabilityHistory(history: current).id(current.id)
    }
  }

  private func metric(_ label: String, _ value: String) -> some View {
    VStack(alignment: .leading) {
      Text(label).font(.callout).foregroundStyle(.secondary)
      Text(value).font(.title3.monospacedDigit().weight(.medium))
    }
  }
}

private struct CapabilityHistory: View {
  let history: LabRecording.History
  @State private var panel = 0

  var body: some View {
    let current = history.panels[panel]
    VStack(spacing: 0) {
      HStack {
        Picker("Panel", selection: $panel) {
          ForEach(history.panels.indices, id: \.self) { i in
            Text(history.panels[i].id).tag(i)
          }
        }.frame(width: 180)
        Divider().frame(height: 18)
        Text(current.evidence).lineLimit(2).help(current.evidence).textSelection(.enabled)
        Spacer()
      }.padding(12)
      Divider()
      PanelHistory(panel: current, revisions: history.revisions).id(current.id)
    }
  }
}

private struct PanelHistory: View {
  let panel: LabRecording.Panel
  let revisions: [LabRecording.Revision]
  @State private var search = ""
  @State private var changedOnly: Bool
  @State private var selected: String?
  @State private var step = 0

  init(panel: LabRecording.Panel, revisions: [LabRecording.Revision]) {
    self.panel = panel
    self.revisions = revisions
    _changedOnly = State(initialValue: panel.capabilities.contains(where: \.changed))
  }

  var body: some View {
    let cases = panel.capabilities.filter {
      (!changedOnly || $0.changed)
        && (search.isEmpty || $0.id.localizedCaseInsensitiveContains(search))
    }
    let current = cases.first { $0.id == selected } ?? cases.first
    HStack(spacing: 0) {
      VStack(alignment: .leading) {
        TextField("Find capability", text: $search).textFieldStyle(.roundedBorder)
        Toggle("Changed only", isOn: $changedOnly)
        Text("\(cases.count) of \(panel.capabilities.count) capabilities").foregroundStyle(
          .secondary)
        List(cases, selection: Binding(get: { current?.id }, set: { selected = $0 })) { item in
          VStack(alignment: .leading, spacing: 5) {
            Text(item.id).lineLimit(1)
            HStack(spacing: 2) {
              ForEach(item.held.indices.prefix(24), id: \.self) { i in
                Capsule().fill(item.held[i] ? Color.green : .secondary.opacity(0.25))
                  .frame(width: 5, height: item.held[i] ? 12 : 5)
              }
              if item.held.count > 24 { Text("…") }
            }.accessibilityHidden(true)
          }.padding(.vertical, 3)
        }.listStyle(.sidebar)
      }.padding(12).frame(width: 224)
      Divider()
      if let current {
        ScrollView {
          VStack(alignment: .leading, spacing: 12) {
            HStack {
              Text(current.id).font(.title2.bold())
              Spacer()
              Button("Previous", systemImage: "chevron.left") { step -= 1 }.disabled(step == 0)
              Button("Next", systemImage: "chevron.right") { step += 1 }.disabled(
                step + 1 == revisions.count)
            }
            ScrollViewReader { scroll in
              ScrollView(.horizontal) {
                HStack(spacing: 6) {
                  ForEach(revisions.indices, id: \.self) { i in
                    Button {
                      step = i
                    } label: {
                      VStack(spacing: 6) {
                        Text(revisions[i].id).bold().lineLimit(1)
                        Image(
                          systemName: current.held[i] ? "checkmark.circle.fill" : "minus.circle"
                        )
                        .foregroundStyle(
                          current.held[i]
                            ? Color.green : (current.event(at: i) == "Lost" ? .red : .secondary))
                        .accessibilityHidden(true)
                        Text(current.event(at: i)).font(.caption)
                      }.frame(minWidth: 57).padding(7)
                        .background(
                          step == i
                            ? Color.accentColor.opacity(0.16) : Color.secondary.opacity(0.06),
                          in: RoundedRectangle(cornerRadius: 8))
                    }.buttonStyle(.plain).id(i)
                      .accessibilityAddTraits(step == i ? .isSelected : [])
                  }
                }
              }.onChange(of: step) { _, i in scroll.scrollTo(i, anchor: .center) }
            }
            Divider()
            HStack(alignment: .top, spacing: 28) {
              VStack(alignment: .leading, spacing: 8) {
                Text("Observation").font(.headline)
                Text(current.observation).font(.system(.title3, design: .monospaced))
                  .textSelection(.enabled)
              }.frame(maxWidth: .infinity, alignment: .leading)
              VStack(alignment: .leading, spacing: 10) {
                Text("\(revisions[step].id)  ·  \(current.event(at: step))").font(.headline)
                if let decisions = current.decisions {
                  if step > 0 {
                    Text("Previous · " + decisions[step - 1]).foregroundStyle(.secondary)
                  }
                  Text(decisions[step])
                }
                Divider()
                Text("Revision evidence").font(.headline)
                Text(revisions[step].evidence)
                if step > 0 {
                  let change = panel.changes(from: step - 1, to: step)
                  Text("Panel change   +\(change.gains)   −\(change.losses)").monospacedDigit()
                }
              }.frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
            }
          }.padding(18)
        }
      } else {
        ContentUnavailableView.search(text: search)
      }
    }
  }
}
