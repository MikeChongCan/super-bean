// swift-tools-version: 6.0
import Foundation
import PackageDescription

var products: [Product] = [.library(name: "Beancore", targets: ["Beancore"])]
var targets: [Target] = [
    .binaryTarget(name: "BeancoreFFI", path: "Artifacts/BeancoreFFI.xcframework"),
    .target(name: "Beancore", dependencies: ["BeancoreFFI"], linkerSettings: [.linkedLibrary("iconv")]),
    .testTarget(name: "BeancoreTests", dependencies: ["Beancore"]),
]

let packageRoot = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
if FileManager.default.fileExists(atPath: packageRoot.appendingPathComponent("Artifacts/BeancorePythonFFI.xcframework").path) {
    products.append(.library(name: "BeancoreWithPython", targets: ["BeancoreWithPython"]))
    targets += [
        .binaryTarget(name: "BeancorePythonFFI", path: "Artifacts/BeancorePythonFFI.xcframework"),
        .binaryTarget(name: "Python", path: "Artifacts/Python.xcframework"),
        .target(name: "BeancoreWithPython", dependencies: ["BeancorePythonFFI", "Python"],
            linkerSettings: [.linkedLibrary("iconv")]),
    ]
}

let package = Package(
    name: "Beancore",
    platforms: [.iOS(.v16), .macOS(.v13)],
    products: products,
    targets: targets
)
