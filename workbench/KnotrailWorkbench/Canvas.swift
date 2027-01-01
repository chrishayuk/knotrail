import SwiftUI

/// A read-only projection. All positions belong to this view, never to the graph.
struct GraphCanvas: View {
  let graph: GraphView
  @Binding var selection: String?

  var body: some View {
    Diagram(
      nodes: graph.nodes, layout: DiagramLayout(graph.nodes, columns: graph.columns),
      selection: $selection)
  }
}

private struct Rail {
  let from: Int
  let to: Int
  let slot: Int
  let lane: CGFloat
  let parallel: Bool
}

private struct DiagramLayout {
  static let card = CGSize(width: 119, height: 48)
  let points: [CGPoint]
  let extent: CGSize
  let rails: [Rail]

  init(_ nodes: [GraphNode], columns supplied: [[Int]]) {
    // Keep every physical use, even when endpoints and edge properties agree.
    let index = Dictionary(uniqueKeysWithValues: nodes.indices.map { (nodes[$0].id, $0) })
    var pairs: [ClosedRange<Int>: [(Int, Int, Int)]] = [:]
    for i in nodes.indices {
      for (slot, edge) in nodes[i].edges.enumerated() {
        guard let j = index[edge.target] else { continue }
        // Opposite directions also need distinct lanes.
        pairs[min(i, j)...max(i, j), default: []].append((i, j, slot))
      }
    }
    var lines: [Rail] = []
    for group in pairs.values {
      let mid = CGFloat(group.count - 1) / 2
      for (k, use) in group.enumerated() {
        lines.append(
          Rail(
            from: use.0, to: use.1, slot: use.2,
            lane: (CGFloat(k) - mid) / max(1, mid),
            parallel: group.count > 1))
      }
    }
    rails = lines.sorted { ($0.from, $0.slot) < ($1.from, $1.slot) }

    // Rust provides the ordering. A missing or unusable layout simply
    // displays every input node in a compact row-major grid.
    var columns = supplied
    let side = Int(sqrt(Double(max(1, nodes.count))).rounded(.up))
    if columns.isEmpty || columns.flatMap({ $0 }).sorted() != Array(nodes.indices)
      || columns.count > side * 2 || columns.contains(where: { $0.count > side * 2 })
    {
      columns = Array(repeating: [], count: side)
      for i in nodes.indices { columns[i % side].append(i) }
    }
    var positions = Array(repeating: CGPoint.zero, count: nodes.count)
    for (col, ids) in columns.enumerated() {
      for (row, i) in ids.enumerated() {
        let x = CGFloat(col) - CGFloat(columns.count - 1) / 2
        let y = CGFloat(row) - CGFloat(ids.count - 1) / 2
        positions[i] = CGPoint(x: x * 194, y: y * 90)
      }
    }
    points = positions
    let height = columns.map(\.count).max() ?? 1
    extent = CGSize(
      width: CGFloat(max(0, columns.count - 1)) * 194 + Self.card.width,
      height: CGFloat(height - 1) * 90 + Self.card.height
        + (lines.contains { $0.from == $0.to } ? 66 : 0))
  }
}

private struct Camera {
  var zoom: CGFloat = 1
  var offset = CGSize.zero

  func resized(_ factor: CGFloat, around point: CGPoint, in size: CGSize) -> Camera {
    let level = min(24, max(0.5, zoom * factor))
    let ratio = level / zoom
    let x = point.x - size.width / 2
    let y = point.y - size.height / 2
    return Camera(
      zoom: level,
      offset: CGSize(
        width: x + (offset.width - x) * ratio,
        height: y + (offset.height - y) * ratio))
  }
}

private struct Diagram: View {
  let nodes: [GraphNode]
  let layout: DiagramLayout
  @Binding var selection: String?
  @Environment(\.colorScheme) private var scheme
  @State private var camera = Camera()
  @GestureState private var drag = CGSize.zero
  @GestureState private var pinch: MagnifyGesture.Value?
  @FocusState private var hasFocus: Bool

  private var selected: Int? { nodes.firstIndex { $0.id == selection } }
  private var selectionTint: Color {
    scheme == .dark
      ? Color(red: 0.37, green: 0.68, blue: 1)
      : Color(red: 0.08, green: 0.34, blue: 0.76)
  }

  var body: some View {
    GeometryReader { proxy in
      let size = proxy.size
      let fit = min(
        1.2, max(1, size.width - 36) / layout.extent.width,
        max(1, size.height - 32) / layout.extent.height)
      let active = pinch.map { zoomed($0, in: size) } ?? camera
      let scale = fit * active.zoom
      let center = CGPoint(
        x: size.width / 2 + active.offset.width + drag.width,
        y: size.height / 2 + active.offset.height + drag.height)
      let focus = selected
      ZStack(alignment: .center) {
        Canvas { context, viewport in
          grid(&context, size: viewport, center: center)
          context.translateBy(x: center.x, y: center.y)
          context.scaleBy(x: scale, y: scale)
          for line in layout.rails where line.from != focus && line.to != focus {
            draw(line, in: &context, scale: scale, active: false)
          }
          for line in layout.rails where line.from == focus || line.to == focus {
            draw(line, in: &context, scale: scale, active: true)
          }
        }
        .accessibilityHidden(true)
        ForEach(nodes.indices, id: \.self) { i in
          let p = layout.points[i]
          let x = center.x + p.x * scale
          let y = center.y + p.y * scale
          if abs(x - size.width / 2) <= size.width / 2 + 60 * scale,
            abs(y - size.height / 2) <= size.height / 2 + 25 * scale
          {
            node(i, selected: focus == i, scale: scale)
              .position(x: x, y: y)
          }
        }
      }
      .frame(width: size.width, height: size.height)
      .background(Color(nsColor: .controlBackgroundColor))
      .contentShape(Rectangle())
      .clipped()
      .simultaneousGesture(
        DragGesture(minimumDistance: 4)
          .updating($drag) { value, state, _ in state = value.translation }
          .onEnded { value in
            camera.offset.width += value.translation.width
            camera.offset.height += value.translation.height
          }
      )
      .simultaneousGesture(
        MagnifyGesture()
          .updating($pinch) { value, state, _ in state = value }
          .onEnded { camera = zoomed($0, in: size) }
      )
      .focusable()
      .focused($hasFocus)
      .onMoveCommand { direction in
        guard !nodes.isEmpty else { return }
        switch direction {
        case .left, .up: selection = nodes[max(0, (focus ?? nodes.count) - 1)].id
        case .right, .down: selection = nodes[min(nodes.count - 1, (focus ?? -1) + 1)].id
        default: break
        }
      }
      .onChange(of: selection) {
        guard let i = selected else { return }
        let p = layout.points[i]
        if abs(p.x * scale + camera.offset.width) > size.width / 2 - 60 * scale
          || abs(p.y * scale + camera.offset.height) > size.height / 2 - 25 * scale
        {
          centerNode(i, fit: fit)
        }
      }
      .onChange(of: layout.points) { camera = Camera() }
      .overlay(alignment: .bottomTrailing) { controls(size, fit: fit, zoom: active.zoom) }
    }
  }

  private func zoomed(_ value: MagnifyGesture.Value, in size: CGSize) -> Camera {
    let anchor = CGPoint(x: value.startAnchor.x * size.width, y: value.startAnchor.y * size.height)
    return camera.resized(value.magnification, around: anchor, in: size)
  }

  private func centerNode(_ i: Int, fit: CGFloat) {
    let p = layout.points[i]
    let zoom = min(24, max(camera.zoom, 1 / fit))
    let offset = CGSize(width: -p.x * fit * zoom, height: -p.y * fit * zoom)
    camera = Camera(zoom: zoom, offset: offset)
  }

  private func controls(_ size: CGSize, fit: CGFloat, zoom: CGFloat) -> some View {
    let center = CGPoint(x: size.width / 2, y: size.height / 2)
    return HStack(spacing: 11) {
      Button("Zoom out", systemImage: "minus") {
        camera = camera.resized(0.8, around: center, in: size)
      }.disabled(zoom <= 0.5)
      Text("\(Int((zoom * 100).rounded()))%")
        .font(.caption.monospacedDigit()).frame(minWidth: 32)
        .help("Zoom relative to fit")
      Button("Zoom in", systemImage: "plus") {
        camera = camera.resized(1.25, around: center, in: size)
      }.disabled(zoom >= 24)
      Divider().frame(height: 14)
      Button("Center selected node", systemImage: "scope") {
        if let i = selected { centerNode(i, fit: fit) }
      }.disabled(selected == nil)
      Button("Fit graph", systemImage: "arrow.up.left.and.arrow.down.right") {
        camera = Camera()
      }
    }
    .buttonStyle(.borderless)
    .labelStyle(.iconOnly)
    .tint(selectionTint)
    .padding(.horizontal, 12).frame(height: 34)
    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10))
    .overlay(RoundedRectangle(cornerRadius: 10).stroke(.primary.opacity(0.10)))
    .padding(10)
  }

  private func node(_ i: Int, selected: Bool, scale: CGFloat) -> some View {
    let item = nodes[i]
    let shape = RoundedRectangle(cornerRadius: 11)
    let tint = selected ? Color.white : Color.secondary
    return Button {
      hasFocus = true
      selection = item.id
    } label: {
      HStack(spacing: 7) {
        Image(systemName: symbol(item.label))
          .font(.system(size: 13, weight: .medium)).foregroundStyle(tint)
          .frame(width: 25, height: 25)
          .background(tint.opacity(selected ? 0.17 : 0.09), in: RoundedRectangle(cornerRadius: 7))
        VStack(alignment: .leading, spacing: 2) {
          Text(item.label).font(.system(size: 12, weight: .semibold))
          Text("#" + item.id).font(.system(size: 10, design: .monospaced))
            .foregroundStyle(selected ? Color.white.opacity(0.83) : Color.secondary)
        }
        .lineLimit(1).truncationMode(.middle)
        Spacer(minLength: 0)
      }
      .padding(.horizontal, 9)
      .frame(width: DiagramLayout.card.width, height: DiagramLayout.card.height)
      .foregroundStyle(selected ? Color.white : Color.primary)
      .background(
        selected
          ? Color(red: 0.10, green: 0.32, blue: 0.72)
          : Color(nsColor: .windowBackgroundColor), in: shape
      )
      .overlay(
        shape.stroke(
          selected ? selectionTint : Color.primary.opacity(0.17), lineWidth: selected ? 1.5 : 1)
      )
      .shadow(color: selected ? selectionTint.opacity(0.26) : Color.black.opacity(0.08), radius: 4, y: 2)
      .contentShape(shape)
    }
    .buttonStyle(.plain)
    .scaleEffect(scale)
    .accessibilityLabel("\(item.label), node \(item.id)")
    .accessibilityAddTraits(selected ? .isSelected : [])
    .help("\(item.label) #\(item.id) · \(item.summary)")
  }

  private func symbol(_ label: String) -> String {
    switch label {
    case "Generator": return "bolt.fill"
    case "Battery": return "battery.75percent"
    case "Meter": return "gauge.with.dots.needle.50percent"
    case "Relay": return "arrow.triangle.branch"
    case "Switch": return "switch.2"
    default: return "circle.hexagongrid"
    }
  }

  private func grid(_ context: inout GraphicsContext, size: CGSize, center: CGPoint) {
    var dots = Path()
    let step: CGFloat = 20
    for x in stride(from: center.x.truncatingRemainder(dividingBy: step), to: size.width, by: step)
    {
      for y in stride(
        from: center.y.truncatingRemainder(dividingBy: step), to: size.height, by: step)
      {
        dots.addEllipse(in: CGRect(x: x, y: y, width: 1.5, height: 1.5))
      }
    }
    context.fill(dots, with: .color(Color.secondary.opacity(0.22)))
  }

  private func draw(_ line: Rail, in context: inout GraphicsContext, scale: CGFloat, active: Bool) {
    let a = layout.points[line.from]
    let b = layout.points[line.to]
    let start: CGPoint
    let c1: CGPoint
    let c2: CGPoint
    let end: CGPoint
    if line.from == line.to {
      let y = a.y - DiagramLayout.card.height / 2
      let top = y - 32 - line.lane * 11
      let span = 18 + line.lane * 8
      start = CGPoint(x: a.x - span, y: y)
      end = CGPoint(x: a.x + span, y: y - 1)
      c1 = CGPoint(x: start.x - 15, y: top)
      c2 = CGPoint(x: end.x + 15, y: top)
    } else {
      let vertical = a.x == b.x
      let dx: CGFloat = vertical ? 0 : (b.x > a.x ? 1 : -1)
      let dy: CGFloat = vertical ? (b.y > a.y ? 1 : -1) : 0
      let half = vertical ? DiagramLayout.card.height / 2 : DiagramLayout.card.width / 2
      let x = vertical ? line.lane * 36 : 0
      let y = vertical ? 0 : line.lane * 19
      start = CGPoint(x: a.x + dx * half + x, y: a.y + dy * half + y)
      end = CGPoint(x: b.x - dx * (half + 1) + x, y: b.y - dy * (half + 1) + y)
      let run = abs(vertical ? end.y - start.y : end.x - start.x) / 2
      c1 = CGPoint(x: start.x + dx * run, y: start.y + dy * run)
      c2 = CGPoint(x: end.x - dx * run, y: end.y - dy * run)
    }
    var path = Path()
    path.move(to: start)
    path.addCurve(to: end, control1: c1, control2: c2)
    let color = active ? selectionTint : Color.secondary.opacity(selection == nil ? 0.68 : 0.44)
    context.stroke(path, with: .color(color), lineWidth: active ? 2 : 1.3)
    let angle = atan2(end.y - c2.y, end.x - c2.x)
    var arrow = Path()
    arrow.move(to: end)
    for side: CGFloat in [-0.48, 0.48] {
      arrow.addLine(to: CGPoint(x: end.x - 8 * cos(angle + side), y: end.y - 8 * sin(angle + side)))
    }
    arrow.closeSubpath()
    context.fill(arrow, with: .color(color))

    // Slots always refer to the unfiltered source edge array, including
    // when the selected node is the destination. Do not renumber siblings.
    guard scale >= 0.7, active || line.parallel else { return }
    let mid = CGPoint(
      x: (start.x + 3 * c1.x + 3 * c2.x + end.x) / 8,
      y: (start.y + 3 * c1.y + 3 * c2.y + end.y) / 8)
    let edge = nodes[line.from].edges[line.slot]
    let showRole = scale >= 1.25 && edge.label.count <= 6 && a.x != b.x
    let text = (showRole ? edge.label + " " : "") + "s\(line.slot)"
    let label = context.resolve(
      Text(text).font(.system(size: 10, weight: .medium, design: .monospaced))
        .foregroundColor(active ? selectionTint : Color.secondary))
    let size = label.measure(in: CGSize(width: 200, height: 20))
    let box = CGRect(x: mid.x - size.width / 2 - 4, y: mid.y - 8, width: size.width + 8, height: 16)
    let capsule = Path(roundedRect: box, cornerRadius: 5)
    context.fill(capsule, with: .color(Color(nsColor: .controlBackgroundColor)))
    context.stroke(capsule, with: .color(color.opacity(0.55)), lineWidth: 0.8)
    context.draw(label, at: mid)
  }
}

/// A projection of the producer's two uses of one address. Local IDs keep
/// selection independent of any repository the user may have open.
struct ConflictCanvas: View {
  let address: String
  @Binding var selection: String?

  var body: some View {
    let shared = GraphNode(id: "shared", label: address, origin: "", properties: [], edges: [], readBy: [])
    let uses = ["Gain", "Loss"].map { label in
      let edge = GraphEdge(id: label, owner: label, target: shared.id, label: "reads",
        weight: "1", origin: "", slot: 0, port: 0, properties: [])
      return GraphNode(id: label, label: label, origin: "", properties: [], edges: [edge], readBy: [])
    }
    let nodes = uses + [shared]
    Diagram(nodes: nodes, layout: DiagramLayout(nodes, columns: [[0, 1], [2]]), selection: $selection)
  }
}
