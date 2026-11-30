import AppKit
import SwiftUI

/// Compact feedback stays beside its owner and never changes panel height.
struct InlineAccountFeedback: View {
	let text: String
	var isPending = false
	var isDestructive = false
	@State private var expanded = false
	@Environment(\.accessibilityReduceMotion) private var reduceMotion
	@Environment(\.colorScheme) private var colorScheme

	var body: some View {
		Button { expanded.toggle() } label: {
			Image(systemName: isPending ? "arrow.triangle.2.circlepath" : "exclamationmark.circle")
				.font(.system(size: 11, weight: .medium))
				.foregroundStyle(feedbackColor)
				.symbolEffect(.pulse, options: .repeating, isActive: isPending && !reduceMotion)
				.frame(width: 20, height: 20)
				.contentShape(Rectangle())
		}
		.buttonStyle(PanelPressButtonStyle(pressedScale: 0.94))
		.hoverHint(expanded ? nil : text)
		.accessibilityLabel(text)
		.popover(isPresented: $expanded, arrowEdge: .bottom) {
			VStack(alignment: .leading, spacing: 10) {
				Text(text).font(.system(size: 12)).foregroundStyle(feedbackColor).fixedSize(horizontal: false, vertical: true)
			}.padding(12).frame(width: 240, alignment: .leading)
		}
	}
	private var feedbackColor: Color {
		isPending ? PanelPalette.secondaryText(colorScheme) : (isDestructive ? PanelPalette.destructive(colorScheme) : PanelPalette.warning(colorScheme))
	}
}

struct ResetCardAccountRow: View {
	let state: ResetCardAccountState
	let store: ResetCardStore
	let showsEmail: Bool
	let quotaResetColumnWidth: CGFloat?
	let detailsExpanded: Bool?
	let isAccountCardHovered: Bool
	let isReorderGestureEnabled: Bool
	let onReorderDragChanged: (CGFloat) -> Void
	let onReorderDragEnded: () -> Void
	@Binding private var detailedAccountIDs: Set<String>
	@Environment(\.accessibilityReduceMotion) private var reduceMotion
	@Environment(\.colorScheme) private var colorScheme
	@State private var confirmation = ResetCardUseConfirmation()
	@State private var confirmationSecondsRemaining = 0
	@State private var dismissedResetKey: String?
	@State private var isReorderHandleHovered = false
	@State private var isReorderHandleDragging = false
	@State private var reorderStartScreenY: CGFloat?

	init(
		state: ResetCardAccountState,
		store: ResetCardStore,
		showsEmail: Bool = false,
		quotaResetColumnWidth: CGFloat? = nil,
		detailedAccountIDs: Binding<Set<String>> = .constant([]),
		detailsExpanded: Bool? = nil,
		isAccountCardHovered: Bool = false,
		isReorderGestureEnabled: Bool = true,
		onReorderDragChanged: @escaping (CGFloat) -> Void = { _ in },
		onReorderDragEnded: @escaping () -> Void = {}
	) {
		self.state = state
		self.store = store
		self.showsEmail = showsEmail
		self.quotaResetColumnWidth = quotaResetColumnWidth
		self.detailsExpanded = detailsExpanded
		self.isAccountCardHovered = isAccountCardHovered
		self.isReorderGestureEnabled = isReorderGestureEnabled
		self.onReorderDragChanged = onReorderDragChanged
		self.onReorderDragEnded = onReorderDragEnded
		_detailedAccountIDs = detailedAccountIDs
	}

	var body: some View {
		VStack(alignment: .leading, spacing: 0) {
			VStack(alignment: .leading, spacing: PanelSpacing.compact) {
				HStack(alignment: .center, spacing: PanelSpacing.section) {
					identityHeader
						.frame(maxWidth: .infinity, alignment: .leading)
						.frame(height: 20, alignment: .center)
						.accessibilityLabel(identityAccessibilityLabel)
						.accessibilityValue((detailsExpanded ?? detailsBinding.wrappedValue) ? "Expanded" : "Collapsed")
					HStack(spacing: PanelSpacing.micro) {
						// Keep the title width stable while account controls suspend dragging.
						reorderHandle
						if let feedback = accountFeedback {
							InlineAccountFeedback(text: feedback.text, isDestructive: feedback.isDestructive)
						}
						PanelIconActionGroup {
							if state.requiresLoginRefresh {
								AccountRefreshLoginButton(state: state, store: store)
							} else {
								AccountPrimaryActionsView(state: state, store: store)
								AccountPowerButton(state: state, store: store)
							}
							AccountUtilityActionsView(state: state, store: store)
						}
					}
					.fixedSize(horizontal: true, vertical: false)
					.onTapGesture { } // Disabled controls and the reorder handle do not toggle details.
				}
				.frame(maxWidth: .infinity, alignment: .leading)
				if let pending = store.pendingLoginReplacement, pending.accountID == state.account.accountID {
					Text("Codex is signed in as \(pending.replacement.sourceLabel) outside Decodex. Replace this local sign-in with \(state.account.alias)?")
						.font(.callout)
						.fixedSize(horizontal: false, vertical: true)
					HStack {
						Button("Replace sign-in and switch") {
							Task {
								await store.routeAccount(
									state.account.accountID,
									replacing: pending.replacement.confirmation
								)
							}
						}
						.disabled(
							!store.canPerformDirectAccountControl || store.isAccountControlInProgress
								|| !store.canRouteAccount(state.account.accountID)
						)
						Button("Cancel") { store.cancelLoginReplacement() }
					}
					.controlSize(.small)
				}
				if !state.requiresLoginRefresh && hasVisibleQuota {
					quotaWindows
					.accessibilityLabel("Account usage details")
					.opacity(state.account.enabled ? 1 : 0.45)
				}
			}
			if detailsExpanded ?? detailsBinding.wrappedValue {
				VStack(alignment: .leading, spacing: PanelSpacing.related) {
					AccountProfileDetailView(state: state)
					cardInventory
				}
				.padding(.top, PanelSpacing.compact + PanelSpacing.related)
			}
		}
		.frame(maxWidth: .infinity, alignment: .leading)
		.padding(.horizontal, PanelSpacing.cardHorizontal)
		.padding(.vertical, PanelSpacing.cardVertical)

		.fixedSize(horizontal: false, vertical: true)
		.contentShape(Rectangle())
		.onTapGesture { detailsBinding.wrappedValue.toggle() }
		.accessibilityAction(named: Text(detailsBinding.wrappedValue ? "Collapse" : "Expand")) {
			detailsBinding.wrappedValue.toggle()
		}
		.accessibilityIdentifier("decodex.account.\(state.account.accountID)")
		.onAppear {
			confirmation.retainOnly(Set(state.targets))
		}
		.onChange(of: state.targets) { _, targets in
			confirmation.retainOnly(Set(targets))
		}
		.onDisappear {
			reorderStartScreenY = nil
			if isReorderHandleHovered || isReorderHandleDragging { NSCursor.arrow.set() }
			confirmation.cancelPendingConfirmation()
			confirmationSecondsRemaining = 0
		}
		.task(id: completedFill?.attempt.idempotencyKey) {
			guard let fill = completedFill else { return }
			let remaining = 0.35 - Date().timeIntervalSince(fill.started)
			if remaining > 0, !reduceMotion {
				do { try await Task.sleep(for: .seconds(remaining)) } catch { return }
			}
			dismissedResetKey = fill.attempt.idempotencyKey
		}
		.task(id: countdownAttempt) {
			await runConfirmationCountdown(for: countdownAttempt)
		}
		.animation(rowStateAnimation, value: state.account.enabled)
		.animation(rowStateAnimation, value: presentedTargets)
		.animation(rowStateAnimation, value: showsReorderHandle)
		.animation(rowStateAnimation, value: isReorderHandleHovered)
	}

	private var reorderHandle: some View {
		Image(systemName: "line.3.horizontal")
			.font(.system(size: 10, weight: .medium))
			.foregroundStyle(isReorderHandleHovered
				? PanelPalette.actionBlue(colorScheme)
				: PanelPalette.secondaryText(colorScheme).opacity(0.68))
			.frame(width: 20, height: 20)
			.opacity(showsReorderHandle ? 1 : 0)
			.contentShape(Rectangle())
			.highPriorityGesture(
				DragGesture(
					minimumDistance: 8,
					coordinateSpace: .global
				)
					.onChanged { value in
						isReorderHandleDragging = true
                        NSCursor.closedHand.set()
						// Each account has its own hosting view; screen coordinates stay
						// stable while that view follows the pointer.
						let pointerY = NSEvent.mouseLocation.y
						if reorderStartScreenY == nil { reorderStartScreenY = pointerY + value.translation.height }
						onReorderDragChanged((reorderStartScreenY ?? pointerY) - pointerY)
					}
					.onEnded { _ in
						isReorderHandleDragging = false
						reorderStartScreenY = nil
                        (isReorderHandleHovered ? NSCursor.openHand : NSCursor.arrow).set()
						onReorderDragEnded()
					}
			)
			.onTapGesture { } // A handle click never toggles account details.
			.allowsHitTesting(
				store.canReorderAccounts && isReorderGestureEnabled
			)
			.onHover { isHovered in
				isReorderHandleHovered = isHovered
                if !isReorderHandleDragging { (isHovered ? NSCursor.openHand : NSCursor.arrow).set() }
			}
			.hoverHint("Drag to reorder accounts")
			.accessibilityElement()
			.accessibilityLabel("Reorder \(identity.text)")
			.accessibilityValue(reorderAccessibilityValue)
			.accessibilityHint("Drag to reorder accounts.")
			.accessibilityHidden(store.canReorderAccounts == false)
			.accessibilityAction(named: Text("Move up")) {
				moveAccount(by: -1)
			}
			.accessibilityAction(named: Text("Move down")) {
				moveAccount(by: 1)
			}
	}

	private var showsReorderHandle: Bool {
		store.canReorderAccounts
			&& (
				(
					(isAccountCardHovered || isReorderHandleHovered)
						&& isReorderGestureEnabled
				)
					|| isReorderHandleDragging
			)
	}

	private var reorderAccessibilityValue: String {
		guard let index = store.accounts.firstIndex(where: {
			$0.account.accountID == state.account.accountID
		}) else {
			return ""
		}
		return "Position \(index + 1) of \(store.accounts.count)"
	}

	private func moveAccount(by offset: Int) {
		guard store.canReorderAccounts,
			let index = store.accounts.firstIndex(where: {
				$0.account.accountID == state.account.accountID
			}),
			store.accounts.indices.contains(index + offset)
		else {
			return
		}
		let targetAccountID = store.accounts[index + offset].account.accountID
		Task {
			await store.moveAccount(state.account.accountID, onto: targetAccountID)
		}
	}

	private var identityHeader: some View {
		HStack(alignment: .center, spacing: PanelSpacing.compact) {
			Text(identity.text)
				.font(PanelFont.accountName)
				.foregroundStyle(PanelPalette.primaryText(colorScheme))
				.contentTransition(.opacity)
				.lineLimit(1)
				.truncationMode(.middle)
				.layoutPriority(1)
				.animation(identityTransitionAnimation, value: identity.text)

			if let planType {
				Text(planType)
					.font(PanelFont.tertiary)
					.foregroundStyle(PanelPalette.secondaryText(colorScheme))
					.lineLimit(1)
					.fixedSize(horizontal: true, vertical: false)
			}
		}
		.frame(maxWidth: .infinity, alignment: .leading)
		.accessibilityElement(children: .ignore)
		.accessibilityLabel(identityAccessibilityLabel)
		.opacity(state.account.enabled ? 1 : 0.45)
	}

	private var accountFeedback: (text: String, isDestructive: Bool)? {
		if state.account.lifecycleReadiness == .unsupportedPlan {
			return (AccountControlRejection.unsupportedPlan.presentation, false)
		}
		var messages: [String] = []
		var destructive = state.requiresLoginRefresh
		if state.requiresLoginRefresh { messages.append("Sign in again to use this account.") }
		if let message = store.message, message.accountID == state.id, message.tone != .success {
			messages.append(message.text)
			destructive = destructive || message.tone == .error
		}
		if let exceptionalStatusText {
			messages.append(exceptionalStatusText)
			destructive = destructive || (state.account.enabled && state.account.observedState != .unknown && state.account.observedState != .pluginUnready)
		}
		if !state.requiresLoginRefresh, let activity = state.activityFeedback { messages.append(activity) }
		if let quota = state.quotaFeedback { messages.append(quota) }
		return messages.isEmpty ? nil : (messages.joined(separator: "\n\n"), destructive)
	}

	private var identity: AccountIdentityPresentation {
		AccountIdentityPresentation(
			alias: state.account.alias,
			email: profileEmail,
			revealsEmail: showsEmail
		)
	}

	private var profileEmail: String? {
		state.profile?.email ?? state.profileUnavailable?.claims.email
	}

	private var planType: String? {
		state.profile?.planType ?? state.profileUnavailable?.claims.planType
	}

	private var identityAccessibilityLabel: String {
		let accountLabel =
			identity.showsEmail
			? "Account email \(identity.text)"
			: "Account \(identity.text)"
		guard let planType else {
			return accountLabel
		}
		return "\(accountLabel), \(planType) plan"
	}

	private var exceptionalStatusText: String? {
		if state.requiresLoginRefresh {
			return nil
		}
		switch state.account.lifecycleReadiness {
		case .unsupportedPlan:
			return AccountControlRejection.unsupportedPlan.presentation
		case .credentialAbsent:
			return "Sign in to use this account."
		case .storeUnavailable:
			return "Could not access saved sign-ins. Open Diagnostics."
		case .storeMismatch:
			return "Sign-in changed. Sign in again."
		case .providerMismatch:
			return "Sign-in belongs to another account."
		case .operationUnsettled:
			return "Account update in progress."
		case .callbackCapabilityUnready:
			// Account health and usage come from the direct provider API. The callback
			// capability only gates Conversation routing, so it is not an account-data
			// error here.
			break
		case .tombstoned:
			return "This account is signed out."
		case .ready:
			break
		}
		switch state.account.observedState {
		case .available:
			return nil
		case .authFailed:
			return "Sign in again"
		case .depleted:
			return nil
		case .pluginUnready:
			return "Account provider unavailable. Open Diagnostics."
		case .unknown:
			return "Account status unavailable."
		case .unavailable:
			return "Account unavailable."
		}
	}

	var detailsBinding: Binding<Bool> {
		Binding(
			get: {
				detailedAccountIDs.contains(state.account.accountID)
			},
			set: { isPresented in
				if isPresented { detailedAccountIDs.insert(state.account.accountID) }
				else { detailedAccountIDs.remove(state.account.accountID) }
			}
		)
	}

	private var hasVisibleQuota: Bool {
		[state.fiveHourQuota, state.sevenDayQuota].contains { window in
			ResetCardQuotaPresentation(window: window).isVisible
				|| store.quotaFill(for: state.account)?.remaining(for: window, at: Date()) != nil
		}
	}

	@ViewBuilder
	private var quotaWindows: some View {
		VStack(alignment: .leading, spacing: PanelSpacing.micro) {
			if ResetCardQuotaPresentation(window: state.fiveHourQuota).isVisible
				|| store.quotaFill(for: state.account)?.remaining(for: state.fiveHourQuota, at: Date()) != nil {
				ResetCardQuotaWindowView(
					title: "5h",
					window: state.fiveHourQuota,
					fill: store.quotaFill(for: state.account),
					resetDateColumnWidth: quotaResetColumnWidth
				)
			}
			if ResetCardQuotaPresentation(window: state.sevenDayQuota).isVisible
				|| store.quotaFill(for: state.account)?.remaining(for: state.sevenDayQuota, at: Date()) != nil {
				ResetCardQuotaWindowView(
					title: "7d",
					window: state.sevenDayQuota,
					fill: store.quotaFill(for: state.account),
					resetDateColumnWidth: quotaResetColumnWidth
				)
			}
		}
	}

	@ViewBuilder
	private var cardInventory: some View {
		if !presentedTargets.isEmpty {
			HorizontalCardScroller {
				HStack(spacing: PanelSpacing.compact) {
					Image(systemName: "arrow.clockwise")
						.font(PanelFont.tertiary)
						.foregroundStyle(PanelPalette.secondaryText(colorScheme))
						.accessibilityHidden(true)
					ForEach(presentedTargets, id: \.descriptor) { target in
						Button {
							tap(target)
						} label: {
							cardChip(target)
						}
						.buttonStyle(
							ResetCardChipButtonStyle(
								isArmed: confirmation.isArmed(target),
								isBusy: isUsing(target)
							)
						)
						.disabled(store.blocksNewAttempt(for: target) || isUsed(target))
						.accessibilityLabel(accessibilityLabel(target))
						.accessibilityHint(accessibilityHint(target))
						.hoverHint(help(target))
						.transition(
							.opacity.combined(
								with: .scale(scale: 0.96)
							)
						)
					}
				}
				.fixedSize()
				.animation(rowStateAnimation, value: presentedTargets)
			}
			.frame(height: 22)
			.fixedSize(horizontal: false, vertical: true)
		}
	}

	private var completedFill: ResetQuotaFill? { store.quotaFill(for: state.account) }

	private var accountPending: [ResetCardUseAttempt] {
		store.pendingAttempts.filter {
			$0.target.accountID == state.account.accountID
				&& $0.target.authority == state.account.authority
		}
	}

	private var presentedTargets: [ResetCardUseTarget] {
		ResetCardChipPresentation.targets(
			inventory: state.targets, pending: accountPending,
			completed: completedFill?.attempt,
			dismissedKey: dismissedResetKey)
	}

	private func isUsed(_ target: ResetCardUseTarget) -> Bool {
		completedFill?.attempt.target.descriptor == target.descriptor
	}

	private func isUsing(_ target: ResetCardUseTarget) -> Bool {
		!isUsed(target) && (confirmation.isSubmitting(target)
			|| accountPending.contains { $0.target.descriptor == target.descriptor })
	}

	private var countdownAttempt: ResetCardUseAttempt? {
		confirmation.isSubmitting ? nil : confirmation.armedAttempt
	}

	private func cardChip(_ target: ResetCardUseTarget) -> some View {
		ZStack {
			Text(normalCardChipTitle(target))
				.hidden()

			Text("Use card (\(ResetCardUseConfirmation.windowSeconds)s)")
				.hidden()

			HStack(spacing: PanelSpacing.micro) {
				Text(cardChipTitle(target))
					.contentTransition(.opacity)
					.opacity(isUsing(target) ? 0.75 : 1)
			}
			.foregroundStyle(cardChipForeground(target))
		}
		.font(PanelFont.resetCardAction)
		.monospacedDigit()
		.lineLimit(1)
		.fixedSize(horizontal: true, vertical: false)
		.padding(.horizontal, PanelSpacing.micro)
		.contentShape(Rectangle())
		.animation(
			rowStateAnimation,
			value: confirmation.isArmed(target)
		)
		.animation(
			rowStateAnimation,
			value: isUsing(target)
		)
		.animation(
			rowStateAnimation,
			value: confirmationSecondsRemaining
		)
	}

	private func cardChipTitle(_ target: ResetCardUseTarget) -> String {
		if isUsed(target) { return "✓ Used" }
		if isUsing(target) { return "Using…" }
		if confirmation.isArmed(target) {
			let seconds =
				confirmationSecondsRemaining > 0
				? confirmationSecondsRemaining
				: ResetCardUseConfirmation.windowSeconds
			return "Use card (\(seconds)s)"
		}

		return normalCardChipTitle(target)
	}

	private func normalCardChipTitle(_ target: ResetCardUseTarget) -> String {
		Self.cardExpiryText(target.descriptor.expiresAtUnixSeconds)
	}

	private func cardChipForeground(_ target: ResetCardUseTarget) -> Color {
		if isUsing(target) || isUsed(target) {
			return PanelPalette.actionBlue(colorScheme)
		}
		return confirmation.isArmed(target)
			? PanelPalette.warning(colorScheme)
			: PanelPalette.secondaryText(colorScheme)
	}

	private func accessibilityLabel(_ target: ResetCardUseTarget) -> String {
		Self.cardAccessibilityLabel(
			expiresAtUnixSeconds: target.descriptor.expiresAtUnixSeconds
		)
	}

	private func accessibilityHint(_ target: ResetCardUseTarget) -> String {
		if isUsed(target) { return "Reset confirmed." }
		if isUsing(target) { return "Applying reset card…" }
		if confirmation.isSubmitting {
			return confirmation.isSubmitting(target)
				? "Request in progress."
				: "Wait for the current reset."
		}

		return confirmation.isArmed(target)
			? "Click again to use this reset card."
			: "Click twice within five seconds to use this card."
	}

	private func help(_ target: ResetCardUseTarget) -> String? {
		if isUsed(target) || isUsing(target) { return nil }
		if confirmation.isSubmitting { return "Wait for the current reset." }
		if confirmation.isArmed(target) { return "Click again to use this reset card." }
		return "\(accessibilityLabel(target)). Click twice within five seconds to use it."
	}

	private func tap(_ target: ResetCardUseTarget) {
		guard let attempt = confirmation.tap(target) else {
			return
		}
		confirmationSecondsRemaining = 0

		Task {
			let completion = await store.use(attempt)
			confirmation.finish(attempt, completion: completion)
		}
	}

	private var identityTransitionAnimation: Animation? {
		reduceMotion ? nil : PanelMotion.identity
	}

	private var rowStateAnimation: Animation? {
		reduceMotion ? nil : PanelMotion.controlState
	}

	@MainActor
	private func runConfirmationCountdown(
		for attempt: ResetCardUseAttempt?
	) async {
		guard let attempt, confirmation.isArmed(attempt), let deadline = confirmation.deadline else {
			confirmationSecondsRemaining = 0
			return
		}

		let clock = ContinuousClock()
		confirmationSecondsRemaining = Self.roundedUpSeconds(clock.now.duration(to: deadline))

		while clock.now < deadline {
			let nextWake = min(clock.now.advanced(by: .seconds(1)), deadline)
			do {
				try await clock.sleep(until: nextWake)
			} catch {
				return
			}
			guard Task.isCancelled == false,
				confirmation.isArmed(attempt),
				confirmation.isSubmitting == false
			else {
				return
			}

			confirmationSecondsRemaining = Self.roundedUpSeconds(
				clock.now.duration(to: deadline)
			)
		}
		guard Task.isCancelled == false,
			confirmation.isArmed(attempt),
			confirmation.isSubmitting == false
		else {
			return
		}

		confirmation.disarm(attempt)
		confirmationSecondsRemaining = 0
	}

	private static func roundedUpSeconds(_ duration: Duration) -> Int {
		let components = duration.components
		guard components.seconds >= 0 else {
			return 0
		}

		return Int(components.seconds) + (components.attoseconds > 0 ? 1 : 0)
	}

	static func cardExpiryText(
        _ unixSeconds: Int64?,
        timeZone: TimeZone = .current,
        locale: Locale = .autoupdatingCurrent
    ) -> String {
        guard let unixSeconds else { return "No expiry" }
        return localizedResetDateTime(Date(timeIntervalSince1970: TimeInterval(unixSeconds)), locale: locale, timeZone: timeZone)
    }

	static func cardAccessibilityLabel(
		expiresAtUnixSeconds: Int64?,
		timeZone: TimeZone = .current
	) -> String {
		guard let expiresAtUnixSeconds else { return "Reset card, no expiry" }
		let expiry = cardExpiryText(
			expiresAtUnixSeconds,
			timeZone: timeZone
		)
		let parts = expiry.split(separator: " ")
		let spokenExpiry: String
		if parts.count == 3 {
			spokenExpiry = "\(parts[0]) \(parts[1]) at \(parts[2])"
		} else {
			spokenExpiry = expiry
		}
		let date = Date(timeIntervalSince1970: TimeInterval(expiresAtUnixSeconds))
		let zone =
			timeZone.abbreviation(for: date)
			?? timeZone.identifier
		return "Reset card, expires \(spokenExpiry) \(zone)"
	}
}

private struct ResetCardChipButtonStyle: ButtonStyle {
	let isArmed: Bool
	let isBusy: Bool
	@Environment(\.accessibilityReduceMotion) private var reduceMotion
	@Environment(\.colorScheme) private var colorScheme
	@Environment(\.isEnabled) private var isEnabled

	func makeBody(configuration: Configuration) -> some View {
		let shape = RoundedRectangle(cornerRadius: 6, style: .continuous)

		configuration.label
			.padding(.horizontal, PanelSpacing.micro)
			.frame(minHeight: 20)
			.background {
				shape.fill(fillColor)
					.phaseAnimator(isBusy && !reduceMotion ? [false, true] : [false]) { content, pulse in
						content.opacity(pulse ? 0.4 : 1)
					} animation: { _ in .easeInOut(duration: 0.8) }
			}
			.overlay {
				shape.strokeBorder(borderColor, lineWidth: 1)
			}
			.contentShape(shape)
			.opacity(
				isEnabled || isBusy
					? (configuration.isPressed ? 0.76 : 1)
					: 0.46
			)
			.scaleEffect(configuration.isPressed ? 0.985 : 1)
			.animation(
				reduceMotion ? nil : PanelMotion.press,
				value: configuration.isPressed
			)
			.animation(
				reduceMotion ? nil : PanelMotion.controlState,
				value: isArmed
			)
	}

	private var fillColor: Color {
		if isBusy {
			return PanelPalette.actionBlue(colorScheme)
				.opacity(colorScheme == .dark ? 0.12 : 0.09)
		}
		if isArmed {
			return PanelPalette.warning(colorScheme)
				.opacity(colorScheme == .dark ? 0.12 : 0.09)
		}
		return PanelPalette.primaryText(colorScheme)
			.opacity(colorScheme == .dark ? 0.055 : 0.04)
	}

	private var borderColor: Color {
		if isBusy {
			return PanelPalette.actionBlue(colorScheme)
				.opacity(colorScheme == .dark ? 0.72 : 0.62)
		}
		if isArmed {
			return PanelPalette.warning(colorScheme)
				.opacity(colorScheme == .dark ? 0.72 : 0.62)
		}
		return PanelPalette.primaryText(colorScheme)
			.opacity(colorScheme == .dark ? 0.22 : 0.18)
	}
}

enum ResetCardQuotaPresentationTone: Equatable {
	case healthy
	case warning
	case critical
	case muted
	case error

	static func remaining(_ value: Double) -> Self {
		value > 50 ? .healthy : value > 20 ? .warning : .critical
	}
}

struct ResetCardQuotaPresentation: Equatable {
	let isVisible: Bool
	let valueText: String
	let detailText: String?
	let tone: ResetCardQuotaPresentationTone
	let usedPercent: UInt8?
	let remainingPercent: UInt8?
	let resetDate: Date?

	init(window: ResetCardQuotaWindow) {
		switch window.state {
		case .notApplicable:
			isVisible = false
			valueText = "Not applicable"
			detailText = "No 5-hour limit reported"
			tone = .muted
			usedPercent = nil
			remainingPercent = nil
			resetDate = nil
		case .current(let usedPercent, _):
			isVisible = true
			let remainingPercent = 100 - min(100, usedPercent)
			valueText = "\(remainingPercent)%"
			detailText = nil
			tone = .remaining(Double(remainingPercent))
			self.usedPercent = usedPercent
			self.remainingPercent = remainingPercent
			resetDate = window.resetDate
		case .unknown:
			isVisible = false
			valueText = "—"
			detailText = "No data"
			tone = .muted
			usedPercent = nil
			remainingPercent = nil
			resetDate = nil
		case .error(let error):
			isVisible = false
			valueText = "—"
			detailText =
				error == .unsupportedWindow
				? "Not reported"
				: error.presentation
			tone = .muted
			usedPercent = nil
			remainingPercent = nil
			resetDate = nil
		}
	}
}

struct ResetCardQuotaWindowView: View {
	private static let titleColumnWidth: CGFloat = 17

	let title: String
	let window: ResetCardQuotaWindow
	var fill: ResetQuotaFill? = nil
	var resetDateColumnWidth: CGFloat? = nil
	@State private var isFilling = false
	@Environment(\.accessibilityReduceMotion) private var reduceMotion
	@Environment(\.colorScheme) private var colorScheme

	var body: some View {
		TimelineView(.animation(paused: reduceMotion || !isFilling)) { context in
			meter(at: context.date)
		}
		.task(id: fill?.started) {
			guard let fill else { isFilling = false; return }
			let remaining = ResetQuotaFill.duration - Date().timeIntervalSince(fill.started)
			guard remaining > 0, !reduceMotion else { isFilling = false; return }
			isFilling = true
			do { try await Task.sleep(for: .seconds(remaining)) } catch { return }
			isFilling = false
		}
	}

	@ViewBuilder
	private func meter(at date: Date) -> some View {
		let presentation = ResetCardQuotaPresentation(window: window)
		let animated = fill?.remaining(for: window, at: date, reduceMotion: reduceMotion)
		let remainingPercent = animated ?? Double(presentation.remainingPercent ?? 0)
		let tone: ResetCardQuotaPresentationTone = animated == nil ? presentation.tone
			: .remaining(remainingPercent)
		let accessibility = animated.map { "\(Int($0.rounded()))% remaining" } ?? window.accessibilityValue

		HStack(alignment: .center, spacing: PanelSpacing.compact) {
			Text(title)
				.font(PanelFont.quotaText)
				.foregroundStyle(PanelPalette.secondaryText(colorScheme))
				.frame(width: Self.titleColumnWidth, alignment: .leading)

			if presentation.remainingPercent != nil || animated != nil {
				GeometryReader { proxy in
					ZStack(alignment: .leading) {
						Capsule(style: .continuous)
							.fill(PanelPalette.progressTrack(colorScheme))

						Capsule(style: .continuous)
							.fill(stateColor(for: tone).opacity(0.84))
							.frame(
								width: proxy.size.width
									* CGFloat(remainingPercent)
									/ 100
							)
							.animation(
								animated == nil ? quotaValueAnimation : nil,
								value: remainingPercent
							)
					}
				}
				.frame(minWidth: 88, maxWidth: .infinity)
				.frame(height: 5)
				.layoutPriority(1)
			}

			HStack(alignment: .firstTextBaseline, spacing: PanelSpacing.micro) {
				Text("100%")
					.hidden()
					.accessibilityHidden(true)
					.overlay(alignment: .trailing) {
						Text(animated.map { "\(Int($0.rounded()))%" } ?? presentation.valueText)
							.contentTransition(
								.numericText(value: Double(remainingPercent))
							)
					}
					.font(PanelFont.usageValue)

				if let detailText = presentation.detailText,
					presentation.resetDate != nil
				{
					Text(detailText)
						.font(PanelFont.quotaText)
				}
			}
			.foregroundStyle(stateColor(for: tone))
			.monospacedDigit()
			.lineLimit(1)
			.fixedSize(horizontal: true, vertical: false)
			.animation(animated == nil ? quotaValueAnimation : nil, value: remainingPercent)

			if let resetDate = presentation.resetDate {
				Text(Self.compactDateTime(resetDate))
					.font(PanelFont.quotaText)
					.foregroundStyle(PanelPalette.secondaryText(colorScheme))
					.monospacedDigit()
					.lineLimit(1)
					.fixedSize(horizontal: true, vertical: false)
					.frame(width: resetDateColumnWidth, alignment: .trailing)
			} else if let detailText = presentation.detailText {
				Text(detailText)
					.font(PanelFont.quotaText)
					.foregroundStyle(stateColor(for: tone))
					.lineLimit(1)
					.truncationMode(.tail)
					.frame(maxWidth: .infinity, alignment: .trailing)
			}
		}
		.frame(maxWidth: .infinity, alignment: .leading)
		.frame(height: 15, alignment: .center)
		.accessibilityElement(children: .ignore)
		.accessibilityLabel("\(title) quota")
		.accessibilityValue(accessibility)
	}

	private var quotaValueAnimation: Animation? {
		reduceMotion ? nil : PanelMotion.quotaValue
	}

	private func stateColor(for tone: ResetCardQuotaPresentationTone) -> Color {
		switch tone {
		case .healthy:
			return PanelPalette.usageCyan(colorScheme)
		case .warning:
			return PanelPalette.warning(colorScheme)
		case .critical, .error:
			return PanelPalette.destructive(colorScheme)
		case .muted:
			return PanelPalette.secondaryText(colorScheme)
		}
	}

	static func resetColumnWidth(for windows: [ResetCardQuotaWindow]) -> CGFloat {
		let font = NSFont.monospacedDigitSystemFont(ofSize: PanelFont.quotaTextSize, weight: .regular)

		return windows.compactMap(\.resetDate).map {
			ceil((localizedResetDateTime($0) as NSString).size(withAttributes: [.font: font]).width)
		}.max() ?? 0
	}

	private static func compactDateTime(_ date: Date) -> String {
        localizedResetDateTime(date)
    }
}

private func localizedResetDateTime(
    _ date: Date,
    locale: Locale = .autoupdatingCurrent,
    timeZone: TimeZone = .current
) -> String {
    let formatter = DateFormatter()
    formatter.locale = locale
    formatter.timeZone = timeZone
    formatter.setLocalizedDateFormatFromTemplate("MMMdjmm")
    let format: String = formatter.dateFormat
    formatter.dateFormat = "d"
    let day = formatter.string(from: date).count == 1 ? "\u{2007}d" : "d"
    // Figure spaces match tabular digits. Preserve quoted locale text in the pattern.
    formatter.dateFormat = format.components(separatedBy: "'").enumerated().map { index, part in
        index.isMultiple(of: 2) ? part.replacingOccurrences(of: "dd", with: "d").replacingOccurrences(of: "d", with: day) : part
    }.joined(separator: "'")
    return formatter.string(from: date)
}
