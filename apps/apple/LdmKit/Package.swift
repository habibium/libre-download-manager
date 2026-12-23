// swift-tools-version: 6.0

import PackageDescription

let package = Package(
    name: "LdmKit",
    platforms: [.macOS(.v14), .iOS(.v17)],
    products: [
        .library(name: "LdmKit", targets: ["LdmKit"]),
        .library(name: "LdmDaemon", targets: ["LdmDaemon"]),
    ],
    targets: [
        .target(name: "LdmKit"),
        .target(name: "LdmDaemon", dependencies: ["LdmKit"]),
        .testTarget(name: "LdmKitTests", dependencies: ["LdmKit"]),
        .testTarget(name: "LdmDaemonTests", dependencies: ["LdmKit", "LdmDaemon"]),
    ]
)
