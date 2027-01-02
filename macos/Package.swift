// swift-tools-version:5.10
// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import PackageDescription

let package = Package(
    name: "pry",
    platforms: [.macOS(.v14)],
    products: [
        .executable(name: "pry", targets: ["pry"]),
        // VLCKit lives behind this dylib so it is loaded only when a media file opens.
        .library(name: "PryMedia", type: .dynamic, targets: ["PryMedia"]),
    ],
    targets: [
        // Fetched by scripts/fetch-deps.sh, never committed.
        .binaryTarget(name: "VLCKit", path: "Vendor/VLCKit.xcframework"),
        .target(name: "PryShared"),
        .target(name: "PryCore"),
        .target(name: "PryMedia", dependencies: ["PryShared", "VLCKit"]),
        .executableTarget(name: "pry", dependencies: ["PryCore", "PryShared"]),
        .testTarget(name: "PryCoreTests", dependencies: ["PryCore", "PryShared"]),
        .testTarget(name: "PryAppTests", dependencies: ["pry", "PryCore", "PryShared"]),
    ]
)
