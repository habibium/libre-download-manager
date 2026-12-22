// swift-tools-version: 6.0

import Foundation
import PackageDescription

// `scripts/build-rust.sh` puts the engine library and its generated bindings into "Generated".
#if os(Linux)
    let library = Context.packageDirectory + "/Generated/linux"
    let engine = Target.systemLibrary(name: "LDMEngineFFI", path: "Generated/linux")
    let linking: [LinkerSetting] = [.unsafeFlags(["-L", library]), .linkedLibrary("ldm_ffi")]
#else
    let engine = Target.binaryTarget(name: "LDMEngineFFI", path: "Generated/LDMEngineFFI.xcframework")
    // What the Rust libraries in it use.
    let linking: [LinkerSetting] = [
        .linkedFramework("Security"), .linkedFramework("CoreFoundation"), .linkedFramework("SystemConfiguration"),
    ]
#endif

let package = Package(
    name: "LdmPhone",
    platforms: [.macOS(.v14), .iOS(.v17)],
    products: [.library(name: "LdmPhone", targets: ["LdmPhone"])],
    dependencies: [.package(path: "../LdmKit")],
    targets: [
        engine,
        .target(
            name: "LDMEngine", dependencies: ["LDMEngineFFI"], path: "Generated/LDMEngine",
            swiftSettings: [.swiftLanguageMode(.v5)], linkerSettings: linking),
        .target(name: "LdmPhone", dependencies: ["LDMEngine", .product(name: "LdmKit", package: "LdmKit")]),
        .testTarget(
            name: "LdmPhoneTests", dependencies: ["LdmPhone", .product(name: "LdmKit", package: "LdmKit")]),
    ]
)
