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
          ForEach(n.properties, id: \.name) { field($0.name, $0.value) }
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
                Text(edge.label).lineLimit(1).bold()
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
              } else if m.active == m.commits.count - 1 {
                Button("Repoint…") {
                  target = edge.target
                  slot = i
                }.buttonStyle(.link).font(.caption)
              }
            }.padding(9).background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 8))
          }
          Text("Incoming · \(n.readBy.count)").font(.headline)
          ForEach(n.readBy) { use in
            Button("From #\(use.owner)   ·   slot \(use.slot)") { m.selection = use.owner }.buttonStyle(
              .link)
          }
        }
        if let g = m.graph {
          Divider()
          Label("Storage", systemImage: "internaldrive").font(.headline)
          field("Profile", "ordered2")
          field("Occurrences", g.occurrences.formatted())
          field("Uses", g.uses.formatted())
          field("Objects", g.objects.formatted())
          field("Bytes", g.bytes.formatted())
          Text("Commit").bold()
          Text(g.commit).font(.system(.caption, design: .monospaced)).textSelection(.enabled)
          if !g.parents.isEmpty { Text(g.parents.count == 1 ? "Parent" : "Parents").bold() }
          ForEach(g.parents, id: \.self) {
            Text($0).font(.system(.caption, design: .monospaced)).textSelection(.enabled)
          }
        }
      }.padding(16)
    }.background(.bar)
      .onChange(of: m.selection) { slot = nil }
      .onChange(of: m.graph?.commit) { slot = nil }
  }
  private func field(_ key: String, _ value: String) -> some View {
    HStack {
      Text(key).foregroundStyle(.secondary)
      Spacer()
      Text(value).monospacedDigit().textSelection(.enabled)
    }
  }
}
