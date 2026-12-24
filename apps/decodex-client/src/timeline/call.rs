//! A completed Live call uses the same disclosure and response controls as a text turn.
use std::{collections::HashSet, rc::Rc};

use nsh_core::prelude::{
	AccessibilityState, Accessible, Element, FontWeight, Interactive, ParentElement, Signal,
	Styled, View, computed, px, relative, rgb, text, view,
};

use super::{Client, Key, control, delivery, footer_actions, ink, metrics, process, response};
use crate::{
	composer::voice::history::{Conversation, preview, transcript_turns},
	motion::disclosure,
};

pub(super) fn block(
	client: Client,
	call: Rc<Conversation>,
	key: Key,
	expanded: Signal<HashSet<Key>>,
) -> View {
	let title = if call.failed {
		"Voice conversation failed"
	} else if call.text.is_empty() {
		"Voice conversation (awaiting transcript)"
	} else {
		"Voice conversation"
	};
	let id = key.clone();
	let open = computed(move || expanded.with(|keys| keys.contains(&id)));
	let label = text(title)
		.text_size(px(12.5))
		.font_weight(FontWeight::SEMIBOLD)
		.line_height(px(19.))
		.text_color(|| rgb(ink()));
	if call.text.is_empty() {
		return process::divider(view().min_h(px(24.)).justify_center().child(label));
	}
	let header = control(title)
		.h(px(24.))
		.gap(px(6.))
		.accessibility_state(move || AccessibilityState {
			expanded: Some(open.get()),
			..Default::default()
		})
		.label(move || format!("{} voice transcript", if open.get() { "Hide" } else { "Show" }))
		.on_press(move || process::toggle(expanded, &key))
		.child(process::arrow(open))
		.child(label);

	let excerpt = preview(&call.text);
	let detail = call.clone();
	let content = call.clone();
	let actions = footer_actions(client, "Copy voice transcript", move || content.text.clone());
	view()
		.test_id("voice-history-block")
		.w_full()
		.child(process::divider(header))
		.child(disclosure(computed(move || !open.get()), None, move || {
			view().test_id("voice-history-preview").pt(px(6.)).selectable(true).child(
				text(excerpt.clone())
					.text_size(px(12.5))
					.line_height(px(20.))
					.text_color(|| rgb(ink())),
			)
		}))
		.child(disclosure(open, None, move || {
			view().test_id("voice-history-transcript").pt(px(6.)).gap(px(24.)).children(
				transcript_turns(&detail.text).into_iter().map(|(role, speech)| {
					let line = view().selectable(true).child(response(&speech));
					if role == "user" {
						view().self_end().max_w(relative(0.78)).child(delivery::surface(line))
					} else {
						line
					}
				}),
			)
		}))
		.child(view().mt(px(4.)).child(metrics::voice(call.presentation.as_ref(), actions)))
}

#[cfg(test)]
mod tests {
	use decodex_protocol::{AgentSpendDto, AgentVoicePresentation};
	use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};

	struct SavedCall;
	impl Component for SavedCall {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let call = super::Conversation {
				session: "call".into(),
				text: "user: Check the report.\nassistant: I checked it.".into(),
				presentation: Some(AgentVoicePresentation {
					duration_ms: Some(96_240),
					spend: Some(AgentSpendDto {
						usd_micros: 80_200,
						estimated: true,
						partial: false,
						explanation: "Estimated from call time.".into(),
					}),
				}),
				failed: false,
			};
			super::block(
				super::Client::new(),
				call.into(),
				super::Key::Local(1),
				signal(Default::default()),
			)
		}
	}

	#[test]
	fn call_metrics_keep_missing_tokens_unknown_and_explain_the_elapsed_estimate() {
		let mut core = Core::new(ApproxTextEngine, size(px(340.), px(375.)));
		core.mount_root(&Root::new::<SavedCall>(|| ()));
		let initial = core.commit().unwrap();
		let control = |prefix: &str| {
			initial
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::ViewProps { id, props }
						if props
							.accessibility
							.label
							.as_ref()
							.is_some_and(|s| s.starts_with(prefix)) =>
						Some(*id),
					_ => None,
				})
				.unwrap_or_else(|| panic!("Missing {prefix}"))
		};
		let trigger = control("Voice call. Duration 1m 36s. Spend ≈ $0.08.");
		assert!(
			!initial
				.items
				.iter()
				.any(|item| matches!(item, MountItem::Text { text, .. } if text.text == "—"))
		);
		assert!(core.listens(control("Copy voice transcript"), EventKind::Press));
		assert!(core.listens(control("Show voice transcript"), EventKind::Press));
		assert!(core.component_event(trigger, EventKind::Press, &EventPayload::None));
		let details = core.commit().unwrap();
		for value in
			["Token usage has not been reported for this record.", "Estimated from call time."]
		{
			assert!(
				details
					.items
					.iter()
					.any(|item| matches!(item, MountItem::Text {text,..} if text.text == value)),
				"Missing {value}"
			);
		}
	}
}
