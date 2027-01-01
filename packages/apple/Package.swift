// swift-tools-version: 6.0
import Foundation
import PackageDescription

var products: [Product] = [.library(name: "Superbean", targets: ["Superbean"])]
var targets: [Target] = [
    .binaryTarget(name: "SuperbeanFFI", path: "Artifacts/SuperbeanFFI.xcframework"),
    .target(name: "Superbean", dependencies: ["SuperbeanFFI"], linkerSettings: [.linkedLibrary("iconv")]),
    .testTarget(name: "SuperbeanTests", dependencies: ["Superbean"]),
]

let packageRoot = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
if FileManager.default.fileExists(atPath: packageRoot.appendingPathComponent("Artifacts/SuperbeanPythonFFI.xcframework").path) {
    products.append(.library(name: "SuperbeanWithPython", targets: ["SuperbeanWithPython"]))
    targets += [
        .binaryTarget(name: "SuperbeanPythonFFI", path: "Artifacts/SuperbeanPythonFFI.xcframework"),
        .binaryTarget(name: "Python", path: "Artifacts/Python.xcframework"),
        .target(name: "SuperbeanWithPython", dependencies: ["SuperbeanPythonFFI", "Python"],
            linkerSettings: [.linkedLibrary("iconv")]),
    ]
}

let package = Package(
    name: "Superbean",
    platforms: [.iOS(.v16), .macOS(.v13)],
    products: products,
    targets: targets
)
