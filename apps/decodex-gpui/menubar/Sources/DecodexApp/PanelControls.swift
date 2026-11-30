import SwiftUI

/// Matches the desktop inline action group. Targets meet edge to edge.
struct PanelIconActionGroup<Content: View>: View {
	@ViewBuilder let content: Content

	var body: some View {
		HStack(spacing: 0) { content }
	}
}

enum PanelIconAction {
	static let width: CGFloat = 20
	static let height: CGFloat = 24
}

extension View {
	func panelIconActionTarget() -> some View {
		frame(width: PanelIconAction.width, height: PanelIconAction.height)
			.contentShape(Rectangle())
	}
}

struct PanelIconButtonView: View {
	let symbol: String
	let tint: Color
	let isActive: Bool
	let isDisabled: Bool
	let isSubtle: Bool
	let isPrimary: Bool
	let action: () -> Void
	let help: String
	@Environment(\.accessibilityReduceMotion) private var reduceMotion
	@Environment(\.colorScheme) private var colorScheme

	init(
		symbol: String,
		tint: Color,
		isActive: Bool,
		isDisabled: Bool = false,
		isSubtle: Bool = false,
		isPrimary: Bool = false,
		action: @escaping () -> Void,
		help: String
	) {
		self.symbol = symbol
		self.tint = tint
		self.isActive = isActive
		self.isDisabled = isDisabled
		self.isSubtle = isSubtle
		self.isPrimary = isPrimary
		self.action = action
		self.help = help
	}

	var body: some View {
		Button(action: action) {
			buttonLabel
		}
		.buttonStyle(PanelPressButtonStyle())
		.disabled(isDisabled)
		.animation(controlStateAnimation, value: symbol)
		.animation(controlStateAnimation, value: isActive)
		.hoverHint(help)
		.accessibilityLabel(help)
	}

	private var buttonLabel: some View {
		iconContent
			.opacity(isDisabled && isActive == false ? 0.5 : 0.9)
	}

	private var iconContent: some View {
		Image(systemName: symbol)
			.font(PanelFont.iconButton)
			.symbolRenderingMode(.monochrome)
			.contentTransition(.symbolEffect(.replace))
			.foregroundStyle(foregroundColor)
			.panelIconActionTarget()
	}

	private var controlStateAnimation: Animation? {
		reduceMotion ? nil : PanelMotion.controlState
	}

	private var foregroundColor: Color {
		if isActive {
			return tint.opacity(colorScheme == .dark ? 0.98 : 0.92)
		}
		if isDisabled {
			return PanelPalette.secondaryText(colorScheme)
		}
		if isPrimary {
			return tint.opacity(colorScheme == .dark ? 1 : 0.96)
		}
		if isSubtle {
			return tint.opacity(colorScheme == .dark ? 0.86 : 0.82)
		}
		return PanelPalette.actionBlue(colorScheme).opacity(colorScheme == .dark ? 0.88 : 0.86)
	}

}

struct PanelPressButtonStyle: ButtonStyle {
	let pressedScale: CGFloat
	@Environment(\.accessibilityReduceMotion) private var reduceMotion

	init(pressedScale: CGFloat = 0.92) {
		self.pressedScale = pressedScale
	}

	func makeBody(configuration: Configuration) -> some View {
		configuration.label
			.opacity(configuration.isPressed ? 0.7 : 1)
			.scaleEffect(configuration.isPressed ? pressedScale : 1)
			.animation(
				reduceMotion ? nil : PanelMotion.press,
				value: configuration.isPressed
			)
	}
}
