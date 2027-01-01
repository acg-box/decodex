//! Virtualized reading plane. NSH owns end following, row measurement and text selection.
pub(crate) mod metrics;

mod activity;
mod archive;
mod batches;
mod call;
mod delivery;
mod find;
mod math;
mod media;
mod mermaid;
mod model;
mod pacing;
mod pages;
mod process;
mod rail;
mod reading;
mod reveal;
mod rich_text;
mod seen;
mod step_labels;
mod transition;

pub(crate) use self::{
	archive::archived,
	media::image_preview,
	pages::{
		Mode, completed_answer, latest_discussion, latest_input, own_entries, receive, renew,
		turn_ended,
	},
	process::{arrow, participant_links, read_output},
	rail::{Outline, install_outline},
	reading::Bookmark,
	rich_text::{answer_pairs, response, saved_response},
	step_labels::assignment_label,
};

use std::{collections::HashSet, rc::Rc, time::Duration};

use nsh_core::{
	FadingEdge,
	prelude::{
		self, AccessibilityRole, AccessibilityState, Accessible, ClipboardWrite, Element,
		FluentBuilder, FontWeight, Interactive, IntoElement, ListLayout, Memo, ParentElement,
		ReadSignal, Scrollable, Signal, Styled, Text, View,
	},
};

use crate::{
	Client,
	cloudlet::{self, Arrival},
	composer::voice,
	motion, overlay, prompt, requests, settings, tabs, work,
	work::saved::Target,
};
use activity::Status;
use archive::Reader;
use decodex_protocol::{AgentDispatchStateDto, AgentHistoryResult};
use delivery::Delivery;
use find::Selection;
use metrics::ReplyPress;
use model::{Body, Item, Key, Kind, Metrics, Row, Saved, Turn};
use reading::Reading;
use reveal::Start;
use transition::Track;

type Current = Option<(Option<String>, AgentDispatchStateDto, Option<String>)>;

type Caption = (String, &'static str, String);

// Keep the disclosure with the other reading state, outside the response
// footer. An updated assessment can replace that footer while it is open.
#[derive(Clone, Copy)]
struct FileExpansion(Signal<HashSet<Key>>);

pub(crate) fn panel(client: Client, offset: Memo<f32>) -> impl IntoElement {
	// A confirmed Assistant renewal keeps the same reader, selection and scroll anchor.
	// A different account or an unrelated binding creates a new reader.
	let owner = prelude::computed(move || {
		let account = client.timeline_mode.with(|mode| mode.account().cloned());

		(client.selected.get(), client.reading_view.get(), account)
	});

	prelude::view().flex_1().min_h_0().min_w_0().child(prelude::dynamic(move || {
		let (selected, reader, account) = owner.get();
		// Mount a fresh list when a loading view gives way to its bound thread.
		let key = format!("{reader}:{}", account.as_ref().map_or("", |id| id.as_str()));

		prelude::untracked(move || conversation(client, selected, offset, None).key(key))
	}))
}

pub(crate) fn file_section(
	id: &str,
	label: &str,
	confirmed: bool,
	content: impl Fn() -> View + 'static,
) -> View {
	let expanded = prelude::use_context::<FileExpansion>()
		.map_or_else(|| prelude::signal(HashSet::new()), |state| state.0);
	let key = Key::Files(id.to_owned());
	let selection = key.clone();
	let open = prelude::computed(move || expanded.with(|keys| keys.contains(&selection)));
	let name = if confirmed { format!("{label} (confirmed)") } else { label.to_owned() };
	let header = control(&name)
		.accessibility_state(move || AccessibilityState {
			expanded: Some(open.get()),
			..Default::default()
		})
		.on_press(move || process::toggle(expanded, &key))
		.min_h(prelude::px(26.))
		.min_w_0()
		.max_w(prelude::relative(1.))
		.px(prelude::px(2.))
		.gap(prelude::px(6.))
		.child(arrow(open))
		.child(caption(label.to_owned()).text_size(prelude::px(12.)).min_w_0().truncate())
		.when(confirmed, |v| {
			v.child(
				prelude::view()
					.child(crate::icon("confirm", 13., crate::settings::accent))
					.tooltip(overlay::hint("Confirmed for this task")),
			)
		});

	prelude::view()
		.min_w_0()
		.py(prelude::px(3.))
		.child(prelude::view().flex_row().min_w_0().child(header))
		.child(motion::disclosure(open, None, move || {
			content().pl(prelude::px(20.)).pb(prelude::px(6.))
		}))
}

pub(crate) fn copy_action(
	client: Client,
	label: &'static str,
	content: impl Fn() -> String + 'static,
) -> View {
	copy_button(label, move || (content(), client.chat_reporter()))
}

/// Capture both the text and the error destination at the time of the press.
pub(crate) fn copy_button<Report>(
	label: &'static str,
	copy: impl Fn() -> (String, Report) + 'static,
) -> View
where
	Report: Fn(String) + 'static,
{
	let copied = prelude::signal(false);

	action(label)
		.label(move || if copied.get() { "Copied" } else { label })
		.on_press(move || {
			let (value, report) = copy();

			prelude::spawn(async move {
				match prelude::set_clipboard_text(value).await {
					ClipboardWrite::Written => {
						copied.set(true);

						prelude::set_timeout(Duration::from_millis(1_200), move || {
							copied.set(false)
						});
					},
					ClipboardWrite::Failed => report("Could not copy the text. Try again.".into()),
					ClipboardWrite::Requested => {},
				}
			});
		})
		.child(prelude::dynamic(move || {
			if copied.get() {
				crate::icon("confirm", 14., crate::settings::accent)
			} else {
				crate::icon("copy", 16., crate::settings::muted)
			}
		}))
}

fn warning() -> u32 {
	if crate::dark() { 0xffab9f } else { 0xae3326 }
}

fn motion_ms() -> f32 {
	if settings::reduced_motion() { 0. } else { 180. }
}

fn caption(label: impl Into<String>) -> Text {
	prelude::text(label.into())
		.text_size(prelude::px(11.))
		.line_height(prelude::px(16.))
		.text_color(|| prelude::rgb(settings::muted()))
}

fn control(label: &str) -> View {
	prelude::view()
		.role(AccessibilityRole::Button)
		.label(label.to_owned())
		.focusable(true)
		.cursor_pointer()
		.flex_row()
		.items_center()
		.justify_center()
		.rounded(prelude::px(6.))
		.transition_colors()
		.duration(motion_ms)
		.ease_out()
		.hover(|s| s.bg(prelude::rgba(if crate::dark() { 0xffffff10 } else { 0x252c390f })))
		.active(|s| s.bg(prelude::rgba(0x8090ab33)))
		.focus_visible(|s| s.bg(prelude::rgba(0x8090ab33)))
}

fn action(label: &'static str) -> View {
	control(label)
		.size(prelude::px(24.))
		.flex_none()
		.rounded(prelude::px(5.))
		.border(prelude::px(0.5))
		.border_color(prelude::rgba(0))
		.focus_visible(|style| style.border_color(prelude::rgb(settings::accent())))
		.tooltip(overlay::hint(label))
}

fn reveal_action(button: View) -> View {
	button
		.transition_all()
		.duration(motion_ms)
		.opacity(0.)
		.group_hover_named("reply", |s| s.opacity(1.))
		.focus_visible(|s| s.opacity(1.))
}

fn projected(
	client: Client,
	saved: Memo<Rc<Saved>>,
	source: Memo<Current>,
	thread: Memo<String>,
) -> Memo<Vec<Rc<Row>>> {
	prelude::computed(move || {
		let history = client.history.get();
		let pending = client.input_preview();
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
		let mut rows = saved.get().project(
			&thread.get(),
			drafts,
			pending.as_ref().map(|input| (input.text.as_str(), input.after_turn.as_deref())),
		);

		// Codex also provides the active questionnaire as an assistant message.
		// The composer owns it while open. Never match by title or hide another item.
		if let Some((thread, id)) = requests::question(client).and_then(|q| q.source_item()) {
			rows.retain(
				|row| !matches!(&row.key,Key::Native(turn,item) if turn.thread==thread && item==&id),
			);
		}

		rows
	})
}

fn reading_source(client: Client, selected: Option<String>) -> (Memo<Current>, Memo<String>) {
	let source = prelude::computed(move || {
		let snapshot = client.snapshot.get()?;
		let work = snapshot.work_items.iter().find(|work| Some(&work.id) == selected.as_ref())?;

		Some((work.codex_thread_id.clone(), work.dispatch_state, work.active_turn_id.clone()))
	});
	let thread = prelude::computed(move || {
		client
			.timeline
			.with(|pages| pages.last().map(|page| page.thread_id.clone()))
			.or_else(|| source.get().and_then(|(thread, _, _)| thread))
			.unwrap_or_default()
	});

	(source, thread)
}

fn install_viewport(client: Client, rows: Memo<Vec<Rc<Row>>>, archived: bool) -> rail::Viewport {
	let viewport = rail::Viewport::new();

	media::install(rows, viewport);

	if !archived {
		seen::observe(client, rows, viewport);
	}

	viewport
}

fn conversation(
	client: Client,
	selected: Option<String>,
	offset: Memo<f32>,
	archive: Option<Reader>,
) -> View {
	let older = prelude::signal(None);
	let history = pages::local_history(client, older);
	let saved = prelude::computed(move || {
		Rc::new(Saved::read(
			&client.timeline.get(),
			history.get().as_deref(),
			voice::active_session(client).as_deref(),
		))
	});
	let reading = Reading::open(client, selected.as_deref().filter(|_| archive.is_none()));
	let (source, thread) = reading_source(client, selected);
	let rows = projected(client, saved, source, thread);
	let busy = activity::status(client, saved, source);
	let track = Track::new(rows, busy, source);
	let expanded = reading.expanded();
	let speech = prelude::computed(move || voice::captions(client));
	let receipts = Delivery::new(client, archive.is_some());
	let tail = prelude::computed(move || {
		busy.get().is_some() || speech.with(|lines| !lines.is_empty()) || receipts.showing(client)
	});
	let target = prelude::element_ref();

	#[cfg(feature = "desktop-benchmark")]
	if archive.is_none() {
		client.benchmark_list.replace(Some(target));
	}

	let cursor = prelude::computed(move || saved.with(|saved| saved.cursor.clone()));
	let (selected_hit, contexts) = find::selected(client, rows, expanded, target, cursor);
	let viewport = install_viewport(client, rows, archive.is_some());
	let arrival = conversation_arrival(client, rows, tail);
	let transcript = prelude::list(
		move || rows.with(Vec::len) + usize::from(tail.get()),
		move |at| {
			// A recycled native cell can change identity. Keep the Markdown view and its selection
			// only while the exact source key stays the same.
			prelude::view()
				.w_full()
				.items_center()
				.child(prelude::each(
					move || {
						rows.with(|all| {
							all.get(at.index()).cloned().into_iter().collect::<Vec<_>>()
						})
					},
					|row: &Rc<Row>| row.key.clone(),
					move |row, _| {
						reading_row(client, row, expanded, selected_hit, track, move || {
							at.index() == 0
						})
					},
				))
				// The native footer slot mounts before virtualized cells. A keyed final row keeps
				// captions and work status after the reply in the accessibility tree as well.
				.child(prelude::when(
					move || tail.get() && at.index() == rows.with(Vec::len),
					move || {
						prelude::view()
							.w_full()
							.items_center()
							.child(captions(speech))
							.child(live_status(client, source, busy))
							.child(receipts.panel(client))
					},
				))
		},
	)
	.flex_1()
	.min_h_0()
	.min_w_0()
	.element_ref(&target)
	.smooth_wheel(crate::settings::smooth_wheel)
	.fading_edge_length(|| FadingEdge { start: prelude::px(0.), end: prelude::px(14.) })
	.follow_end(move || selected_hit.key.with(|hit| hit.is_none().then_some(prelude::px(24.))))
	.follow_end_animated(move || !settings::reduced_motion())
	.estimated_item_size(prelude::px(88.))
	.content_padding_x(prelude::px(16.))
	.content_padding_y(prelude::px(16.))
	.key_at(move |index| {
		rows.with(|items| items.get(index).map_or(Key::LiveStatus, |item| item.key.clone()))
	})
	.header(prelude::dynamic(move || {
		if client.timeline.with(|pages| pages.is_empty())
			&& let Some(button) = pages::local_button(client, older, history.get())
		{
			prelude::view().items_center().child(button)
		} else {
			header(client, &saved.get(), archive)
		}
	}));
	let transcript = reading.attach(transcript, rows, target, viewport, selected_hit.opening);
	let original = prelude::view()
		.element_ref(&selected_hit.viewport)
		.flex_1()
		.min_h_0()
		.min_w_0()
		.relative()
		.child(arrival.reveal(offset_transcript(offset, transcript)))
		.child(arrival.feedback())
		.child(rail::navigation(rows, viewport, busy, target, archive.is_none()))
		.child(prelude::when(
			move || rows.with(Vec::is_empty) && !tail.get() && !voice::is_live(client),
			move || prelude::dynamic(move || empty(client)),
		))
		.child(rail::latest(offset, target, viewport, busy));

	contexts.reader(client, rows, offset, original)
}

fn offset_transcript(offset: Memo<f32>, transcript: impl IntoElement) -> View {
	prelude::view()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.mr(move || prelude::px(offset.get().max(0.)))
		.ml(move || prelude::px((-offset.get()).max(0.)))
		.child(transcript)
}

fn conversation_arrival(client: Client, rows: Memo<Vec<Rc<Row>>>, tail: Memo<bool>) -> Arrival {
	Arrival::new(false, move || {
		client.selected.with(Option::is_some)
			&& client.history.with(Option::is_none)
			&& client.timeline.with(|pages| pages.is_empty())
			&& rows.with(Vec::is_empty)
			&& !tail.get()
			&& !voice::is_live(client)
			&& client.connection_error.with(Option::is_none)
			&& client.workspace_issue.with(Option::is_none)
	})
}

fn empty(client: Client) -> View {
	let mut area =
		prelude::view().absolute().inset_0().items_center().justify_center().gap(prelude::px(8.));

	if let Some(id) = client.selected.get() {
		match (client.history.get().as_deref(), client.timeline_mode.get()) {
			(Some(AgentHistoryResult::Unavailable), _) | (Some(_), Mode::Fallback(_)) => {
				return area.child(caption("Conversation history is unavailable.")).child(
					control("Try again")
						.px(prelude::px(10.))
						.h(prelude::px(26.))
						.on_press(move || client.refresh())
						.child(
							prelude::text("Try again")
								.text_size(prelude::px(12.))
								.text_color(|| prelude::rgb(settings::ink())),
						),
				);
			},
			(None, _) if client.timeline.with(|pages| pages.is_empty()) => return area,
			_ => {},
		}

		if prompt::editing(client) {
			return area;
		}

		let personal = client
			.snapshot
			.with(|snapshot| snapshot.as_ref().is_some_and(|s| s.assistant.is_conversation(&id)));

		area = area.child(
			prelude::text(if personal { "What’s next?" } else { "What would you like to do?" })
				.font_weight(FontWeight::SEMIBOLD)
				.text_size(prelude::px(20.))
				.text_color(|| prelude::rgb(settings::ink())),
		);
	}

	area
}

fn header(client: Client, saved: &Saved, archive: Option<Reader>) -> View {
	let row = prelude::view().items_center();

	if let Some(cursor) = saved.cursor.clone() {
		row.child(
			control("Show earlier messages")
				.h(prelude::px(28.))
				.px(prelude::px(10.))
				.gap(prelude::px(6.))
				.on_press(move || {
					if let Some(archive) = archive {
						archive.fetch(Some(cursor.clone()))
					} else {
						client.older(&cursor)
					}
				})
				.child(crate::icon("restore", 12., crate::settings::muted))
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

fn captions(lines: Memo<Vec<Caption>>) -> impl IntoElement {
	prelude::each(
		move || lines.get(),
		|line: &Caption| line.0.clone(),
		move |line, _| {
			let (key, role, _) = line.get_untracked();
			let end =
				reveal::prefix(move || line.with(|line| (line.2.clone(), false)), Start::Caption);
			let user = role == "user";

			prelude::view()
				.key(key)
				.w_full()
				.max_w(prelude::px(880.))
				.mt(prelude::px(20.))
				.gap(prelude::px(4.))
				.child(caption(if user { "You" } else { "Assistant" }))
				.child(
					prelude::text(move || {
						line.with(|line| line.2.get(..end.get()).unwrap_or(&line.2).to_owned())
					})
					.text_size(prelude::px(12.5))
					.line_height(prelude::px(20.))
					.text_color(|| prelude::rgb(settings::ink())),
				)
		},
	)
}

fn live_status(
	client: Client,
	source: Memo<Current>,
	busy: Memo<Option<Status>>,
) -> impl IntoElement {
	let assignment = prelude::computed(move || {
		let (Some(thread), AgentDispatchStateDto::Running, Some(turn)) = source.get()? else {
			return None;
		};

		client.timeline.with(|pages| activity::assignment(pages.last()?, &thread, &turn))
	});

	prelude::dynamic(move || busy.get().map(|status| working(status, assignment.get())))
}

fn working(status: Status, assignment: Option<String>) -> View {
	let assignment = assignment.filter(|_| status.sweeps());
	let accessible = assignment
		.as_ref()
		.map_or_else(|| status.label.to_owned(), |progress| format!("{} {progress}", status.label));

	prelude::view()
		.test_id("pixel-work-status")
		.role(AccessibilityRole::Status)
		.label(accessible)
		.w_full()
		.max_w(prelude::px(880.))
		.h(|| prelude::px(settings::control_size(24.)))
		.mt(prelude::px(4.))
		.gap(prelude::px(5.))
		.flex_row()
		.items_center()
		.child(cloudlet::inline_indicator(status.action, status.pose, status.started, 18.))
		.child(cloudlet::label(status.label, status.started, status.sweeps()))
		.when_some(assignment, |v, progress| {
			v.child(
				prelude::text(progress)
					.flex_1()
					.min_w_0()
					.truncate()
					.text_size(prelude::px(12.))
					.line_height(prelude::px(18.))
					.text_color(|| prelude::rgb(settings::ink())),
			)
		})
}

fn reading_row(
	client: Client,
	row: ReadSignal<Rc<Row>>,
	expanded: Signal<HashSet<Key>>,
	selected_hit: Selection,
	track: Track,
	first: impl Fn() -> bool + 'static,
) -> View {
	let initial = row.get_untracked();
	let container =
		prelude::view().w_full().min_w_0().max_w(prelude::px(880.)).group_named("reply").pt(
			move || {
				prelude::px(if first() {
					0.
				} else if row.with(|r| r.compact) {
					6.
				} else {
					24.
				})
			},
		);
	let body = match &initial.body {
		Body::Steps(_) | Body::Tools { .. } => {
			let group = prelude::element_ref();
			let selection = selected_hit.in_group(group);

			container
				.element_ref(&group)
				.child(process::group(client, row, expanded, selection, track))
		},
		Body::Message(_) => {
			let item = prelude::computed(move || {
				row.with(|r| match &r.body {
					Body::Message(item) => item.clone(),
					Body::Steps(_) | Body::Tools { .. } =>
						unreachable!("a process has its own key"),
				})
			});

			container.child(message(client, item, expanded, selected_hit, track))
		},
	};

	if let Some(fraction) = track.arrival(&initial.key) {
		prelude::view()
			.w_full()
			.max_w(prelude::px(880.))
			.child(reveal::clip(move || fraction.get(), body))
	} else {
		body
	}
}

fn message(
	client: Client,
	item: Memo<Rc<Item>>,
	expanded: Signal<HashSet<Key>>,
	selected_hit: Selection,
	track: Track,
) -> View {
	let highlight = prelude::computed(move || {
		selected_hit.key.with(|hit| item.with(|i| Some(&i.key) == hit.as_ref()))
	});
	let body = prelude::view()
		.min_w_0()
		.border_l(move || prelude::px(if highlight.get() { 2. } else { 0. }))
		.pl(move || prelude::px(if highlight.get() { 8. } else { 0. }))
		.border_color(|| prelude::rgb(settings::palette().blue))
		.child(message_body(
			client,
			item,
			expanded,
			track,
			find::Query::selected(client, highlight),
		));

	selected_hit.locate(highlight, body)
}

fn reply_caption(item: Memo<Rc<Item>>) -> impl IntoElement {
	// A stopped stream can retain the same item ID. Resolve its label when
	// the saved fragment arrives, just as we do on a fresh history read.
	let label = prelude::computed(move || {
		item.with(|i| match (i.kind, i.label.as_str()) {
			(Kind::Plan, "") => Some("Proposed plan".to_owned()),
			(_, "") => None,
			(_, label) => Some(label.to_owned()),
		})
	});

	prelude::dynamic(move || label.get().map(caption))
}

fn message_body(
	client: Client,
	item: Memo<Rc<Item>>,
	expanded: Signal<HashSet<Key>>,
	track: Track,
	query: Memo<Option<find::Query>>,
) -> View {
	let initial = item.get_untracked();

	if let Key::Scheduled(turn) = &initial.key {
		return work::schedule_marker(client, &turn.thread, &turn.turn);
	}
	if let Key::Unsent(id) = initial.key {
		return delivery::refused(client, id, item);
	}

	if initial.voice.is_some() {
		return prelude::view().child(prelude::dynamic(move || {
			let call = item.get().voice.clone()?;
			let key = item.with_untracked(|i| i.key.clone());

			Some(call::block(client, call, key, expanded))
		}));
	}

	let user = matches!(initial.kind, Kind::User | Kind::Task);
	let error = initial.kind == Kind::Error;

	if initial.kind == Kind::Answer {
		prelude::provide_context(ReplyPress(prelude::signal(None)));
	}
	if initial.kind == Kind::Answer || matches!(initial.key, Key::Outcome(_)) {
		prelude::provide_context(FileExpansion(expanded));
	}

	let mut body = prelude::view()
		.min_w_0()
		.gap(prelude::px(4.))
		.when(user, |v| delivery::surface(v.self_end()));

	if initial.kind == Kind::Task {
		body = body.child(caption(if initial.label.is_empty() {
			"Task input"
		} else {
			initial.label.as_str()
		}));
	} else if matches!(initial.kind, Kind::Answer | Kind::Plan) {
		body = body.child(reply_caption(item));
	} else if !initial.label.is_empty() && initial.kind != Kind::Tool {
		body = body.child(caption(&initial.label));
	}

	body = body.child(media::attachments(client, item));
	body = match initial.kind {
		Kind::User | Kind::Task => body.selectable(true).child(prelude::when(
			move || item.with(|i| !i.text.is_empty() || i.attachments.is_empty()),
			move || rich_text::input(item, query),
		)),
		Kind::Answer | Kind::Plan | Kind::Reasoning | Kind::Comment =>
			body.pt(prelude::px(2.)).child(reveal::reply(item, client, track, query)),
		Kind::Tool =>
			body.child(prelude::dynamic(move || process::activity(client, &item.get(), expanded))),
		Kind::Notice | Kind::Error => body.selectable(true).child(
			prelude::text(move || item.with(|i| i.text.clone()))
				.text_size(prelude::px(12.))
				.line_height(prelude::px(18.))
				.text_color(move || {
					prelude::rgb(if error { warning() } else { settings::muted() })
				}),
		),
	};

	if let Key::Local(id) = initial.key
		&& matches!(initial.kind, Kind::Notice | Kind::Error)
	{
		body = body.child(requests::recovery(client, id));
	}

	if matches!(initial.key, Key::Outcome(_)) {
		body = body.child(prelude::dynamic(move || {
			let m = item.with(|i| i.metrics.clone())?;

			Some(prelude::view().children(work::turn_links(client, &m.work_links)))
		}));
	}
	if initial.kind == Kind::Answer {
		body = answer_details(client, item, track, body);
	}

	body = body.child(prelude::when(
		move || item.with(|i| i.truncated),
		|| caption("History preview shortened."),
	));

	if !user {
		return body;
	}

	user_bubble(client, &initial, body)
}

fn answer_details(client: Client, item: Memo<Rc<Item>>, track: Track, mut body: View) -> View {
	let metrics = prelude::computed(move || item.with(|item| item.metrics.clone()));

	body = body.child(prelude::dynamic(move || {
		metrics.get().map(|m| {
			let footer = footer(client, item, &m);
			let Some((status, phase)) = item.with_untracked(|item| track.footer(&item.key)) else {
				return footer;
			};

			// The status and the new metrics share the same 24 pt baseline. Only
			// their ink changes, so the bottom of the transcript stays still.
			prelude::view().relative().child(footer.opacity(move || phase.get())).child(
				prelude::when(
					move || phase.get() < 1.,
					move || {
						working(status, None)
							.mt(prelude::px(0.))
							.absolute()
							.top(prelude::px(0.))
							.left(prelude::px(0.))
							.opacity(move || 1. - phase.get())
					},
				),
			)
		})
	}));
	body = body.child(prelude::when(
		move || voice::can_read(client) && item.with(|i| !i.text.trim().is_empty()),
		move || {
			let label = move || {
				if item.with(|i| i.truncated || i.streaming) {
					"Read shown text"
				} else {
					"Read aloud"
				}
			};

			control(label())
				.label(label)
				.self_start()
				.px(prelude::px(8.))
				.py(prelude::px(4.))
				.rounded(prelude::px(8.))
				.on_press(move || voice::read(client, &item.get_untracked().text))
				.child(
					prelude::text(label)
						.text_size(prelude::px(12.5))
						.line_height(prelude::px(19.))
						.text_color(|| prelude::rgb(settings::ink())),
				)
		},
	));

	body
}

fn user_bubble(client: Client, initial: &Item, body: View) -> View {
	let mut bubble = prelude::view().self_end().max_w(prelude::relative(0.78));

	if initial.key == Key::Pending
		&& let Some(input) = prelude::untracked(|| client.input_preview())
	{
		bubble = transition::sending(bubble, &input);
	}

	if let Key::Native(turn, id) = &initial.key
		&& initial.kind == Kind::User
		&& !initial.streaming
	{
		let (turn, id) = (turn.clone(), id.clone());
		let thread = turn.thread.clone();

		bubble = bubble.child(prelude::when(
			move || {
				client
					.timeline
					.with(|pages| pages.last().is_some_and(|page| page.thread_id == thread))
					&& client.connected.get()
			},
			move || {
				let (turn, id) = (turn.clone(), id.clone());

				reveal_action(action("Edit message"))
					.absolute()
					.right(prelude::relative(1.))
					.mr(prelude::px(4.))
					.top(prelude::px(5.))
					.on_press(move || prompt::open(client, &turn.thread, &turn.turn, &id))
					.child(crate::icon("activity-edit", 16., crate::settings::muted))
			},
		));
	}

	bubble.child(body)
}

fn footer(client: Client, item: Memo<Rc<Item>>, metrics: &Metrics) -> View {
	let target = prelude::computed(move || {
		let (turn, id) = item.with(|i| rich_text::completed_answer(i))?;

		Target::new(client, &turn.thread, &turn.turn, &id)
	});
	let actions =
		footer_actions(client, "Copy response", move || item.with_untracked(|i| i.text.clone()))
			.child(prelude::dynamic(move || {
				let target = target.get()?;
				let saved = target.saved;

				Some(
					action(target.label())
						.w(prelude::px(20.))
						.when(!saved, reveal_action)
						.on_press(move || target.toggle(client))
						.child(if saved {
							crate::icon("bookmark-selected", 16., crate::settings::accent)
						} else {
							crate::icon("bookmark", 16., crate::settings::muted)
						}),
				)
			}));

	prelude::view()
		.children(work::turn_links(client, &metrics.work_links))
		.child(metrics::summary(metrics, Some(actions)))
}

fn footer_actions(
	client: Client,
	label: &'static str,
	content: impl Fn() -> String + Clone + 'static,
) -> View {
	let source = prelude::computed(move || tabs::creation_source(client));
	let copy = copy_action(client, label, content.clone()).w(prelude::px(20.));
	let ask = prelude::dynamic(move || {
		let owner = source.get()?;
		let content = content.clone();

		Some(
			action("Ask in side chat")
				.w(prelude::px(20.))
				.on_press(move || {
					if tabs::creation_source(client).as_ref() == Some(&owner) {
						client.ask_in_side_chat(&content());
					}
				})
				.child(crate::icon("ask-side-chat", 16., crate::settings::muted)),
		)
	});

	prelude::view().flex_row().items_center().flex_none().child(copy).child(ask)
}
