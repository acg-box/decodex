import SwiftUI

/// Match the compact progress arc in the main window.
struct ProgressArc: View {
	var size: CGFloat = 18
	@Environment(\.accessibilityReduceMotion) private var reduceMotion
	@State private var started = Date()

	var body: some View {
		TimelineView(.animation(minimumInterval: 1.0 / 30, paused: reduceMotion)) { context in
			let turns = context.date.timeIntervalSince(started) / 0.9
			Circle()
				.trim(from: 0, to: 0.75)
				.stroke(style: StrokeStyle(lineWidth: size / 10, lineCap: .round))
				.foregroundStyle(.tint)
				.frame(width: size * 11 / 16, height: size * 11 / 16)
				.rotationEffect(.degrees(-90 + (reduceMotion ? 0 : turns * 360)))
				.frame(width: size, height: size)
		}
		.accessibilityElement(children: .ignore)
		.accessibilityLabel("Loading")
	}
}
