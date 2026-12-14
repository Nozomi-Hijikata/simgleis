// swift-tools-version:6.0
import PackageDescription

let package = Package(
    name: "simgleis-native",
    platforms: [.macOS(.v14)],
    products: [
        .library(name: "SimgleisNative", type: .dynamic, targets: ["SimNative"]),
        .executable(name: "simgleis-native", targets: ["Companion"]),
    ],
    targets: [
        .target(name: "SimNativeSupport"),
        .target(name: "SimNative", dependencies: ["SimNativeSupport"]),
        .executableTarget(name: "Companion", dependencies: ["SimNative"]),
    ],
    swiftLanguageModes: [.v5]
)
