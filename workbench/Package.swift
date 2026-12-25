// swift-tools-version: 5.9
import Foundation
import PackageDescription

let library = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
  .deletingLastPathComponent().appendingPathComponent("target/native/release").path
let package = Package(
  name: "KnotrailWorkbench",
  platforms: [.macOS(.v14)],
  targets: [
    .systemLibrary(name: "KnotrailBridge", path: "Interop"),
    .executableTarget(
      name: "KnotrailWorkbench", dependencies: ["KnotrailBridge"],
      path: "KnotrailWorkbench",
      linkerSettings: [
        .unsafeFlags(["-L", library]), .linkedLibrary("knotrail_bridge"),
      ]),
    .testTarget(
      name: "KnotrailWorkbenchTests", dependencies: ["KnotrailWorkbench"],
      path: "KnotrailWorkbenchTests"),
  ])
