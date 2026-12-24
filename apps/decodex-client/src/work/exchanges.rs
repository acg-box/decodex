//! Global collaboration receipts remain bound to the observed runtime. The owning chat handles
//! replies.
use std::{collections::BTreeSet, time::Duration};

use decodex_protocol::{
	AgentClient, AgentExchangeAssessment as Assessment, AgentExchangeDto,
	AgentExchangeKind as Kind, AgentExchangeQuestionDto, AgentExchangesResult, AgentSnapshotDto,
};
use nsh_core::prelude::{
	Element, FluentBuilder, FontWeight, Memo, ParentElement, Resource, Signal, Styled, View,
	computed, dynamic, effect, px, resource, rgb, rgba, set_interval, signal, text, view, when,
};

use super::{
	action, actions, agent_name, body, control, evidence, group, heading, ink, muted, note,
	open_work, reference_header, rows, source, tint, title,
};
use crate::{Client, icon};

pub(super) fn empty(title: &'static str, detail: Option<&'static str>) -> View {
	view()
		.flex_1()
		.min_h_0()
		.items_center()
		.justify_center()
		.text_center()
		.px(px(28.))
		.py(px(8.))
		.gap(px(4.))
		.child(view().mb(px(4.)).child(icon("team-members", 28., ink)))
		.child(
			text(title)
				.font_weight(FontWeight::MEDIUM)
				.text_size(px(12.5))
				.line_height(px(19.))
				.text_color(|| rgb(ink()))
				.text_center(),
		)
		.when_some(detail, |v, caption| {
			v.child(
				text(caption)
					.max_w(px(176.))
					.text_size(px(10.5))
					.line_height(px(16.))
					.text_color(|| rgb(muted()))
					.text_center(),
			)
		})
}

pub(super) fn request_reason(kind: &str) -> Option<&'static str> {
	match kind {
		"permission_pending" => Some("Permission needed"),
		"user_input_pending" | "server_request_pending" => Some("Answer needed"),
		_ => None,
	}
}

fn exchanges(
	client: Client,
	session: Memo<Option<(decodex_protocol::ClientProfile, Option<decodex_protocol::EntityId>)>>,
	cursors: Signal<Vec<i64>>,
	chosen: Signal<Option<(i64, String)>>,
) -> Resource<(Option<i64>, AgentExchangesResult), ()> {
	let records = resource(
		move || {
			let (profile, runtime) = session.get()?;
			Some((profile, runtime?, cursors.get().last().copied()))
		},
		|(profile, runtime, before), _| async move {
			let result =
				crate::background(async move { AgentClient::new(profile).exchanges(before).await })
					.await
					.map_err(|_| ())?
					.map_err(|_| ())?;
			match &result {
				AgentExchangesResult::Available { source, .. } if *source == runtime =>
					Ok((before, result)),
				_ => Err(()),
			}
		},
	);
	set_interval(Duration::from_secs(4), move || {
		if client.visible.get_untracked()
			&& client.connected.get_untracked()
			&& chosen.get_untracked().is_none()
			&& cursors.get_untracked().is_empty()
			&& !records.loading()
		{
			records.refetch();
		}
	});
	records
}

pub(crate) fn collaboration(client: Client) -> View {
	let session = source(client);
	let cursors = signal(Vec::<i64>::new());
	let chosen = signal(None::<(i64, String)>);
	effect(move || {
		session.get();
		cursors.set(Vec::new());
		chosen.set(None);
	});
	let records = exchanges(client, session, cursors, chosen);
	let reviews = super::relations::data::reviews::current(client);
	let overview = computed(move || chosen.get().is_none() && cursors.get().is_empty());
	let no_items = computed(move || {
		if !overview.get()
			|| records.error().is_some()
			|| !client.connected.get()
			|| !reviews.with(Vec::is_empty)
		{
			return false;
		}
		let Some((_, Some(runtime))) = session.get() else { return false };
		let idle = records.with(|saved| {
			matches!(saved,Some((None, AgentExchangesResult::Available {
            source,entries,questions,questions_truncated:false,next_before:None,
        })) if *source==runtime && entries.is_empty() && questions.is_empty())
		});
		idle && client.snapshot.with(|snapshot| {
			snapshot.as_ref().is_some_and(|s| {
				!s.pending_events.iter().any(|e| request_reason(&e.event_kind).is_some())
			})
		}) && client
			.timeline
			.with(|pages| crate::timeline::latest_discussion(pages).next().is_none())
	});
	view()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.overflow_hidden()
		.child(dynamic(move || {
			if chosen.get().is_some() {
				reference_header("Exchange", Some(move || chosen.set(None)))
			} else {
				reference_header("Agent messages", Some(super::reset_inspector))
			}
		}))
		.child(when(
			move || overview.get() && crate::composer::speed_target(client).is_some(),
			move || speed_button(client),
		))
		.child(
			when(
				move || no_items.get(),
				|| {
					empty(
						"No exchanges yet",
						Some("Agent discussions and cited files appear here."),
					)
				},
			)
			.otherwise(move || {
				view().flex_1().min_h_0().px(px(16.)).py(px(5.)).child(rows(
					view()
						.gap(px(6.))
						.child(when(
							move || overview.get() && client.connected.get(),
							move || {
								let open = signal(BTreeSet::new());
								effect(move || {
									client.selected.get();
									session.get();
									open.set(BTreeSet::new());
								});
								view()
									.gap(px(4.))
									.child(dynamic(move || {
										client
											.snapshot
											.get()
											.map(|snapshot| requests(client, &snapshot))
									}))
									.child(dynamic(move || review_entries(client, reviews.get())))
									.child(dynamic(move || native_calls(client, open)))
							},
						))
						.child(dynamic(move || {
							let Some(snapshot) = client.snapshot.get() else {
								return view().child(note("Connect to see collaboration."));
							};
							let Some((_, Some(runtime))) = session.get() else {
								return view().child(if client.connected.get() {
									note(
										"No live Agent session. Open a conversation to see new exchanges.",
									)
								} else {
									note("Connect to see Agent exchanges.")
								});
							};
							exchange_page(client, &snapshot, &runtime, cursors, chosen, records)
						})),
				))
			}),
		)
}

fn speed_button(client: Client) -> View {
	view().px(px(16.)).child(
		control("Subagent speed…", move || super::open_speed(client))
			.min_h(px(26.))
			.flex_row()
			.items_center()
			.px(px(9.))
			.py(px(4.))
			.gap(px(7.))
			.bg(rgba(tint()))
			.child(icon("activity-performance", 12., ink))
			.child(
				text("Subagent speed…")
					.flex_1()
					.text_size(px(11.5))
					.line_height(px(17.))
					.text_color(|| rgb(ink())),
			),
	)
}

fn exchange_page(
	client: Client,
	snapshot: &AgentSnapshotDto,
	runtime: &decodex_protocol::EntityId,
	cursors: Signal<Vec<i64>>,
	chosen: Signal<Option<(i64, String)>>,
	records: Resource<(Option<i64>, AgentExchangesResult), ()>,
) -> View {
	let history = cursors.get();
	let mut page = view().gap(px(6.));
	if records.error().is_some() {
		page = page
			.child(note("Refresh failed. Previously loaded details may be outdated."))
			.child(actions().child(action("Refresh", move || records.refetch())));
	}
	records.with(|value| {
		let Some((
			before,
			AgentExchangesResult::Available {
				source: _,
				entries,
				questions,
				questions_truncated,
				next_before,
			},
		)) = value.filter(|(before, result)| {
			*before == history.last().copied()
				&& matches!(result, AgentExchangesResult::Available { source, .. } if source == runtime)
		})
		else {
			return page.child(note(if records.loading() {
				"Reading collaboration…"
			} else {
				"Collaboration is unavailable."
			}));
		};
		if let Some((id, key)) = chosen.get() {
			let Some(entry) = entries.iter().find(|e| e.event_id == id && e.source_event_id == key)
			else {
				return page.child(note("This receipt is no longer on the current page."));
			};
			return page.child(detail(client, snapshot, entry));
		}
		if before.is_some() {
			page = page.child(actions().child(action("Newer exchanges", move || {
				cursors.update(|list| {
					list.pop();
				})
			})));
		} else {
			for question in questions {
				page = page.child(question_row(client, snapshot, question));
			}
			if *questions_truncated {
				page = page.child(note("Open the original chats for earlier questions."));
			}
		}
		if !entries.is_empty() {
			page = page.child(heading("Exchanges"));
		}
		for entry in entries {
			let key = (entry.event_id, entry.source_event_id.clone());
			let label = format!("{} ({})", name(snapshot, &entry.work_id), state(entry));
			page = page.child(
				control(label.clone(), move || chosen.set(Some(key.clone())))
					.child(body(label).number_of_lines(2))
					.child(note(&entry.excerpt).number_of_lines(2)),
			);
		}
		page.when_some(*next_before, |v, cursor| {
			v.child(
				actions().child(action("Older exchanges", move || {
					cursors.update(|list| list.push(cursor))
				})),
			)
		})
	})
}

fn name<'a>(snapshot: &'a AgentSnapshotDto, id: &'a str) -> &'a str {
	snapshot
		.work_items
		.iter()
		.find(|item| item.id == id)
		.map_or_else(|| agent_name(snapshot, id), |item| title(snapshot, item))
}

fn requests(client: Client, snapshot: &AgentSnapshotDto) -> View {
	let mut panel = view().gap(px(4.));
	let mut seen = BTreeSet::new();
	for event in &snapshot.pending_events {
		let Some(reason) = request_reason(&event.event_kind) else {
			continue;
		};
		// The selected conversation presents its first unanswered request.
		if !seen.insert(&event.work_item_id) {
			continue;
		}
		let chat = event.work_item_id.clone();
		let label = format!("{} ({reason})", name(snapshot, &chat));
		panel = panel.child(
			control(label.clone(), move || {
				client.open(chat.clone());
			})
			.child(body(label)),
		);
	}
	panel
}

fn question_row(
	client: Client,
	snapshot: &AgentSnapshotDto,
	question: &AgentExchangeQuestionDto,
) -> View {
	let chat = question.work_id.clone();
	let status = if question.pending {
		"Needs you"
	} else if let Some(answer) = &question.answer {
		if answer.delivered_turn_id.is_some() { "Reply delivered" } else { "Delivery unconfirmed" }
	} else {
		"Earlier question"
	};
	let label = format!("{} ({status})", name(snapshot, &chat));
	group()
		.child(
			control(label.clone(), move || client.open(chat.clone()))
				.child(note(label))
				.child(body(&question.question.title)),
		)
		.when_some(question.answer.as_ref(), |v, reply| {
			v.child(note(format!("Reply: {}", reply.text)).selectable(true))
				.when(reply.truncated, |v| v.child(note("Open the chat to read the full reply.")))
		})
}

fn review_entries(client: Client, reviews: Vec<super::relations::data::reviews::Entry>) -> View {
	view().gap(px(4.)).children(reviews.into_iter().map(|entry| {
		let label = format!("{} ({})", entry.title, entry.phase);
		control(label.clone(), move || {
			if let Some(agent) = entry.agent.clone() {
				super::open_child(entry.work.clone(), agent);
			} else {
				client.open(entry.work.clone());
			}
		})
		.child(body(label))
		.child(note(entry.summary).number_of_lines(2))
	}))
}

fn native_calls(client: Client, open: Signal<BTreeSet<(String, String, String)>>) -> View {
	let timeline = client.timeline.get();
	let mut list = view().gap(px(4.));
	for (index, (turn, item, call)) in crate::timeline::latest_discussion(&timeline).enumerate() {
		if index == 0 {
			list = list.child(heading("In this chat"));
		}
		let key = (call.sender_thread_id.clone(), turn.to_owned(), item.to_owned());
		let read = key.clone();
		let show = computed(move || open.with(|keys| keys.contains(&read)));
		let reply = client
			.selected
			.get_untracked()
			.and_then(|id| super::graph::LatestReply::for_event(&id, turn, item, call));
		let expanded = signal(false);
		let label = super::relations::data::native_label(call).to_owned();
		let value = call.clone();
		list = list
			.child(
				control(label.clone(), move || {
					open.update(|keys| {
						if !keys.remove(&key) {
							keys.insert(key.clone());
						}
					})
				})
				.child(body(label))
				.when(!call.prompt.is_empty(), |v| v.child(note(&call.prompt).number_of_lines(2))),
			)
			.child(when(
				move || show.get(),
				move || {
					view()
						.gap(px(4.))
						.child(crate::timeline::participant_links(
							client,
							&value.sender_thread_id,
							&value.receiver_thread_ids,
						))
						.when_some(reply.clone(), |v, source| {
							v.child(source.disclosure(client, expanded))
						})
						.child(note(super::relations::data::native_source(&value)).selectable(true))
						.when_some(super::message_note(&value), |v, text| {
							v.child(note(text).selectable(true))
						})
						.when_some(super::creation_label(&value), |v, text| {
							v.child(note(text).selectable(true))
						})
						.when(!value.prompt.is_empty(), |v| {
							v.child(body(&value.prompt).selectable(true))
						})
						.children(value.results.iter().map(|result| {
							note(format!(
								"{} ({})\n{}",
								result.thread_id, result.status, result.message
							))
							.selectable(true)
						}))
				},
			));
	}
	list
}

fn state(entry: &AgentExchangeDto) -> &'static str {
	match entry.kind {
		Kind::NotSent => "Not sent",
		Kind::Instruction | Kind::PeerInstruction =>
			if entry.delivered_turn_id.is_some() {
				"Delivered"
			} else {
				"Delivery unconfirmed"
			},
		Kind::PeerResult =>
			if entry.collaboration.as_ref().is_some_and(|p| !p.current) {
				"Earlier contribution"
			} else {
				"Contribution"
			},
		Kind::Result => match entry.assessment {
			Some(Assessment::Accepted) => "Accepted",
			Some(Assessment::FollowUp) => "Changes requested",
			Some(Assessment::Wait) => "Waiting",
			Some(Assessment::UserDecision) => "Needs you",
			None if entry.outcome.as_deref() == Some("completed") => "To review",
			None => "Check result",
		},
	}
}

fn detail(client: Client, snapshot: &AgentSnapshotDto, entry: &AgentExchangeDto) -> View {
	let chat = entry.work_id.clone();
	let mut page = group()
		.child(heading(format!("{} ({})", name(snapshot, &chat), state(entry))))
		.child(body(&entry.excerpt).selectable(true))
		.when(entry.truncated, |v| v.child(note("The excerpt is incomplete.")))
		.child(
			note(format!("Event: {}\nSource: {}", entry.event_id, entry.source_event_id))
				.selectable(true),
		)
		.when_some(entry.delivered_turn_id.as_ref(), |v, turn| {
			v.child(note(format!("Receiving turn: {turn}")))
		})
		.when_some(entry.outcome.as_ref(), |v, outcome| {
			v.child(note(format!("Turn outcome: {outcome}")))
		})
		.when_some(entry.assessment_note.as_ref(), |v, text| {
			v.child(body(format!("Assessment: {text}")).selectable(true))
		})
		.child(actions().child(action("Open chat", move || client.open(chat.clone()))));
	if let Some(other) = entry.other_work_id.as_ref() {
		let label = format!("Open {}", name(snapshot, other));
		let id = other.clone();
		page =
			page.child(control(label.clone(), move || client.open(id.clone())).child(body(label)));
	}
	if let Some(peer) = entry.collaboration.as_ref() {
		let id = peer.work_id.clone();
		page = page
			.child(
				note(format!(
					"Work: {id}\nRequest: {}\nInstruction: {}",
					peer.request_id, peer.instruction_id
				))
				.selectable(true),
			)
			.when(!peer.current, |v| v.child(note("This is an earlier instruction.")))
			.when_some(peer.state.as_ref(), |v, state| v.child(note(format!("State: {state}"))))
			.when_some(peer.outcome.as_ref(), |v, outcome| {
				v.child(note(format!("Outcome: {outcome}")))
			})
			.when_some(peer.note.as_ref(), |v, n| v.child(body(n).selectable(true)))
			.child(actions().child(action("Open Work", move || open_work(client, id.clone()))));
	}
	if let (Some(thread), Some(turn), Some(item)) =
		(&entry.thread_id, &entry.turn_id, &entry.item_id)
		&& let Some(request) = evidence::item_request(&entry.work_id, thread, turn, item)
	{
		let show = signal(false);
		page = page.child(actions().child(action("Read source", move || show.set(true)))).child(
			when(move || show.get(), move || evidence::native_item(client, Some(request.clone()))),
		);
	}
	page
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_receipt_never_substitutes_for_an_assessment() {
		let mut event = AgentExchangeDto {
			event_id: 1,
			source_event_id: "record".into(),
			work_id: "owner".into(),
			other_work_id: None,
			target_dispatch_state: None,
			thread_id: None,
			turn_id: None,
			item_id: None,
			instruction_event_id: None,
			excerpt: "Draft".into(),
			truncated: false,
			kind: Kind::Instruction,
			delivered_turn_id: None,
			assessment: None,
			assessment_note: None,
			outcome: None,
			created_at_micros: 0,
			collaboration: None,
		};
		assert_eq!(state(&event), "Delivery unconfirmed");
		event.delivered_turn_id = Some("turn".into());
		assert_eq!(state(&event), "Delivered");
		event.kind = Kind::Result;
		event.outcome = Some("interrupted".into());
		assert_eq!(state(&event), "Check result");
		event.outcome = Some("completed".into());
		assert_eq!(state(&event), "To review");
		event.assessment = Some(Assessment::Accepted);
		assert_eq!(state(&event), "Accepted");
	}
}
