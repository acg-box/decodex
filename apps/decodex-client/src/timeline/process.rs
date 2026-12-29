//! Keep the final answer outside the process disclosure, even through a cold history read.
use std::{
	collections::{BTreeMap, HashSet},
	rc::Rc,
};

mod details;
use decodex_protocol::{
	AgentActivityDetailCursor, AgentActivityDetailResult, AgentClient, EntityId, WireText,
};
pub(crate) use details::agents as participant_links;
use nsh_core::prelude::{
	AccessibilityState, Accessible, AnyElement, Element, FluentBuilder, Interactive, IntoElement,
	Memo, ParentElement, ReadSignal, Signal, Styled, View, computed, deg, dynamic, each, px,
	resource, rgb, rgba, signal, text, view, when,
};

use super::{
	Client, caption, control, icon, ink, message, metrics,
	model::{Body, Item, Key, Row},
	motion_ms, muted, reveal, warning,
};

pub(super) fn toggle(expanded: Signal<HashSet<Key>>, key: &Key) {
	expanded.update(|keys| {
		if !close_item(keys, key) {
			keys.insert(key.clone());
		}
	});
}

fn close_item(keys: &mut HashSet<Key>, key: &Key) -> bool {
	if !keys.remove(key) {
		return false;
	}
	if let Key::Native(turn, id) = key {
		keys.remove(&Key::Technical(turn.clone(), id.clone()));
	}
	true
}

pub(crate) fn arrow(open: Memo<bool>) -> View {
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

pub(super) fn divider(header: View) -> View {
	view().w_full().min_w_0().flex_row().items_center().gap(px(12.)).child(header).child(
		view()
			.flex_1()
			.min_w_0()
			.max_w(px(160.))
			.h(px(1.))
			.bg_linear_to_r()
			.gradient_from(move || rgb(ink()).alpha(0.17))
			.gradient_to(move || rgb(ink()).alpha(0.)),
	)
}

fn live_assignment(items: &[Rc<Item>]) -> Option<String> {
	items
		.iter()
		.filter_map(|i| i.activity.as_deref())
		.find(|a| a.detail == "decodex/work_manage" && a.status == "running")
		.map(|a| a.mcp_progress.clone().unwrap_or_else(|| a.label.clone()))
}

fn chat_progress(
	requests: &BTreeMap<String, String>,
	titles: &BTreeMap<String, String>,
	turn: &str,
	expanded: bool,
) -> Option<String> {
	let active = requests.iter().filter(|(_, source)| source.as_str() == turn);
	let count = active.clone().count();
	let label = match count {
		0 => return None,
		1 => "1 chat in progress".into(),
		n => format!("{n} chats in progress"),
	};
	if !expanded && count > 1 {
		return Some(label);
	}
	let names = active.filter_map(|(id, _)| titles.get(id).map(String::as_str)).collect::<Vec<_>>();
	if names.len() == count { Some(format!("{label} ({})", names.join(", "))) } else { Some(label) }
}

pub(super) fn group(
	client: Client,
	row: ReadSignal<Rc<Row>>,
	expanded: Signal<HashSet<Key>>,
	selected_hit: super::find::Selection,
	track: super::Track,
) -> View {
	let key = row.with_untracked(|r| r.key.clone());
	if matches!(key, Key::Tools(..)) {
		return tools(client, row, expanded, selected_hit, track, true);
	}
	let closing = track.fold(&key);
	let open = disclosed(row, expanded);
	let active = computed(move || {
		let Key::Process(turn) = &key else { return None };
		client.snapshot.with(|snapshot| {
			let s = snapshot.as_ref()?;
			chat_progress(&s.active_chat_requests, &s.conversation_titles, &turn.turn, open.get())
		})
	});
	let steps = computed(move || {
		row.with(|r| match &r.body {
			Body::Steps(items) => items.clone(),
			_ => Vec::new(),
		})
	});
	let label = move || {
		if let Some(progress) = active.get() {
			return progress;
		}
		if !open.get()
			&& let Some(progress) = steps.with(|items| live_assignment(items))
		{
			return progress;
		}
		let count = steps.with(Vec::len);
		if count == 1 { "1 step".into() } else { format!("{count} steps") }
	};
	let header = heading(open, expanded, row, label)
		.h(px(20.))
		.py(px(3.))
		.child(text(label).min_w_0().truncate().text_size(px(11.)).line_height(px(14.)));
	let header = divider(header);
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
				move || steps.with(|items| super::batches::nested(items)),
				|item: &Rc<Row>| item.key.clone(),
				move |entry, _| {
					if entry.with_untracked(|r| matches!(r.body, Body::Tools { .. })) {
						tools(client, entry, expanded, selected_hit, track, false)
					} else {
						let item = computed(move || {
							entry.with(|r| match &r.body {
								Body::Message(item) => item.clone(),
								_ => unreachable!("messages have unique native keys"),
							})
						});
						message(client, item, expanded, selected_hit, track)
					}
				},
			))
	}))
}

fn disclosed(row: ReadSignal<Rc<Row>>, expanded: Signal<HashSet<Key>>) -> Memo<bool> {
	// Keep an actual detail the reader opened visible as the live batch
	// becomes history. A batch opened on its own may close with the turn.
	let showing = row.with_untracked(|row| {
		let (Body::Steps(items) | Body::Tools { items, .. }) = &row.body else {
			return None;
		};
		expanded
			.with_untracked(|keys| items.iter().any(|item| keys.contains(&item.key)))
			.then(|| row.key.clone())
	});
	if let Some(key) = showing {
		expanded.update(|keys| {
			keys.insert(key);
		});
	}
	computed(move || expanded.with(|keys| row.with(|row| keys.contains(&row.key))))
}

// An explicit close also ends inspection of the nested output. Otherwise
// scrolling this row out of the list and back would open it again.
fn toggle_group(keys: &mut HashSet<Key>, row: &Row) {
	if !keys.remove(&row.key) {
		keys.insert(row.key.clone());
		return;
	}
	let (Body::Tools { items, .. } | Body::Steps(items)) = &row.body else { return };
	for item in items {
		close_item(keys, &item.key);
		if let Key::Native(turn, id) = &item.key {
			keys.remove(&Key::Tools(turn.clone(), id.clone()));
		}
	}
}

fn heading(
	open: Memo<bool>,
	expanded: Signal<HashSet<Key>>,
	row: ReadSignal<Rc<Row>>,
	label: impl Fn() -> String + 'static,
) -> View {
	control("Process steps")
		.label(move || format!("{} {}", if open.get() { "Hide" } else { "Show" }, label()))
		.accessibility_state(move || AccessibilityState {
			expanded: Some(open.get()),
			..Default::default()
		})
		.gap(px(6.))
		.text_color(move || rgb(muted()))
		.hover(|s| s.text_color(rgb(ink())))
		.on_press(move || row.with_untracked(|r| expanded.update(|keys| toggle_group(keys, r))))
		.child(arrow(open))
}

fn tools(
	client: Client,
	row: ReadSignal<Rc<Row>>,
	expanded: Signal<HashSet<Key>>,
	selected_hit: super::find::Selection,
	track: super::Track,
	live: bool,
) -> View {
	let key = row.with_untracked(|r| r.key.clone());
	let open = disclosed(row, expanded);
	let label = move || {
		row.with(|r| match &r.body {
			Body::Tools { label, items } if !open.get() =>
				live_assignment(items).unwrap_or_else(|| label.clone()),
			Body::Tools { label, .. } => label.clone(),
			_ => String::new(),
		})
	};
	let header = heading(open, expanded, row, label)
		.min_w_0()
		.h(px(24.))
		.py(px(3.))
		.child(text(label).min_w_0().truncate().text_size(px(12.)).line_height(px(18.)));
	let content = reveal::disclosure(open, None, move || {
		view().min_w_0().pl(px(18.)).gap(px(6.)).mt(px(6.)).child(each(
			move || {
				row.with(|row| match &row.body {
					Body::Tools { items, .. } => items.clone(),
					_ => Vec::new(),
				})
			},
			|item: &Rc<Item>| item.key.clone(),
			move |item, _| {
				message(client, computed(move || item.get()), expanded, selected_hit, track)
			},
		))
	});
	let group = view().min_w_0().items_start().child(header).child(content);
	if live {
		track.merge(key, open, group, move |item| {
			message(client, item, expanded, selected_hit, track)
		})
	} else {
		group
	}
}

fn symbol(activity: Option<&decodex_protocol::AgentActivityDto>) -> &'static str {
	let Some(a) = activity else { return "document" };
	match a.kind.as_str() {
		"commandExecution" => super::step_labels::command_icon(a),
		"webSearch" => "activity-search",
		"fileChange" => "activity-edit",
		"mcpToolCall" | "dynamicToolCall" | "collabAgentToolCall" | "subAgentActivity" => "agents",
		_ => "document",
	}
}

fn step_status<'a>(kind: &str, status: &'a str) -> (&'a str, bool) {
	// A nonzero exit belongs to one command. Only the turn boundary knows
	// whether the request failed.
	if kind == "commandExecution" && status == "failed" {
		return ("Command failed", false);
	}
	(readable_status(status), matches!(status, "failed" | "declined" | "interrupted"))
}

fn readable_status(status: &str) -> &str {
	match status {
		"declined" => "Declined",
		"failed" => "Failed",
		"running" | "inProgress" => "Running",
		"waiting" => "Waiting",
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
	let named =
		activity.and_then(|a| super::step_labels::subagent_label(a, item.collaboration.as_deref()));
	let label = named.as_deref().unwrap_or_else(|| {
		match activity.map(super::step_labels::activity_title) {
			Some(label) if !label.is_empty() => label,
			_ if !item.label.is_empty() => &item.label,
			_ => "Tool result",
		}
	});
	let status = activity.map_or("", |a| a.status.as_str());
	let (status_label, alert) = step_status(activity.map_or("", |a| a.kind.as_str()), status);
	let color = if alert { warning() } else { muted() };
	let running = matches!(status, "running" | "inProgress" | "waiting");
	let glyph = symbol(activity);
	let mut details = Vec::<String>::new();
	if let Some(call) = item.collaboration.as_deref() {
		details.extend(crate::work::creation_label(call));
		details.extend(crate::work::message_note(call).map(str::to_owned));
	}
	if let Some(a) = activity {
		if !a.detail.is_empty()
			&& a.detail != label
			&& status != "unreported"
			&& named.is_none()
			&& !(a.kind == "sleep" && a.duration_ms.is_some())
		{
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
	let heading = match progress {
		Some(progress) if activity.is_some_and(|a| a.detail == "decodex/work_manage") => progress,
		Some(progress) => format!("{label} ({progress})"),
		None => label.to_string(),
	};
	let lines = activity.and_then(|a| a.retained_output_lines);
	let subagent = activity.is_some_and(|a| a.kind == "subAgentActivity");
	// The duration of a start or finish event is not the duration of the child task.
	let elapsed =
		activity.filter(|_| !subagent).and_then(|a| a.duration_ms).map(metrics::activity_elapsed);
	let source = detail_source(item);
	let expandable = source.is_some() || !details.is_empty();
	let assignment = if subagent { super::assignment_label(&item.text) } else { "" };
	let mut row = if !expandable {
		view().flex_row().items_center()
	} else {
		let accessible = if !assignment.is_empty() {
			format!("{heading} {assignment}")
		} else {
			elapsed.as_ref().map_or_else(|| heading.clone(), |time| format!("{heading} ({time})"))
		};
		control(&accessible)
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
				.when(assignment.is_empty(), |t| t.flex_1())
				.min_w_0()
				.truncate()
				.text_color(|| rgb(ink()))
				.text_size(px(12.))
				.line_height(px(18.)),
		)
		.when(!assignment.is_empty(), |v| {
			v.child(caption(assignment).flex_1().min_w_0().truncate())
		});
	if !matches!(status, "completed" | "recorded" | "") {
		row = row.child(caption(status_label).text_color(rgb(color)));
	}
	if let Some(n) = lines {
		row = row.child(when(move || !open.get(), move || caption(format!("Output lines ({n})"))));
	}
	if let Some(elapsed) = elapsed {
		row = row.child(caption(elapsed).tabular_nums());
	}
	if !expandable {
		return row;
	}
	view().min_w_0().child(row.child(arrow(open))).child(tool_detail(
		client,
		item,
		expanded,
		open,
		source,
		details.join("\n"),
	))
}

fn tool_detail(
	client: Client,
	item: &Item,
	expanded: Signal<HashSet<Key>>,
	open: Memo<bool>,
	source: Option<(String, WireText, WireText)>,
	detail: String,
) -> View {
	let metadata = item.activity.clone();
	let recipients = item
		.collaboration
		.as_ref()
		.map(|call| call.receiver_thread_ids.clone())
		.unwrap_or_default();
	reveal::disclosure(open, None, move || {
		let markdown = metadata
			.as_ref()
			.is_some_and(|a| matches!(a.kind.as_str(), "subAgentActivity" | "collabAgentToolCall"));
		view().ml(px(24.)).mt(px(4.)).rounded(px(8.)).bg(rgba(0x8090ab12)).child(
			crate::motion::scroll().max_h(px(280.)).child(
				view()
					.min_w_0()
					.w_full()
					.p(px(10.))
					.gap(px(8.))
					.when(!detail.is_empty(), |body| body.child(output(detail.clone())))
					.when_some(source.clone(), |body, source| {
						body.child(read_output(client, None, source.clone(), markdown)).when_some(
							metadata.clone(),
							|body, data| {
								body.child(details::references(
									client,
									source,
									&data,
									&recipients,
									expanded,
								))
							},
						)
					}),
			),
		)
	})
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

pub(crate) fn read_output(
	client: Client,
	owner: Option<String>,
	(thread, turn, item): (String, WireText, WireText),
	markdown: bool,
) -> AnyElement {
	// The service owns item lookup and validates each cursor against the exact filtered text.
	// The disclosure owns this read. Closing it or recycling the cell disposes the subscription.
	let cursors = signal(Vec::<AgentActivityDetailCursor>::new());
	let binding = computed(move || {
		let work = owner.clone().or_else(|| client.selected.get())?;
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
				let content =
					if markdown { super::response(&text) } else { output(text).into_element() };
				view().gap(px(4.)).child(content).child(buttons)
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

#[cfg(test)]
mod tests {
	use super::{
		super::model::{Kind, Turn},
		*,
	};

	#[test]
	fn steps_keep_the_active_chat_names_when_expanded() {
		let requests = [
			("pier".into(), "outing".into()),
			("picnic".into(), "outing".into()),
			("library".into(), "story".into()),
		]
		.into();
		let titles = [
			("pier".into(), "Harbor".into()),
			("picnic".into(), "Orchard".into()),
			("library".into(), "Books".into()),
		]
		.into();
		let label = |turn, open| chat_progress(&requests, &titles, turn, open);
		assert_eq!(label("outing", false).as_deref(), Some("2 chats in progress"));
		assert_eq!(label("outing", true).as_deref(), Some("2 chats in progress (Orchard, Harbor)"));
		assert_eq!(label("story", false).as_deref(), Some("1 chat in progress (Books)"));
		assert_eq!(
			chat_progress(&requests, &BTreeMap::new(), "story", true).as_deref(),
			Some("1 chat in progress")
		);
		assert_eq!(label("earlier", true), None);
	}

	#[test]
	fn failed_commands_do_not_announce_an_entire_task_failure() {
		assert_eq!(step_status("commandExecution", "failed"), ("Command failed", false));
		assert_eq!(step_status("commandExecution", "declined"), ("Declined", true));
		assert_eq!(step_status("mcpToolCall", "failed"), ("Failed", true));
	}

	#[test]
	fn closing_a_command_clears_only_its_own_technical_details() {
		crate::client::tests::run(|_| {
			let turn = Turn { thread: "alpha".into(), turn: "first".into() };
			let command = Key::Native(turn.clone(), "one".into());
			let detail = Key::Technical(turn.clone(), "one".into());
			let other = Key::Technical(turn, "two".into());
			let keys = signal(HashSet::from([other.clone()]));
			toggle(keys, &command);
			toggle(keys, &detail);
			assert!(keys.get().contains(&detail));
			toggle(keys, &command);
			assert_eq!(keys.get(), HashSet::from([other.clone()]));
			toggle(keys, &command);
			assert_eq!(keys.get(), HashSet::from([command, other]));
		});
	}

	#[test]
	fn closing_a_group_stays_closed_after_list_recycling_without_touching_other_turns() {
		let turn = Turn { thread: "alpha".into(), turn: "first".into() };
		let id = Key::Native(turn.clone(), "one".into());
		let batch = Key::Tools(turn.clone(), "one".into());
		let detail = Key::Technical(turn.clone(), "one".into());
		let other = Key::Native(Turn { turn: "next".into(), ..turn.clone() }, "one".into());
		let group = Row {
			key: Key::Process(turn),
			compact: false,
			body: Body::Steps(vec![Rc::new(Item::new(id.clone(), Kind::Tool, ""))]),
		};
		let mut keys = HashSet::from([group.key.clone(), batch, id, detail, other.clone()]);
		toggle_group(&mut keys, &group);
		assert_eq!(keys, HashSet::from([other.clone()]));
		toggle_group(&mut keys, &group);
		assert_eq!(keys, HashSet::from([other, group.key]));
	}
}
