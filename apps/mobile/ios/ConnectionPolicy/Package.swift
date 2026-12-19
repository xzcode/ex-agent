// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "ConnectionPolicy",
    platforms: [.macOS(.v12), .iOS("16.4")],
    products: [.library(name: "ConnectionPolicy", targets: ["ConnectionPolicy"])],
    targets: [.target(name: "ConnectionPolicy"), .testTarget(name: "ConnectionPolicyTests", dependencies: ["ConnectionPolicy"])]
)
