import SwiftUI

@main struct KnotrailApp: App {
  @StateObject private var model = Studio()
  var body: some Scene {
    Window("Knotrail Workbench", id: "home") {
      Workbench(m: model)
        .frame(minWidth: 1050, minHeight: 680)
        .task { if model.graph == nil { model.perform("state") } }
    }
    .defaultSize(width: 1320, height: 850)
    .commands {
      CommandGroup(after: .newItem) { OpenLiveGraph() }
      CommandMenu("Research") { OpenLab() }
      CommandGroup(replacing: .newItem) {
        Button("Open Repository…") { model.open() }.keyboardShortcut("o")
        Button("Save Repository As…") { model.save() }.keyboardShortcut("s")
      }
      CommandMenu("Graph") {
        Button("Run Query") { model.execute() }.keyboardShortcut(.return, modifiers: .command)
        Button("Save Query") { model.remember() }.keyboardShortcut("d")
        Button("Trace Selected Node") {
          if let id = model.selection { model.perform("trace", ["source": id]) }
        }.keyboardShortcut("t", modifiers: [.command, .shift])
      }
    }
    Window("Live Graph", id: WindowName.live) {
      LiveGraph().frame(minWidth: 980, minHeight: 620)
    }
    .defaultSize(width: 1100, height: 720)
    Window("Learning Lab", id: WindowName.lab) {
      LearningLab().frame(minWidth: 960, minHeight: 650)
    }
    .defaultSize(width: 1140, height: 780)
  }
}

/// Opens the window for graphs that run.
private struct OpenLiveGraph: View {
  @Environment(\.openWindow) private var openWindow
  var body: some View {
    Button { openWindow(id: WindowName.live) } label: {
      Label("Live Graph…", systemImage: "hourglass")
    }.keyboardShortcut("l", modifiers: [.command, .shift])
  }
}
private struct OpenLab: View {
  @Environment(\.openWindow) private var openWindow
  var body: some View {
    Button { openWindow(id: WindowName.lab) } label: {
      Label("Learning Lab", systemImage: "flask")
    }
  }
}
private enum WindowName {
  static let live = "live"
  static let lab = "learning-lab"
}

private let accent = Color.blue

private enum Lesson: String, Identifiable {
  case grid, shop, audit
  var id: Self { self }
}

struct Workbench: View {
  @ObservedObject var m: Studio
  @State private var lesson: Lesson?
  var body: some View {
    NavigationSplitView {
      sidebar.navigationSplitViewColumnWidth(min: 185, ideal: 222, max: 320)
    } detail: {
      HStack(spacing: 0) {
        VStack(spacing: 0) {
          if let g = m.graph {
            GraphCanvas(graph: g, selection: $m.selection)
              .id(g.commit).frame(minHeight: 260)
          } else {
            ContentUnavailableView(
              "No repository", systemImage: "point.3.connected.trianglepath.dotted")
          }
          Divider()
          console
        }
        Divider()
        Inspector(m: m).frame(width: 265)
      }
    }
    .sheet(item: $lesson) { lesson in
      switch lesson {
      case .grid: GridTour()
      case .shop:
        LiveTour(
          title: "Waiting and changing the past", symbol: "hourglass", recording: shopRecording)
      case .audit:
        LiveTour(
          title: "Same answer, different reason", symbol: "checkmark.seal",
          recording: auditRecording)
      }
    }
    .navigationTitle(m.title)
    .navigationSubtitle("Knotrail Workbench")
    .tint(accent)
    .toolbar {
      ToolbarItemGroup(placement: .primaryAction) {
        Menu {
          Button("Open Repository…") { m.open() }
          Button("Load Example") { m.perform("demo", title: "Power grid") }
        } label: {
          Label("Open", systemImage: "folder")
        }
        Button {
          m.save()
        } label: {
          Label("Save Repository As", systemImage: "square.and.arrow.down")
        }
        if let graph = m.graph {
          Text("\(graph.nodes.count) nodes   ·   \(graph.uses) uses").font(.callout)
            .foregroundStyle(.secondary)
          Text(String(graph.commit.prefix(9))).font(.system(.caption, design: .monospaced))
            .textSelection(.enabled)
        }
        if m.busy { ProgressView().controlSize(.small) }
      }
    }
  }
  private var sidebar: some View {
    List {
      Section("Learn") {
        Button { lesson = .grid } label: {
          Label("Grid operations", systemImage: "play.circle")
        }
        Button { lesson = .shop } label: {
          Label("Waiting and changing", systemImage: "hourglass")
        }
        Button { lesson = .audit } label: {
          Label("Same answer, different reason", systemImage: "checkmark.seal")
        }
      }
      Section("Run") { OpenLiveGraph() }
      Section("Research") { OpenLab() }
      Section("Repositories") {
        Button {
          m.perform("demo", title: "Power grid")
        } label: {
          Label("Power grid", systemImage: "bolt.fill")
        }
        Button {
          m.open()
        } label: {
          Label("Open repository…", systemImage: "folder")
        }
      }
      if m.branches.count > 1 {
        Section("Branches") {
          ForEach(m.branches, id: \.self) { name in
            Button {
              m.perform("branch", ["name": name])
            } label: {
              Label(name, systemImage: "arrow.triangle.branch")
                .foregroundStyle(name == m.branch ? accent : .secondary)
            }.help("Show this branch. Edits that are not saved are lost")
          }
        }
      }
      Section("Timeline") {
        ForEach(m.commits.indices, id: \.self) { i in
          HStack {
            Button {
              m.perform("select", ["index": String(i)])
            } label: {
              Label(
                "\(i+1)   " + m.commits[i].prefix(9),
                systemImage: i == m.active ? "checkmark.circle.fill" : "circle"
              )
              .foregroundStyle(i == m.active ? accent : .secondary)
            }
            Spacer()
            if i != m.active {
              Button {
                m.perform("changes", ["index": String(i)])
              } label: {
                Image(systemName: "arrow.left.arrow.right")
              }
              .tint(.purple)
              .help("Compare this commit with the one shown")
            }
          }
        }
      }
      if !m.saved.isEmpty {
        Section("Saved queries") {
          ForEach(m.saved, id: \.self) { query in
            Button {
              m.query = query
            } label: {
              Text(query).lineLimit(1)
            }.help(query)
          }
        }
      }
      Section("Occurrences") {
        TextField("Filter by label or ID", text: $m.filter).textFieldStyle(.roundedBorder)
        ForEach(m.graph?.nodes ?? []) { n in
          if m.filter.isEmpty || n.label.localizedCaseInsensitiveContains(m.filter)
            || n.id == m.filter
          {
            Button {
              m.selection = n.id
            } label: {
              HStack {
                Image(systemName: n.id == m.selection ? "circle.inset.filled" : "circle")
                Text(n.label)
                Spacer()
                Text("#" + n.id).font(.system(.caption, design: .monospaced))
              }.contentShape(Rectangle()).foregroundStyle(n.id == m.selection ? accent : .primary)
            }
          }
        }
      }
    }.listStyle(.sidebar).buttonStyle(.plain)
  }

  private var console: some View {
    VStack(alignment: .leading, spacing: 8) {
      HStack {
        Label("Query", systemImage: "chevron.left.forwardslash.chevron.right").font(.headline)
        Text("Cypher subset").font(.caption).foregroundStyle(.secondary)
        Spacer()
        Text("Visit limit").font(.caption)
        TextField("Limit", text: $m.budget).frame(width: 68).textFieldStyle(.roundedBorder)
        Button {
          m.remember()
        } label: {
          Image(systemName: "bookmark")
        }.help("Save query locally")
        Button {
          m.execute()
        } label: {
          Label("Run", systemImage: "play.fill")
        }.buttonStyle(.borderedProminent).disabled(m.busy)
      }
      TextEditor(text: $m.query).font(.system(.body, design: .monospaced))
        .frame(height: 45).padding(6).background(.background, in: RoundedRectangle(cornerRadius: 6))
      HStack {
        Label(
          m.caption, systemImage: m.failure == nil ? "tablecells" : "exclamationmark.triangle.fill"
        )
        .font(.callout).foregroundStyle(m.failure == nil ? Color.secondary : Color.red)
        Spacer()
        Text("⌘↩ Run").foregroundStyle(.tertiary).font(.caption)
      }
      ScrollView([.horizontal, .vertical]) {
        LazyVStack(alignment: .leading, spacing: 5) {
          if let message = m.failure {
            Text(message).foregroundStyle(.red)
          } else if m.results.isEmpty {
            Text("No result rows").foregroundStyle(.secondary)
          }
          ForEach(m.results.indices, id: \.self) { i in
            HStack(alignment: .top) {
              Text(String(i + 1)).foregroundStyle(.tertiary).frame(width: 34, alignment: .trailing)
              Text(m.results[i]).textSelection(.enabled)
            }
          }
        }.font(.system(.body, design: .monospaced))
      }.frame(maxWidth: .infinity, minHeight: 86, maxHeight: 120, alignment: .topLeading)
    }.padding(14).background(.bar)
  }
}
