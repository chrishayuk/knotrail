import SwiftUI

struct Inspector: View {
  @ObservedObject var m: Studio
  @State private var slot: Int?
  @State private var target = ""
  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 13) {
        Label("Inspector", systemImage: "sidebar.right").font(.headline)
        if let n = m.selected {
          HStack {
            Text(n.label).font(.title2.bold())
            Spacer()
            Text("#" + n.id).monospaced()
          }
          field("Value", n.value)
          field("Origin", n.origin)
          Button {
            m.perform("trace", ["source": n.id])
          } label: {
            Label(
              "Trace two hops", systemImage: "point.topleft.down.to.point.bottomright.curvepath"
            )
            .frame(maxWidth: .infinity)
          }.disabled(m.busy)
          Divider()
          Text("Outgoing · \(n.edges.count)").font(.headline)
          ForEach(n.edges.indices, id: \.self) { i in
            let edge = n.edges[i]
            VStack(alignment: .leading, spacing: 5) {
              HStack {
                Text("[\(i)]").foregroundStyle(.secondary).monospaced()
                Text(edge.role).lineLimit(1).bold()
                Spacer()
                Button("→ #" + edge.target) { m.selection = edge.target }.buttonStyle(.link)
              }
              Text("Port \(edge.port)    × \(edge.weight)    Origin \(edge.origin)").font(.caption)
                .foregroundStyle(.secondary)
              if slot == i {
                HStack {
                  TextField("Target ID", text: $target).textFieldStyle(.roundedBorder)
                  Button("Apply") {
                    m.perform("edit", ["source": n.id, "slot": String(i), "target": target])
                    slot = nil
                  }.disabled(m.busy)
                  Button {
                    slot = nil
                  } label: {
                    Image(systemName: "xmark")
                  }
                }
              } else if m.active == m.roots.count - 1 {
                Button("Repoint…") {
                  target = edge.target
                  slot = i
                }.buttonStyle(.link).font(.caption)
              }
            }.padding(9).background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 8))
          }
          Text("Incoming · \(n.incoming.count)").font(.headline)
          ForEach(n.incoming.indices, id: \.self) { i in
            let use = n.incoming[i]
            Button("From #\(use.id)   ·   slot \(use.slot)") { m.selection = use.id }.buttonStyle(
              .link)
          }
        }
        if let g = m.graph {
          Divider()
          Label("Storage", systemImage: "internaldrive").font(.headline)
          field("Profile", "ordered1")
          field("Snapshot", "\(g.bytes.formatted()) B")
          field("Directory", "\(g.directory.formatted()) B")
          field("Forward", "\(g.forward.formatted()) B")
          field("Reverse", "\(g.reverse.formatted()) B")
          field("Records", "\(g.records.formatted()) B")
          Text("Revision root").bold()
          Text(g.root).font(.system(.caption, design: .monospaced)).textSelection(.enabled)
          Text("Parent").bold()
          Text(g.parent).font(.system(.caption, design: .monospaced)).textSelection(.enabled)
        }
      }.padding(16)
    }.background(.bar)
      .onChange(of: m.selection) { slot = nil }
      .onChange(of: m.graph?.root) { slot = nil }
  }
  private func field(_ key: String, _ value: String) -> some View {
    HStack {
      Text(key).foregroundStyle(.secondary)
      Spacer()
      Text(value).monospacedDigit().textSelection(.enabled)
    }
  }
}
