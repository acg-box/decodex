//! Keep the final answer outside the process disclosure, even through a cold history read.
use std::{collections::HashSet, rc::Rc};

use decodex_protocol::{
	AgentActivityDetailCursor, AgentActivityDetailResult, AgentClient, EntityId, WireText,
};
use nsh_core::prelude::{
	AccessibilityState, Accessible, AnyElement, Element, FluentBuilder, Interactive, Memo,
	ParentElement, ReadSignal, Signal, Styled, View, computed, deg, dynamic, each, px, resource,
	rgb, rgba, signal, text, view, when,
};

use super::{
	Client, caption, control, icon, ink, message, metrics,
	model::{Body, Item, Key, Row},
	motion_ms, muted, reveal, warning,
};

pub(super) fn toggle(expanded: Signal<HashSet<Key>>, key: &Key) {
	expanded.update(|keys| {
		if !keys.remove(key) {
			keys.insert(key.clone());
		}
	});
}

fn arrow(open: Memo<bool>) -> View {
	view()
		.size(px(12.))
		.items_center()
		.justify_center()
		.transition_transform()
		.ease_out()
		.duration(motion_ms)
		.rotate(move || deg(if open.get() { 0. } else { -90. }))
		.child(icon("chevron-down", 10., muted))
}

pub(super) fn group(
	client: Client,
	row: ReadSignal<Rc<Row>>,
	expanded: Signal<HashSet<Key>>,
	selected_hit: Memo<Option<Key>>,
	track: super::Track,
) -> View {
	let key = row.with_untracked(|r| r.key.clone());
	let closing = track.fold(&key);
	let tools = matches!(key, Key::Tools(..));
	let open = computed(move || expanded.with(|keys| row.with(|r| keys.contains(&r.key))));
	let steps = computed(move || {
		row.with(|r| match &r.body {
			Body::Steps(items) => items.clone(),
			_ => Vec::new(),
		})
	});
	let label = move || {
		let count = steps.with(Vec::len);
		if tools {
			format!("Tool calls ({count})")
		} else if count == 1 {
			"1 step".into()
		} else {
			format!("{count} steps")
		}
	};
	let header = control("Process steps")
		.label(move || format!("{} {}", if open.get() { "Hide" } else { "Show" }, label()))
		.accessibility_state(move || AccessibilityState {
			expanded: Some(open.get()),
			..Default::default()
		})
		.h(px(20.))
		.gap(px(6.))
		.py(px(3.))
		.text_color(move || rgb(muted()))
		.hover(|s| s.text_color(rgb(ink())))
		.on_press(move || toggle(expanded, &key))
		.child(arrow(open))
		.child(text(label).text_size(px(11.)).line_height(px(14.)));
	let header = view()
		.w_full()
		.min_w_0()
		.h(px(20.))
		.flex_row()
		.items_center()
		.gap(px(12.))
		.child(header)
		.child(
			view()
				.flex_1()
				.min_w_0()
				.max_w(px(160.))
				.h(px(1.))
				.bg_linear_to_r()
				.gradient_from(move || rgb(ink()).alpha(0.17))
				.gradient_to(move || rgb(ink()).alpha(0.)),
		);
	let header = if let Some(phase) = closing {
		view()
			.h(move || px(20. * phase.get()))
			.opacity(move || phase.get())
			.overflow_hidden()
			.child(header.flex_none())
	} else {
		header
	};
	view().min_w_0().child(header).child(reveal::disclosure(open, closing, move || {
		view()
			.min_w_0()
			.mt(px(6.))
			.pl(px(15.))
			.gap(px(6.))
			.border_l(px(1.))
			.border_color(rgba(0x8090ab33))
			.child(each(
				move || steps.get(),
				|item: &Rc<Item>| item.key.clone(),
				move |item, _| {
					message(client, computed(move || item.get()), expanded, selected_hit, track)
				},
			))
	}))
}

fn symbol(kind: &str, label: &str) -> &'static str {
	match (kind, label) {
		("commandExecution", "File read" | "File listing") => "document",
		("commandExecution", "File search") | ("webSearch", _) => "activity-search",
		("commandExecution", _) => "activity-command",
		("fileChange", _) => "activity-edit",
		("mcpToolCall" | "dynamicToolCall" | "collabAgentToolCall" | "subAgentActivity", _) =>
			"agents",
		_ => "document",
	}
}

fn readable_status(status: &str) -> &str {
	match status {
		"declined" => "Declined",
		"failed" => "Failed",
		"running" | "inProgress" => "Running",
		"exited" => "Exited",
		"interrupted" => "Interrupted",
		"completed" => "Completed",
		"unreported" => "Status unavailable",
		other => other,
	}
}

pub(super) fn activity(client: Client, item: &Item, expanded: Signal<HashSet<Key>>) -> View {
	let key = item.key.clone();
	let owner = key.clone();
	let open = computed(move || expanded.with(|keys| keys.contains(&owner)));
	let activity = item.activity.as_deref();
	let label = match activity {
		Some(a) if a.label == "Using tool" && !a.detail.is_empty() => a.detail.as_str(),
		Some(a) if !a.label.is_empty() => a.label.as_str(),
		_ if !item.label.is_empty() => &item.label,
		_ => "Tool result",
	};
	let status = activity.map_or("", |a| a.status.as_str());
	let color =
		if matches!(status, "failed" | "declined" | "interrupted") { warning() } else { muted() };
	let running = matches!(status, "running" | "inProgress");
	let glyph = symbol(activity.map_or("", |a| a.kind.as_str()), label);
	let mut details = Vec::<String>::new();
	if let Some(a) = activity {
		if !a.detail.is_empty() && a.detail != label && status != "unreported" {
			details.push(a.detail.clone());
		}
		if let Some(plugin) = &a.plugin_id {
			details.push(format!("Plugin ({plugin})"));
		}
	}
	if !item.text.is_empty() && item.text != label && !details.contains(&item.text) {
		details.push(item.text.clone());
	}
	let progress = activity.and_then(|a| a.mcp_progress.clone()).filter(|_| running);
	let heading =
		progress.map_or_else(|| label.to_string(), |progress| format!("{label} ({progress})"));
	let lines = activity.and_then(|a| a.retained_output_lines);
	let source = detail_source(item);
	let expandable = source.is_some() || !details.is_empty();
	let mut row = if !expandable {
		view().flex_row().items_center()
	} else {
		control(label)
			.accessibility_state(move || AccessibilityState {
				expanded: Some(open.get()),
				..Default::default()
			})
			.on_press(move || toggle(expanded, &key))
	};
	row = row
		.w_full()
		.min_w_0()
		.min_h(px(24.))
		.gap(px(8.))
		.py(px(3.))
		.child(
			view()
				.w(px(16.))
				.items_center()
				.justify_center()
				.when(running && !crate::settings::reduced_motion(), |v| v.animate_pulse())
				.child(icon(glyph, 12., color)),
		)
		.child(
			text(heading)
				.flex_1()
				.min_w_0()
				.truncate()
				.text_color(|| rgb(ink()))
				.text_size(px(12.))
				.line_height(px(18.)),
		);
	if !matches!(status, "completed" | "") {
		row = row.child(caption(readable_status(status)).text_color(rgb(color)));
	}
	if let Some(n) = lines {
		row = row.child(when(move || !open.get(), move || caption(format!("Output lines ({n})"))));
	}
	if let Some(ms) = activity.and_then(|a| a.duration_ms) {
		row = row.child(caption(metrics::duration(ms)).tabular_nums());
	}
	if !expandable {
		return row;
	}
	let detail = details.join("\n");
	view().min_w_0().child(row.child(arrow(open))).child(reveal::disclosure(
		open,
		None,
		move || {
			view()
				.ml(px(24.))
				.mt(px(4.))
				.p(px(9.))
				.gap(px(6.))
				.rounded(px(8.))
				.bg(rgba(0x8090ab12))
				.when(!detail.is_empty(), |body| body.child(output(detail.clone())))
				.when_some(source.clone(), |body, source| body.child(read_output(client, source)))
		},
	))
}

fn output(value: String) -> View {
	view().selectable(true).child(
		text(value)
			.font_family(crate::settings::code_font_family)
			.allow_font_scaling(false)
			.text_size(move || px(crate::settings::code_font_size()))
			.line_height(move || px((crate::settings::code_font_size() * 1.5).max(18.)))
			.text_color(|| rgb(ink())),
	)
}

fn detail_source(item: &Item) -> Option<(String, WireText, WireText)> {
	let Key::Native(turn, id) = &item.key else { return None };
	let activity = item.activity.as_ref()?;
	if !matches!(
		activity.kind.as_str(),
		"commandExecution"
			| "sleep"
			| "fileChange"
			| "mcpToolCall"
			| "dynamicToolCall"
			| "webSearch"
			| "functionCallOutput"
			| "imageView"
			| "imageGeneration"
			| "subAgentActivity"
			| "collabAgentToolCall"
	) || activity.turn_id != turn.turn
		|| &activity.item_id != id
	{
		return None;
	}
	Some((turn.thread.clone(), WireText::new(&turn.turn).ok()?, WireText::new(id).ok()?))
}

fn read_output(client: Client, (thread, turn, item): (String, WireText, WireText)) -> AnyElement {
	// The service owns item lookup and validates each cursor against the exact filtered text.
	// The disclosure owns this read. Closing it or recycling the cell disposes the subscription.
	let cursors = signal(Vec::<AgentActivityDetailCursor>::new());
	let binding = computed(move || {
		let work = client.selected.get()?;
		let snapshot = client.snapshot.get()?;
		let active = snapshot.work_items.iter().find(|w| w.id == work)?;
		if !client.connected.get() || active.codex_thread_id.as_ref() != Some(&thread) {
			return None;
		}
		Some((
			EntityId::new(work).ok()?,
			snapshot.runtime_source.clone()?,
			client.timeline_mode.get(),
		))
	});
	let detail = resource(
		move || {
			let (owner, _, _) = binding.get()?;
			Some((
				client.profile.get()?,
				owner,
				turn.clone(),
				item.clone(),
				cursors.with(|v| v.last().cloned()),
			))
		},
		|(profile, owner, turn, item, cursor), _| async move {
			crate::background(async move {
				AgentClient::new(profile).activity_detail(owner, turn, item, cursor).await
			})
			.await
			.map_err(|_| ())?
			.map_err(|_| ())
		},
	);
	dynamic(move || {
		if binding.get().is_none() {
			return view().child(caption("The original conversation is unavailable."));
		}
		if detail.loading() {
			return view().child(caption("Loading tool output…"));
		}
		match detail.get().filter(|_| detail.error().is_none()) {
			Some(AgentActivityDetailResult::Available { text, next, .. }) => {
				let mut buttons = view().flex_row().items_center().gap(px(8.));
				if !cursors.with(Vec::is_empty) {
					buttons = buttons.child(
						control("Previous output")
							.h(px(24.))
							.px(px(6.))
							.on_press(move || {
								cursors.update(|items| {
									items.pop();
								})
							})
							.child(caption("Previous output")),
					);
				}
				if let Some(next) = next {
					buttons = buttons.child(
						control("Next output")
							.h(px(24.))
							.px(px(6.))
							.on_press(move || cursors.update(|items| items.push(next.clone())))
							.child(caption("Next output")),
					);
				}
				view().gap(px(4.)).child(output(text)).child(buttons)
			},
			_ => view()
				.flex_row()
				.items_center()
				.gap(px(8.))
				.child(caption("Tool output is unavailable."))
				.child(
					control("Try again")
						.px(px(6.))
						.h(px(24.))
						.on_press(move || detail.refetch())
						.child(caption("Try again")),
				),
		}
	})
}
