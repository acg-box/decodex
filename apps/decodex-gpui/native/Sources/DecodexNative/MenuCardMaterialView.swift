import AppKit
import SwiftUI

private struct MenuCardBackground: View {
	let modal: Bool
	let radius: CGFloat

	@ViewBuilder var body: some View {
		if modal {
			Color.clear.modifier(PanelModalSurfaceModifier(cornerRadius: radius))
		} else {
			Color.clear
				.modifier(PanelCardSurfaceModifier(cornerRadius: radius))
		}
	}
}

@objc(DecodexMenuCardMaterialView)
final class MenuCardMaterialView: NSView {
	// These values form the style-only bridge from the Rust menu.
	private enum Style: Int {
		case thin, regularGlass, modal, clearGlass
	}

	private var backing: NSView?
	private var style: Style?
	private var radius: CGFloat = 0

	override init(frame frameRect: NSRect) {
		super.init(frame: frameRect)
		setAccessibilityElement(false)
	}
	required init?(coder: NSCoder) { nil }
	override var isOpaque: Bool { false }
	override func hitTest(_ point: NSPoint) -> NSView? { nil }

	@objc(setMaterialStyle:cornerRadius:)
	func configure(style value: Int, radius: CGFloat) {
		guard let style = Style(rawValue: value), self.style != style || self.radius != radius else { return }
		self.style = style
		self.radius = radius
		switch style {
		case .regularGlass, .clearGlass:
			let glass = backing as? NSGlassEffectView ?? NSGlassEffectView()
			glass.style = style == .clearGlass ? .clear : .regular
			glass.cornerRadius = radius
			install(glass)
		case .thin, .modal:
			let background = MenuCardBackground(modal: style == .modal, radius: radius)
			if let host = backing as? TransparentHostingView<MenuCardBackground> {
				host.rootView = background
			} else {
				let host = TransparentHostingView(rootView: background)
				host.sizingOptions = []
				host.safeAreaRegions = []
				install(host)
			}
		}
	}

	private func install(_ view: NSView) {
		guard backing !== view else { return }
		backing?.removeFromSuperview()
		view.frame = bounds
		view.autoresizingMask = [.width, .height]
		addSubview(view)
		backing = view
	}
}

@_cdecl("decodex_native_material_abi_version")
public func decodexNativeMaterialABIVersion() -> UInt32 { 2 }
