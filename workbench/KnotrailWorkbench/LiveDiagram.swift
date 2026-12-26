import SwiftUI

/// One operation as a card shows it.
struct LiveOperation: Decodable, Identifiable {
  let id, name: String
  let reads: [String]
  let value: Double?
  /// Names of the places where its waiting starts.
  let waitsFor: [String]?
}

/// Inputs on the left, then what reads them. Works for any small plan.
struct LiveLayout {
  static let card = CGSize(width: 138, height: 50)
  private static let least = CGSize(width: 640, height: 390)
  private static let gap = CGSize(width: 28, height: 10)
  let size: CGSize
  let points: [String: CGPoint]

  /// Each operation stands one column after the last of those it ever reads.
  init(_ steps: [[LiveOperation]]) {
    let operations = steps.first ?? []
    var reads: [String: Set<String>] = [:]
    for operation in steps.joined() {
      reads[operation.id, default: []].formUnion(operation.reads)
    }
    var column: [String: Int] = [:]
    for _ in operations {
      let before = column
      for (id, from) in reads {
        column[id] = (from.map { column[$0, default: 0] }.max() ?? -1) + 1
      }
      if column == before { break }
    }
    let last = max(column.values.max() ?? 0, 1)
    let columns = (0...last).map { index in
      operations.map(\.id).filter { column[$0] == index }
    }
    let tallest = CGFloat(columns.map(\.count).max() ?? 1)
    size = CGSize(
      width: max(Self.least.width, CGFloat(last + 1) * (Self.card.width + Self.gap.width)),
      height: max(Self.least.height, tallest * (Self.card.height + Self.gap.height)))
    var points: [String: CGPoint] = [:]
    let span = size.width - Self.card.width - 8
    for (index, ids) in columns.enumerated() {
      for (row, id) in ids.enumerated() {
        points[id] = CGPoint(
          x: Self.card.width / 2 + 4 + span * CGFloat(index) / CGFloat(last),
          y: size.height * (CGFloat(row) + 0.5) / CGFloat(ids.count))
      }
    }
    self.points = points
  }
}

/// Values, waits and connections of one tick. Draws only what it is given.
struct LiveDiagram: View {
  let layout: LiveLayout
  let operations: [LiveOperation]
  /// What each operation read before the graph edited itself.
  let declared: [String: [String]]
  let ran, kept: Set<String>
  @Binding var selected: String?

  var body: some View {
    ZStack(alignment: .topLeading) {
      ForEach(operations) { reader in
        ForEach(Array(reader.reads.enumerated()), id: \.offset) { _, from in
          if let a = layout.points[from], let b = layout.points[reader.id] {
            connection(a, b, isAdded: !(declared[reader.id]?.contains(from) ?? false))
          }
        }
      }
      ForEach(operations) { operation in
        if let point = layout.points[operation.id] {
          card(operation).position(point)
        }
      }
    }.frame(width: layout.size.width, height: layout.size.height)
  }

  @ViewBuilder private func connection(_ a: CGPoint, _ b: CGPoint, isAdded: Bool) -> some View {
    Path { path in
      path.move(to: CGPoint(x: a.x + LiveLayout.card.width / 2, y: a.y))
      path.addLine(to: CGPoint(x: b.x - LiveLayout.card.width / 2, y: b.y))
    }.stroke(isAdded ? Color.purple : Color.secondary, lineWidth: isAdded ? 3 : 1.5)
    if isAdded {
      Text("Added by the graph").font(.caption).padding(3).background(.regularMaterial)
        .position(x: (a.x + b.x) / 2, y: (a.y + b.y) / 2)
    }
  }

  private func card(_ operation: LiveOperation) -> some View {
    let didRun = ran.contains(operation.id)
    let wasKept = !didRun && kept.contains(operation.id)
    let isWaiting = operation.waitsFor != nil
    let state = isWaiting ? "Waiting" : operation.value.map { $0.formatted() } ?? "Not computed"
    return Button { selected = operation.id } label: {
      VStack(spacing: 2) {
        Text(operation.name).bold().lineLimit(1)
        HStack(spacing: 4) {
          if isWaiting { Image(systemName: "hourglass") }
          Text(state).monospacedDigit().lineLimit(1)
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
