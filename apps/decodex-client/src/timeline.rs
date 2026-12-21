//! Virtualized reading plane. NSH owns end following, row measurement and text selection.
mod cloudlet;
mod find;
mod math;
mod mermaid;
pub(crate) mod metrics;
mod model;
mod pages;
mod process;
pub(crate) use pages::{Mode, receive};
mod rich_text;

use std::{collections::HashSet, rc::Rc, time::Duration};

use decodex_protocol::{AgentDispatchStateDto, AgentHistoryResult};
use nsh_core::prelude::{
	AccessibilityRole, Accessible, ClipboardWrite, Element, FluentBuilder, FontWeight, Interactive,
	IntoElement, ListLayout, Memo, ParentElement, ReadSignal, ScrollEvent, Scrollable, Signal,
	Styled, Text, View, computed, dynamic, each, element_ref, list, px, relative, rgb, rgba,
	screen_reader, set_clipboard_text, set_interval, set_timeout, signal, spawn, text, untracked,
	view, when,
};

use crate::{
	Client,
	composer::voice,
	icon,
	settings::{ink, muted},
};
pub(crate) use metrics::compact;
use model::{Body, Item, Key, Kind, Row, Saved, Turn};
pub(crate) use rich_text::response;

fn warning() -> u32 {
	if crate::dark() { 0xffab9f } else { 0xae3326 }
}

fn motion_ms() -> f32 {
	if crate::settings::reduced_motion() { 0. } else { 180. }
}

fn caption(label: impl Into<String>) -> Text {
	text(label.into()).text_size(px(11.)).line_height(px(16.)).text_color(rgb(muted()))
}

fn control(label: &str) -> View {
	view()
		.role(AccessibilityRole::Button)
		.label(label.to_owned())
		.focusable(true)
		.cursor_pointer()
		.flex_row()
		.items_center()
		.justify_center()
		.rounded(px(6.))
		.transition_colors()
		.duration(motion_ms)
		.ease_out()
		.hover(|s| s.bg(rgba(if crate::dark() { 0xffffff10 } else { 0x252c390f })))
		.active(|s| s.bg(rgba(0x8090ab33)))
		.focus_visible(|s| s.bg(rgba(0x8090ab33)))
}

fn action(label: &'static str) -> View {
	control(label)
		.w(px(20.))
		.h(px(24.))
		.tooltip(view().px(px(8.)).py(px(5.)).child(text(label).text_size(px(12.))))
}

pub(crate) fn panel(client: Client) -> impl IntoElement {
	// Disclosure state, selections and tool detail reads belong to an exact source.
	let owner = computed(move || {
		let selected = client.selected.get();
		let snapshot = client.snapshot.get();
		let runtime = snapshot.as_ref().and_then(|s| s.runtime_source.clone());
		let thread = snapshot.as_ref().and_then(|s| {
			s.work_items
				.iter()
				.find(|work| Some(&work.id) == selected.as_ref())?
				.codex_thread_id
				.clone()
		});
		let account = client.timeline_mode.with(|mode| mode.account().cloned());
		(selected, runtime, thread, account)
	});
	view().flex_1().min_h_0().min_w_0().child(dynamic(move || {
		let (selected, ..) = owner.get();
		let key = selected.clone().unwrap_or_default();
		untracked(move || conversation(client, selected).key(key))
	}))
}

type Current = Option<(Option<String>, AgentDispatchStateDto, Option<String>)>;

fn projected(
	client: Client,
	saved: Memo<Rc<Saved>>,
	source: Memo<Current>,
	thread: Memo<String>,
) -> Memo<Vec<Rc<Row>>> {
	computed(move || {
		let history = client.history.get();
		let pending = client.pending.get();
		let fallback = match history.as_deref() {
			Some(AgentHistoryResult::Available { live, .. }) => live.as_slice(),
			_ => &[],
		};
		// Both reads report complete sets of drafts. Mixing them can resurrect old commentary.
		let live = client.live.get();
		let active = source.get().and_then(|(_, _, active)| active);
		let drafts = if live.is_empty()
			|| active.as_ref().is_some_and(|turn| {
				!live.iter().any(|message| &message.turn_id == turn)
					&& fallback.iter().any(|message| &message.turn_id == turn)
			}) {
			fallback
		} else {
			live.as_slice()
		};
		saved.get().project(&thread.get(), drafts, pending.as_deref())
	})
}

fn status(
	client: Client,
	saved: Memo<Rc<Saved>>,
	source: Memo<Current>,
) -> Memo<Option<(&'static str, Option<i64>)>> {
	computed(move || {
		let (thread, dispatch, active) = source.get()?;
		match dispatch {
			AgentDispatchStateDto::Dispatching => Some(("Sending…", None)),
			AgentDispatchStateDto::Unknown =>
				Some(("Delivery is unconfirmed. Check the conversation before resending.", None)),
			AgentDispatchStateDto::Running => {
				if let (Some(thread), Some(turn)) = (thread, active.clone())
					&& saved.with(|saved| saved.closed.contains(&Turn { thread, turn }))
				{
					return None;
				}
				let buffering = client.timeline.with(|pages| {
					pages.last().is_some_and(|page| page.safety_buffering_turn_id.is_some())
				});
				let start = client.timeline.with(|pages| {
					let turn = active.as_deref()?;
					pages.iter().rev().find_map(|page| {
						page.entries.iter().rev().find_map(|entry| match &entry.content {
							decodex_protocol::AgentTimelineContent::TurnBoundary {
								turn_id,
								started_at_micros: Some(t),
								..
							} if turn_id == turn
								&& *t > 0
								&& page
									.source_threads
									.get(&entry.position)
									.is_none_or(|thread| thread == &page.thread_id) =>
								Some(*t),
							_ => None,
						})
					})
				});
				Some((if buffering { "Checking the response…" } else { "Working" }, start))
			},
			AgentDispatchStateDto::Idle => None,
		}
	})
}

fn conversation(client: Client, selected: Option<String>) -> View {
	let older = signal(None);
	let history = pages::local_history(client, older);
	let saved = computed(move || {
		Rc::new(Saved::read(
			&client.timeline.get(),
			history.get().as_deref(),
			voice::active_session(client).as_deref(),
		))
	});
	let source = computed(move || {
		let snapshot = client.snapshot.get()?;
		let work = snapshot.work_items.iter().find(|work| Some(&work.id) == selected.as_ref())?;
		Some((work.codex_thread_id.clone(), work.dispatch_state, work.active_turn_id.clone()))
	});
	let thread = computed(move || {
		client
			.timeline
			.with(|pages| pages.last().map(|page| page.thread_id.clone()))
			.or_else(|| source.get().and_then(|(thread, _, _)| thread))
			.unwrap_or_default()
	});
	let rows = projected(client, saved, source, thread);
	let busy = status(client, saved, source);
	let expanded = signal(HashSet::<Key>::new());
	let speech = computed(move || voice::captions(client));
	let tail = computed(move || busy.get().is_some() || speech.with(|lines| !lines.is_empty()));
	let target = element_ref();
	let selected_hit = find::selected(client, rows, expanded, target);
	let away = signal(false);
	let transcript = list(
		move || rows.with(Vec::len) + usize::from(tail.get()),
		move |at| {
			// A recycled native cell can change identity. Keep the Markdown view and its selection
			// only while the exact source key stays the same.
			view()
				.w_full()
				.items_center()
				.child(each(
					move || {
						rows.with(|all| {
							all.get(at.index()).cloned().into_iter().collect::<Vec<_>>()
						})
					},
					|row: &Rc<Row>| row.key.clone(),
					move |row, _| {
						reading_row(client, row, expanded, selected_hit, move || at.index() == 0)
					},
				))
				// The native footer slot mounts before virtualized cells. A keyed final row keeps
				// captions and work status after the reply in the accessibility tree as well.
				.child(when(
					move || tail.get() && at.index() == rows.with(Vec::len),
					move || {
						view()
							.w_full()
							.items_center()
							.child(dynamic(move || captions(speech.get())))
							.child(dynamic(move || busy.get().map(working)))
					},
				))
		},
	)
	.flex_1()
	.min_h_0()
	.min_w_0()
	.element_ref(&target)
	.initial_scroll_at_end()
	.follow_end(px(24.))
	.follow_end_animated(move || !crate::settings::reduced_motion())
	.estimated_item_size(px(88.))
	.content_padding_x(px(16.))
	.content_padding_y(px(16.))
	.key_at(move |index| {
		rows.with(|items| items.get(index).map_or(Key::LiveStatus, |item| item.key.clone()))
	})
	.on_scroll(move |scroll: &ScrollEvent| {
		away.set(scroll.content_size.height.0 - scroll.size.height.0 - scroll.offset.y.0 > 60.);
	})
	.header(dynamic(move || {
		if client.timeline.with(|pages| pages.is_empty())
			&& let Some(button) = pages::local_button(client, older, history.get())
		{
			view().items_center().child(button)
		} else {
			header(client, &saved.get())
		}
	}));
	view()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.relative()
		.child(transcript)
		.child(when(
			move || rows.with(Vec::is_empty) && !tail.get() && !voice::live(client),
			move || dynamic(move || empty(client)),
		))
		.child(when(away, move || {
			control("Jump to latest message")
				.absolute()
				.self_center()
				.bottom(px(8.))
				.size(px(30.))
				.rounded_full()
				.shadow_sm()
				.bg(rgba(if crate::dark() { 0x343944f6 } else { 0xfffffff6 }))
				.border(px(0.5))
				.border_color(rgba(0x8090ab44))
				.on_press(move || target.scroll_to_end(!crate::settings::reduced_motion()))
				.child(icon("arrow-down", 14., ink()))
		}))
}

fn empty(client: Client) -> View {
	let mut area = view().absolute().inset_0().items_center().justify_center().gap(px(8.));
	if let Some(id) = client.selected.get() {
		match (client.history.get().as_deref(), client.timeline_mode.get()) {
			(Some(AgentHistoryResult::Unavailable), _) | (Some(_), Mode::Fallback(_)) => {
				return area.child(caption("Conversation history is unavailable.")).child(
					control("Try again")
						.px(px(10.))
						.h(px(26.))
						.on_press(move || client.refresh())
						.child(text("Try again").text_size(px(12.)).text_color(rgb(ink()))),
				);
			},
			(None, _) if client.timeline.with(|pages| pages.is_empty()) =>
				return area.child(caption("Loading conversation…")),
			_ => {},
		}
		let personal = client.snapshot.with(|snapshot| {
			snapshot.as_ref().is_some_and(|s| s.assistant.agent_id.as_ref() == Some(&id))
		});
		area = area.child(
			text(if personal { "What’s next?" } else { "What would you like to do?" })
				.font_weight(FontWeight::SEMIBOLD)
				.text_size(px(20.))
				.text_color(rgb(ink())),
		);
	}
	area
}

fn header(client: Client, saved: &Saved) -> View {
	let row = view().items_center();
	if let Some(cursor) = saved.cursor.clone() {
		row.child(
			control("Show earlier messages")
				.h(px(28.))
				.px(px(10.))
				.gap(px(6.))
				.on_press(move || client.older(&cursor))
				.child(icon("restore", 12., muted()))
				.child(caption("Show earlier messages")),
		)
	} else if matches!(client.timeline_mode.get(), Mode::Summary(_)) {
		row.child(caption("Only recent messages are available."))
	} else if let Mode::Fallback(reason) = client.timeline_mode.get()
		&& !saved.rows.is_empty()
	{
		row.child(caption(reason))
	} else if saved.limited {
		row.child(caption("Only part of this conversation is available."))
	} else {
		row
	}
}

fn captions(lines: Vec<(String, &'static str, String)>) -> Vec<View> {
	lines
		.into_iter()
		.map(|(key, role, value)| {
			let user = role == "user";
			view()
				.key(key)
				.w_full()
				.max_w(px(880.))
				.mt(px(20.))
				.gap(px(4.))
				.child(caption(if user { "You" } else { "Assistant" }))
				.child(text(value).text_size(px(12.5)).line_height(px(20.)).text_color(rgb(ink())))
		})
		.collect()
}

fn working((status, started): (&'static str, Option<i64>)) -> View {
	view()
		.test_id("pixel-work-status")
		.role(AccessibilityRole::Status)
		.label(status)
		.w_full()
		.max_w(px(880.))
		.min_h(px(24.))
		.mt(px(4.))
		.gap(px(6.))
		.flex_row()
		.items_center()
		.child(cloudlet::indicator())
		.child(text(status).text_size(px(12.)).line_height(px(18.)).text_color(rgb(muted())))
		.when_some(started, |row, started| {
			let elapsed = move || {
				let now = std::time::SystemTime::now()
					.duration_since(std::time::UNIX_EPOCH)
					.unwrap_or_default();
				let seconds = now.saturating_sub(Duration::from_micros(started as u64)).as_secs();
				metrics::duration(seconds.saturating_mul(1000))
			};
			let value = signal(elapsed());
			set_interval(Duration::from_secs(1), move || value.set(elapsed()));
			row.child(
				text(move || value.get())
					.tabular_nums()
					.text_size(px(12.))
					.line_height(px(18.))
					.text_color(rgb(muted())),
			)
		})
}

fn reading_row(
	client: Client,
	row: ReadSignal<Rc<Row>>,
	expanded: Signal<HashSet<Key>>,
	selected_hit: Memo<Option<Key>>,
	first: impl Fn() -> bool + 'static,
) -> View {
	let initial = row.get_untracked();
	let container = view().w_full().min_w_0().max_w(px(880.)).group_named("reply").pt(move || {
		px(if first() {
			0.
		} else if row.with(|r| r.compact) {
			6.
		} else {
			24.
		})
	});
	match &initial.body {
		Body::Steps(_) => container.child(process::group(client, row, expanded, selected_hit)),
		Body::Message(_) => {
			let item = computed(move || {
				row.with(|r| match &r.body {
					Body::Message(item) => item.clone(),
					Body::Steps(_) => unreachable!("a process has its own key"),
				})
			});
			container.child(message(client, item, expanded, selected_hit))
		},
	}
}

fn message(
	client: Client,
	item: Memo<Rc<Item>>,
	expanded: Signal<HashSet<Key>>,
	selected_hit: Memo<Option<Key>>,
) -> View {
	let highlight = move || selected_hit.with(|hit| item.with(|i| Some(&i.key) == hit.as_ref()));
	view()
		.min_w_0()
		.rounded(px(6.))
		.bg(move || rgba(if highlight() { 0xffbc4240 } else { 0x00000000 }))
		.child(message_body(client, item, expanded))
}

fn message_body(client: Client, item: Memo<Rc<Item>>, expanded: Signal<HashSet<Key>>) -> View {
	let initial = item.get_untracked();
	if initial.voice.is_some() {
		return view().child(dynamic(move || {
			let call = item.get().voice.clone()?;
			let key = item.with_untracked(|i| i.key.clone());
			Some(voice::history::block(
				client,
				call,
				move || expanded.with(|keys| item.with(|i| keys.contains(&i.key))),
				move || process::toggle(expanded, &key),
			))
		}));
	}
	let user = matches!(initial.kind, Kind::User | Kind::Task);
	let mut body = view().min_w_0().gap(px(4.)).when(user, |v| {
		v.self_end()
			.max_w(px(520.))
			.px(px(14.))
			.py(px(7.))
			.rounded(px(14.))
			.bg(rgba(if crate::dark() { 0x394654ff } else { 0x486da015 }))
	});
	if initial.kind == Kind::Task {
		body = body.child(caption("Task input"));
	} else if initial.kind == Kind::Plan {
		body = body.child(caption(if initial.label.is_empty() {
			"Proposed plan"
		} else {
			initial.label.as_str()
		}));
	} else if !initial.label.is_empty() && initial.kind != Kind::Tool {
		body = body.child(caption(&initial.label));
	}
	let attachments = computed(move || item.with(|i| i.attachments.clone()));
	body = body.child(dynamic(move || {
		attachments
			.get()
			.into_iter()
			.map(|name| {
				view()
					.flex_row()
					.items_center()
					.gap(px(6.))
					.min_h(px(24.))
					.child(icon("document", 13., muted()))
					.child(caption(name))
			})
			.collect::<Vec<_>>()
	}));
	body = match initial.kind {
		Kind::User | Kind::Task => body.selectable(true).child(
			text(move || item.with(|i| i.text.clone()))
				.text_size(px(12.5))
				.line_height(px(20.))
				.text_color(rgb(ink())),
		),
		Kind::Answer | Kind::Plan | Kind::Reasoning | Kind::Comment =>
			body.child(rich_text::live_response(
				move || item.with(|i| i.text.clone()),
				move || item.with(|i| i.streaming),
				client,
			)),
		Kind::Tool => body.child(dynamic(move || process::activity(client, &item.get(), expanded))),
		Kind::Notice | Kind::Error => body.selectable(true).child(
			text(move || item.with(|i| i.text.clone()))
				.text_size(px(12.))
				.line_height(px(18.))
				.text_color(rgb(if initial.kind == Kind::Error { warning() } else { muted() })),
		),
	};
	body = body
		.child(when(move || item.with(|i| i.truncated), || caption("History preview shortened.")));
	if initial.kind == Kind::Answer {
		let metrics = computed(move || item.with(|item| item.metrics.clone()));
		body = body.child(dynamic(move || metrics.get().map(|m| footer(client, item, &m))));
	}
	if user { view().self_end().max_w(relative(0.78)).child(body) } else { body }
}

fn footer(client: Client, item: Memo<Rc<Item>>, metrics: &model::Metrics) -> View {
	let copied = signal(false);
	let owner = client.selected.get_untracked();
	let copy = action("Copy response")
		.on_press(move || {
			let value = item.with_untracked(|i| i.text.clone());
			spawn(async move {
				match set_clipboard_text(value).await {
					ClipboardWrite::Written => {
						copied.set(true);
						set_timeout(Duration::from_millis(1400), move || copied.set(false));
					},
					ClipboardWrite::Failed =>
						client.error("Could not copy the response. Try again.".into()),
					ClipboardWrite::Requested => {},
				}
			});
		})
		.child(dynamic(move || icon(if copied.get() { "confirm" } else { "copy" }, 12., muted())));
	let ask = action("Ask in side chat")
		.on_press(move || {
			if client.selected.get_untracked() == owner {
				client.ask_in_side_chat(item.with_untracked(|i| i.text.clone()));
			}
		})
		.child(icon("ask-side-chat", 13., muted()));
	view()
		.min_h(px(24.))
		.flex_row()
		.items_center()
		.gap(px(6.))
		.flex_wrap()
		.child(metrics::summary(metrics))
		.child(
			view()
				.flex_row()
				.items_center()
				.gap(px(4.))
				.opacity(move || if screen_reader() { 1_f32 } else { 0_f32 })
				.transition_opacity()
				.duration(motion_ms)
				.group_hover_named("reply", |s| s.opacity(1.))
				.group_focus_within_named("reply", |s| s.opacity(1.))
				.child(copy)
				.child(ask)
				.child(when(
					move || voice::can_read(client),
					move || {
						action("Read aloud")
							.on_press(move || voice::read(client, &item.get_untracked().text))
							.child(icon("waveform", 13., muted()))
					},
				)),
		)
}
