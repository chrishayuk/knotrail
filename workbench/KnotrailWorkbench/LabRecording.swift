import Foundation

/// A read-only projection supplied by a consumer. All judgements and explanations
/// come from the producer. Workbench compares flags for the same case over time.
struct LabRecording: Decodable {
  struct Revision: Decodable, Identifiable {
    let id, evidence: String
  }

  struct Capability: Decodable, Identifiable {
    let id, observation: String
    let held: [Bool]
    let decisions: [String]?

    var changed: Bool { held.contains(true) && held.contains(false) }

    func event(at i: Int) -> String {
      if i == 0 { return held[i] ? "Present" : "Absent" }
      if held[i - 1] { return held[i] ? "Retained" : "Lost" }
      if !held[i] { return held[..<i].contains(true) ? "Still lost" : "Absent" }
      return held[..<i].contains(true) ? "Recovered" : "Acquired"
    }
  }

  struct Panel: Decodable, Identifiable {
    let id, evidence: String
    let capabilities: [Capability]

    func changes(from: Int, to: Int) -> Changes {
      var result = Changes()
      for c in capabilities where c.held[from] != c.held[to] {
        if c.held[to] { result.gains += 1 } else { result.losses += 1 }
      }
      return result
    }
  }

  /// Independent pairs of observations. No implicit association between
  /// a proposal and an accepted revision, even if their names coincide.
  struct Conflict: Decodable, Identifiable {
    struct Witness: Decodable {
      let observation, before, after: String
    }
    let id, address, evidence: String
    let gain, loss: Witness
  }

  struct History: Decodable, Identifiable {
    let id: String
    let revisions: [Revision]
    let panels: [Panel]
    let conflicts: [Conflict]
  }

  struct Changes: Equatable {
    var gains = 0
    var losses = 0
    var losslessGain: Bool { gains > 0 && losses == 0 }
  }

  struct Summary {
    var steps = Changes()
    var endpoints = Changes()
    var improvedSomewhere = 0
    var losslessAcrossPanels = 0
    var cancelledPairs: Int { steps.gains - endpoints.gains }

    init(_ histories: [History]) {
      for h in histories {
        for p in h.panels {
          let delta = p.changes(from: 0, to: h.revisions.count - 1)
          endpoints.gains += delta.gains
          endpoints.losses += delta.losses
        }
        for i in h.revisions.indices.dropFirst() {
          let deltas = h.panels.map { $0.changes(from: i - 1, to: i) }
          for d in deltas {
            steps.gains += d.gains
            steps.losses += d.losses
          }
          if deltas.contains(where: \.losslessGain) {
            improvedSomewhere += 1
            if deltas.allSatisfy({ $0.losses == 0 }) { losslessAcrossPanels += 1 }
          }
        }
      }
    }
  }

  let version: Int
  let title, source: String
  let histories: [History]

  private static let limit = 16 << 20

  static func load(_ url: URL) throws -> Self {
    let access = url.startAccessingSecurityScopedResource()
    defer { if access { url.stopAccessingSecurityScopedResource() } }
    guard try url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true else {
      throw EngineFailure(reason: "Choose a regular JSON file.")
    }
    let file = try FileHandle(forReadingFrom: url)
    defer { try? file.close() }
    return try read(file.read(upToCount: limit + 1) ?? Data())
  }

  static func read(_ data: Data) throws -> Self {
    func require(_ ok: Bool, _ message: String) throws {
      if !ok { throw EngineFailure(reason: message) }
    }
    func check<T: Identifiable>(_ items: [T], _ kind: String, _ max: Int) throws
    where T.ID == String {
      try require((1...max).contains(items.count), "Expected 1–\(max) \(kind).")
      var ids = Set<String>()
      for item in items {
        let id = item.id
        try require(
          !id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && id.utf8.count <= 128 && ids.insert(id).inserted,
          "Use unique, nonempty IDs of at most 128 bytes for \(kind).")
      }
    }
    try require(data.count <= limit, "Recordings can be at most 16 MiB.")
    let recording = try JSONDecoder().decode(Self.self, from: data)
    try require(recording.version == 1, "Expected Learning Lab format version 1.")
    try check(recording.histories, "histories", 128)
    for h in recording.histories {
      try check(h.revisions, "revisions", 256)
      try require(h.revisions.count >= 2, "Include a baseline and at least one revision.")
      try check(h.panels, "panels", 128)
      if !h.conflicts.isEmpty { try check(h.conflicts, "conflicts", 10000) }
      for c in h.conflicts {
        try require(
          !c.address.isEmpty && !c.evidence.isEmpty, "Missing address or evidence for \(c.id).")
      }
      for p in h.panels {
        try check(p.capabilities, "capabilities", 10000)
        for c in p.capabilities {
          try require(
            c.held.count == h.revisions.count
              && (c.decisions?.count ?? c.held.count) == c.held.count,
            "Expected one result per revision for \(h.id) / \(p.id) / \(c.id).")
        }
      }
    }
    return recording
  }
}
