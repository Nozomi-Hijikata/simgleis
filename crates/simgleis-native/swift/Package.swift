// swift-tools-version:6.0
import PackageDescription

let package = Package(
    name: "simgleis-native",
    platforms: [.macOS(.v14)],
    products: [.executable(name: "simgleis-native", targets: ["SimNative"])],
    targets: [
        .target(name: "SimNativeSupport"),
        .executableTarget(name: "SimNative", dependencies: ["SimNativeSupport"]),
    ],
    swiftLanguageModes: [.v5]
)
