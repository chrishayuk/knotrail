import SwiftUI

struct InterferenceExplorer: View {
  let conflicts: [LabRecording.Conflict]
  @State private var search = ""
  @State private var selected: String?

  var body: some View {
    let matches = conflicts.filter {
      search.isEmpty || $0.id.localizedCaseInsensitiveContains(search)
        || $0.address.localizedCaseInsensitiveContains(search)
    }
    let current = matches.first { $0.id == selected } ?? matches.first
    if conflicts.isEmpty {
      ContentUnavailableView(
        "No paired evidence in this history", systemImage: "point.3.connected.trianglepath.dotted")
    } else {
      HStack(spacing: 0) {
        VStack(alignment: .leading) {
          TextField("Find proposal or address", text: $search).textFieldStyle(.roundedBorder)
          Text("\(matches.count) of \(conflicts.count) pairs").foregroundStyle(.secondary)
          List(matches, selection: Binding(get: { current?.id }, set: { selected = $0 })) { pair in
            VStack(alignment: .leading) {
              Text(pair.id)
              Text("Address " + pair.address).font(.callout.monospaced()).foregroundStyle(
                .secondary)
            }.lineLimit(1)
          }.listStyle(.sidebar)
        }.padding(12).frame(width: 224)
        Divider()
        if let current {
          ConflictDetail(pair: current).id(current.id)
        } else {
          ContentUnavailableView.search(text: search)
        }
      }
    }
  }
}

private struct ConflictDetail: View {
  let pair: LabRecording.Conflict
  @State private var focus: String? = "shared"

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 12) {
        Text(pair.id + "  ·  Shared address " + pair.address).font(.title2.bold())
        Text(pair.evidence).textSelection(.enabled)
        ConflictCanvas(address: pair.address, selection: $focus).frame(height: 202)
          .clipShape(RoundedRectangle(cornerRadius: 8))
        HStack(alignment: .top, spacing: 14) {
          witness("Gain", pair.gain, .green)
          witness("Loss", pair.loss, .red)
        }
      }.padding(16)
    }
  }

  private func witness(_ name: String, _ item: LabRecording.Conflict.Witness, _ tint: Color)
    -> some View
  {
    VStack(alignment: .leading, spacing: 8) {
      Label(name, systemImage: name == "Gain" ? "plus.circle.fill" : "minus.circle.fill")
        .font(.headline).foregroundStyle(tint)
      Text(item.observation).font(.system(.body, design: .monospaced))
      Divider()
      Text("Before  ·  " + item.before).foregroundStyle(.secondary)
      Text("After  ·  " + item.after).bold()
    }.textSelection(.enabled).padding(14)
      .frame(maxWidth: .infinity, alignment: .leading)
      .background(tint.opacity(focus == name ? 0.15 : 0.05), in: RoundedRectangle(cornerRadius: 10))
      .overlay(RoundedRectangle(cornerRadius: 10).stroke(focus == name ? tint : Color.clear))
  }
}
