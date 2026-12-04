// swift-tools-version: 6.4

import PackageDescription

let package = Package(
	name: "DecodexNative",
	platforms: [.macOS(.v27)],
	products: [
		.library(name: "DecodexNative", type: .dynamic, targets: ["DecodexNative", "DecodexTransport"]),
	],
	dependencies: [
		.package(url: "https://github.com/sparkle-project/Sparkle", "2.10.0"..<"2.11.0"),
	],
	targets: [
		.target(name: "DecodexNative", dependencies: [.product(name: "Sparkle", package: "Sparkle")]),
		.target(name: "DecodexTransport"),
		.testTarget(name: "DecodexNativeTests", dependencies: ["DecodexNative"]),
	],
)
