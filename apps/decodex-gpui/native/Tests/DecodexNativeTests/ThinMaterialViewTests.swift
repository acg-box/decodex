import AppKit
import SwiftUI
@testable import DecodexNative
import XCTest

final class ThinMaterialViewTests: XCTestCase {
	@MainActor
	func testMenuCardKeepsItsSelectedMaterialThroughDisclosure() throws {
		let card = MenuCardMaterialView(frame: NSRect(x: 0, y: 0, width: 274, height: 72))
		card.configure(style: 0, radius: 16)
		let thin = try XCTUnwrap(card.subviews.first)
		card.setFrameSize(NSSize(width: 274, height: 128))
		XCTAssertTrue(card.subviews.first === thin)
		XCTAssertEqual(thin.frame, card.bounds)

		card.configure(style: 3, radius: 16)
		let glass = try XCTUnwrap(card.subviews.first as? NSGlassEffectView)
		for (style, expected) in [(3, NSGlassEffectView.Style.clear), (1, .regular), (3, .clear)] {
			card.configure(style: style, radius: 16)
			for height: CGFloat in [72, 94, 128, 72] {
				card.setFrameSize(NSSize(width: 274, height: height))
				XCTAssertTrue(card.subviews.first === glass)
				XCTAssertEqual(glass.style, expected)
				XCTAssertEqual(glass.frame, card.bounds)
			}
		}
		card.configure(style: 0, radius: 16)
		XCTAssertEqual(card.subviews.count, 1)
		XCTAssertNil(glass.superview)
	}

	@MainActor
	func testBridgeKeepsContentAndMaterialInSeparateViews() {
		let surface = ThinMaterialView(frame: NSRect(x: 0, y: 0, width: 300, height: 50))
		let foreground = NSView(frame: .zero)
		surface.cornerRadius = 14
		surface.contentView = foreground
		XCTAssertTrue(NSClassFromString("DecodexThinMaterialView") === ThinMaterialView.self)
		XCTAssertFalse(surface.isOpaque)
		XCTAssertFalse(surface.subviews.first!.isOpaque, "The material host must match the menu-bar host")
		XCTAssertEqual(surface.subviews.count, 2)
		XCTAssertTrue(surface.subviews.last === foreground)
		XCTAssertEqual(foreground.frame, surface.bounds)
		XCTAssertEqual(surface.layer?.cornerRadius, 14)
		surface.setFrameSize(NSSize(width: 440, height: 80))
		XCTAssertEqual(foreground.frame, surface.bounds)
		XCTAssertTrue(surface.hitTest(NSPoint(x: 20, y: 20)) === foreground)
	}

	@MainActor
	func testMatteBackdropIsOpaqueAndTracksAppearance() throws {
		let surface = ThinMaterialView(frame: NSRect(x: 0, y: 0, width: 300, height: 50))
		var colors: [CGColor] = []
		for name in [NSAppearance.Name.aqua, .darkAqua] {
			surface.appearance = NSAppearance(named: name)
			surface.viewDidChangeEffectiveAppearance()
			let color = try XCTUnwrap(surface.layer?.backgroundColor)
			XCTAssertEqual(color.alpha, 1)
			colors.append(color)
		}
		XCTAssertNotEqual(colors[0], colors[1])
	}

	@MainActor
	func testReplacingMaterialKeepsTheSameForeground() {
		weak var previous: ThinMaterialView?
		let foreground = NSView(frame: .zero)
		let next = ThinMaterialView(frame: NSRect(x: 0, y: 0, width: 300, height: 50))
		autoreleasepool {
			let first = ThinMaterialView(frame: NSRect(x: 0, y: 0, width: 300, height: 50))
			previous = first
			first.contentView = foreground
			first.contentView = nil
			next.contentView = foreground
		}
		XCTAssertNil(previous)
		XCTAssertTrue(foreground.superview === next)
		XCTAssertEqual(foreground.frame, next.bounds)
	}

	@MainActor
	func testExplicitPopoverTintDoesNotChangeUntintedSurfaces() throws {
		let popover = ThinMaterialView(frame: .zero)
		let input = ThinMaterialView(frame: .zero)
		let tint = NSColor(srgbRed: 0.1, green: 0.15, blue: 0.25, alpha: 1)
		let original = input.layer?.backgroundColor
		popover.tintColor = tint
		XCTAssertEqual(popover.layer?.backgroundColor, tint.cgColor)
		XCTAssertTrue(try XCTUnwrap(popover.subviews.first).isHidden)
		XCTAssertEqual(input.layer?.backgroundColor, original)
		XCTAssertFalse(try XCTUnwrap(input.subviews.first).isHidden)
		popover.tintColor = nil
		XCTAssertFalse(try XCTUnwrap(popover.subviews.first).isHidden)
	}
}
