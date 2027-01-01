//! Global collaboration receipts remain bound to the observed runtime. The owning chat handles
//! replies.
use std::{collections::BTreeSet, time::Duration};

use nsh_core::prelude::{
	self, Element as _, FluentBuilder as _, FontWeight, Memo, ParentElement as _, Resource, Signal,
	Styled as _, View,
};

use crate::{
	Client,
	attention::{self, Request},
	composer, timeline,
	work::{self, evidence, graph::LatestReply, relations::data},
	workspace,
};
use decodex_protocol::{
	AgentClient, AgentExchangeAssessment, AgentExchangeDto, AgentExchangeKind,
	AgentExchangeQuestionDto, AgentExchangesResult, AgentSnapshotDto, ClientProfile, EntityId,
};

pub(super) fn empty(title: &'static str, detail: Option<&'static str>) -> View {
	prelude::view()
		.flex_1()
		.min_h_0()
		.items_center()
		.justify_center()
		.text_center()
		.px(prelude::px(28.))
		.py(prelude::px(8.))
		.gap(prelude::px(4.))
		.child(prelude::view().mb(prelude::px(4.)).child(crate::icon(
			"team-members",
			28.,
			crate::work::ink,
		)))
		.child(
			prelude::text(title)
				.font_weight(FontWeight::MEDIUM)
				.text_size(prelude::px(12.5))
				.line_height(prelude::px(19.))
				.text_color(|| prelude::rgb(work::ink()))
				.text_center(),
		)
		.when_some(detail, |v, caption| {
			v.child(
				prelude::text(caption)
					.max_w(prelude::px(176.))
					.text_size(prelude::px(10.5))
					.line_height(prelude::px(16.))
					.text_color(|| prelude::rgb(work::muted()))
					.text_center(),
			)
		})
}

pub(crate) fn collaboration(client: Client) -> View {
	let session = work::source(client);
	let cursors = prelude::signal(Vec::<i64>::new());
	let chosen = prelude::signal(None::<(i64, String)>);

	prelude::effect(move || {
		session.get();
		cursors.set(Vec::new());
		chosen.set(None);
	});

	let records = exchanges(client, session, cursors, chosen);
	let overview = prelude::computed(move || chosen.get().is_none() && cursors.get().is_empty());
	let no_items = prelude::computed(move || {
		if !overview.get() || records.error().is_some() || !client.connected.get() {
			return false;
		}

		let Some((_, Some(runtime))) = session.get() else { return false };
		let idle = records.with(|saved| {
			matches!(saved,Some((None, AgentExchangesResult::Available {
            source,entries,questions,questions_truncated:false,next_before:None,
        })) if *source==runtime && entries.is_empty() && questions.is_empty())
		});

		idle && client.snapshot.with(|snapshot| {
			snapshot.as_ref().is_some_and(|s| attention::prompts(client, s).is_empty())
		}) && client.timeline.with(|pages| timeline::latest_discussion(pages).next().is_none())
	});

	prelude::view()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.overflow_hidden()
		.child(prelude::dynamic(move || {
			if chosen.get().is_some() {
				work::reference_header("Exchange", Some(move || chosen.set(None)))
			} else {
				work::reference_header("Agent messages", Some(super::reset_inspector))
			}
		}))
		.child(prelude::when(
			move || overview.get() && composer::speed_target(client).is_some(),
			move || speed_button(client),
		))
		.child(
			prelude::when(
				move || no_items.get(),
				|| {
					empty(
						"No exchanges yet",
						Some("Agent discussions and cited files appear here."),
					)
				},
			)
			.otherwise(move || {
				prelude::view().flex_1().min_h_0().px(prelude::px(16.)).py(prelude::px(5.)).child(
					work::rows(
						prelude::view()
							.gap(prelude::px(6.))
							.child(prelude::when(
								move || overview.get() && client.connected.get(),
								move || {
									let open = prelude::signal(BTreeSet::new());

									prelude::effect(move || {
										client.selected.get();
										session.get();
										open.set(BTreeSet::new());
									});

									prelude::view()
										.gap(prelude::px(4.))
										.child(prelude::dynamic(move || {
											client
												.snapshot
												.get()
												.map(|snapshot| requests(client, &snapshot))
										}))
										.child(prelude::dynamic(move || native_calls(client, open)))
								},
							))
							.child(prelude::dynamic(move || {
								let Some(snapshot) = client.snapshot.get() else {
									return prelude::view()
										.child(work::note("Connect to see collaboration."));
								};
								let Some((_, Some(runtime))) = session.get() else {
									return prelude::view().child(if client.connected.get() {
										work::note(
											"No live Agent session. Open a conversation to see new exchanges.",
										)
									} else {
										work::note("Connect to see Agent exchanges.")
									});
								};

								exchange_page(client, &snapshot, &runtime, cursors, chosen, records)
							})),
					),
				)
			}),
		)
}

fn exchanges(
	client: Client,
	session: Memo<Option<(ClientProfile, Option<EntityId>)>>,
	cursors: Signal<Vec<i64>>,
	chosen: Signal<Option<(i64, String)>>,
) -> Resource<(Option<i64>, AgentExchangesResult), ()> {
	let records = prelude::resource(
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

	prelude::set_interval(Duration::from_secs(4), move || {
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

fn speed_button(client: Client) -> View {
	prelude::view().px(prelude::px(16.)).child(
		work::control("Subagent speed…", move || super::open_speed(client))
			.min_h(prelude::px(26.))
			.flex_row()
			.items_center()
			.px(prelude::px(9.))
			.py(prelude::px(4.))
			.gap(prelude::px(7.))
			.bg(prelude::rgba(work::tint()))
			.child(crate::icon("activity-performance", 12., crate::work::ink))
			.child(
				prelude::text("Subagent speed…")
					.flex_1()
					.text_size(prelude::px(11.5))
					.line_height(prelude::px(17.))
					.text_color(|| prelude::rgb(work::ink())),
			),
	)
}

fn exchange_page(
	client: Client,
	snapshot: &AgentSnapshotDto,
	runtime: &EntityId,
	cursors: Signal<Vec<i64>>,
	chosen: Signal<Option<(i64, String)>>,
	records: Resource<(Option<i64>, AgentExchangesResult), ()>,
) -> View {
	let history = cursors.get();
	let mut page = prelude::view().gap(prelude::px(6.));

	if records.error().is_some() {
		page = page
			.child(work::note("Refresh failed. Previously loaded details may be outdated."))
			.child(work::actions().child(work::action("Refresh", move || records.refetch())));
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
			return page.child(work::note(if records.loading() {
				"Reading collaboration…"
			} else {
				"Collaboration is unavailable."
			}));
		};

		if let Some((id, key)) = chosen.get() {
			let Some(entry) = entries.iter().find(|e| e.event_id == id && e.source_event_id == key)
			else {
				return page.child(work::note("This receipt is no longer on the current page."));
			};

			return page.child(detail(client, snapshot, entry));
		}

		if before.is_some() {
			page = page.child(work::actions().child(work::action("Newer exchanges", move || {
				cursors.update(|list| {
					list.pop();
				})
			})));
		} else {
			let prompts = attention::prompts(client, snapshot);

			for question in questions {
				// The exchanges reader can lag one snapshot behind a submitted reply.
				// Show only the pending question its conversation can currently answer.
				if question.pending {
					let key = attention::question_key(
						&question.work_id,
						&question.thread_id,
						&question.question.id,
					);

					if !prompts.iter().any(|p| p.key == key) {
						continue;
					}
				}

				page = page.child(question_row(client, snapshot, question));
			}

			if *questions_truncated {
				page = page.child(work::note("Open the original chats for earlier questions."));
			}
		}
		if !entries.is_empty() {
			page = page.child(work::heading("Exchanges"));
		}

		for entry in entries {
			let key = (entry.event_id, entry.source_event_id.clone());
			let label = format!("{} ({})", name(snapshot, &entry.work_id), state(entry));

			page = page.child(
				work::control(label.clone(), move || chosen.set(Some(key.clone())))
					.child(work::body(label).number_of_lines(2))
					.child(work::note(&entry.excerpt).number_of_lines(2)),
			);
		}

		page.when_some(*next_before, |v, cursor| {
			v.child(work::actions().child(work::action("Older exchanges", move || {
				cursors.update(|list| list.push(cursor))
			})))
		})
	})
}

fn name<'a>(snapshot: &'a AgentSnapshotDto, id: &'a str) -> &'a str {
	snapshot
		.work_items
		.iter()
		.find(|item| item.id == id)
		.map_or_else(|| work::agent_name(snapshot, id), |item| work::title(snapshot, item))
}

fn requests(client: Client, snapshot: &AgentSnapshotDto) -> View {
	prelude::view().gap(prelude::px(4.)).children(
		attention::prompts(client, snapshot)
			.into_iter()
			.filter(|p| p.kind != Request::Question)
			.map(|p| {
				let label = format!("{} ({})", p.caption(true), p.kind.reason());

				work::control(label.clone(), move || p.open(client)).child(work::body(label))
			}),
	)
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

	work::group()
		.child(
			work::control(label.clone(), move || workspace::reveal_request(client, chat.clone()))
				.child(work::note(label))
				.child(work::body(&question.question.title)),
		)
		.when_some(question.answer.as_ref(), |v, reply| {
			v.child(work::note(format!("Reply: {}", reply.text)).selectable(true))
				.when(reply.truncated, |v| {
					v.child(work::note("Open the chat to read the full reply."))
				})
		})
}

fn native_calls(client: Client, open: Signal<BTreeSet<(String, String, String)>>) -> View {
	let timeline = client.timeline.get();
	let mut list = prelude::view().gap(prelude::px(4.));

	for (index, (turn, item, call)) in timeline::latest_discussion(&timeline).enumerate() {
		if index == 0 {
			list = list.child(work::heading("In this chat"));
		}

		let key = (call.sender_thread_id.clone(), turn.to_owned(), item.to_owned());
		let read = key.clone();
		let show = prelude::computed(move || open.with(|keys| keys.contains(&read)));
		let reply = client
			.selected
			.get_untracked()
			.and_then(|id| LatestReply::for_event(&id, turn, item, call));
		let expanded = prelude::signal(false);
		let label = data::native_label(call).to_owned();
		let value = call.clone();

		list = list
			.child(
				work::control(label.clone(), move || {
					open.update(|keys| {
						if !keys.remove(&key) {
							keys.insert(key.clone());
						}
					})
				})
				.child(work::body(label))
				.when(!call.prompt.is_empty(), |v| {
					v.child(work::note(&call.prompt).number_of_lines(2))
				}),
			)
			.child(prelude::when(
				move || show.get(),
				move || {
					prelude::view()
						.gap(prelude::px(4.))
						.child(timeline::participant_links(
							client,
							&value.sender_thread_id,
							&value.receiver_thread_ids,
						))
						.when_some(reply.clone(), |v, source| {
							v.child(source.disclosure(client, expanded))
						})
						.child(work::note(data::native_source(&value)).selectable(true))
						.when_some(super::message_note(&value), |v, text| {
							v.child(work::note(text).selectable(true))
						})
						.when_some(super::creation_label(&value), |v, text| {
							v.child(work::note(text).selectable(true))
						})
						.when(!value.prompt.is_empty(), |v| {
							v.child(work::body(&value.prompt).selectable(true))
						})
						.children(value.results.iter().map(|result| {
							work::note(format!(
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
		AgentExchangeKind::NotSent => "Not sent",
		AgentExchangeKind::Instruction | AgentExchangeKind::PeerInstruction =>
			if entry.delivered_turn_id.is_some() {
				"Delivered"
			} else {
				"Delivery unconfirmed"
			},
		AgentExchangeKind::PeerResult =>
			if entry.collaboration.as_ref().is_some_and(|p| !p.current) {
				"Earlier contribution"
			} else {
				"Contribution"
			},
		AgentExchangeKind::Result => match entry.assessment {
			Some(AgentExchangeAssessment::Accepted) => "Accepted",
			Some(AgentExchangeAssessment::FollowUp) => "Changes requested",
			Some(AgentExchangeAssessment::Wait) => "Waiting",
			Some(AgentExchangeAssessment::UserDecision) => "Needs you",
			None if entry.outcome.as_deref() == Some("completed") => "To review",
			None => "Check result",
		},
	}
}

fn detail(client: Client, snapshot: &AgentSnapshotDto, entry: &AgentExchangeDto) -> View {
	let chat = entry.work_id.clone();
	let mut page = work::group()
		.child(work::heading(format!("{} ({})", name(snapshot, &chat), state(entry))))
		.child(work::body(&entry.excerpt).selectable(true))
		.when(entry.truncated, |v| v.child(work::note("The excerpt is incomplete.")))
		.child(
			work::note(format!("Event: {}\nSource: {}", entry.event_id, entry.source_event_id))
				.selectable(true),
		)
		.when_some(entry.delivered_turn_id.as_ref(), |v, turn| {
			v.child(work::note(format!("Receiving turn: {turn}")))
		})
		.when_some(entry.outcome.as_ref(), |v, outcome| {
			v.child(work::note(format!("Turn outcome: {outcome}")))
		})
		.when_some(entry.assessment_note.as_ref(), |v, text| {
			v.child(work::body(format!("Assessment: {text}")).selectable(true))
		})
		.child(work::actions().child(work::action("Open chat", move || client.open(chat.clone()))));

	if let Some(other) = entry.other_work_id.as_ref() {
		let label = format!("Open {}", name(snapshot, other));
		let id = other.clone();

		page = page.child(
			work::control(label.clone(), move || client.open(id.clone())).child(work::body(label)),
		);
	}
	if let Some(peer) = entry.collaboration.as_ref() {
		let id = peer.work_id.clone();

		page = page
			.child(
				work::note(format!(
					"Task: {id}\nRequest: {}\nInstruction: {}",
					peer.request_id, peer.instruction_id
				))
				.selectable(true),
			)
			.when(!peer.current, |v| v.child(work::note("This is an earlier instruction.")))
			.when_some(peer.state.as_ref(), |v, state| {
				v.child(work::note(format!("State: {state}")))
			})
			.when_some(peer.outcome.as_ref(), |v, outcome| {
				v.child(work::note(format!("Outcome: {outcome}")))
			})
			.when_some(peer.note.as_ref(), |v, n| v.child(work::body(n).selectable(true)))
			.child(
				work::actions()
					.child(work::action("Open task", move || work::open_work(client, id.clone()))),
			);
	}
	if let (Some(thread), Some(turn), Some(item)) =
		(&entry.thread_id, &entry.turn_id, &entry.item_id)
		&& let Some(request) = evidence::item_request(&entry.work_id, thread, turn, item)
	{
		let show = prelude::signal(false);

		page = page
			.child(work::actions().child(work::action("Read source", move || show.set(true))))
			.child(prelude::when(
				move || show.get(),
				move || evidence::native_item(client, Some(request.clone())),
			));
	}

	page
}

#[cfg(test)]
mod tests {
	use crate::work::exchanges::{
		self, AgentExchangeAssessment, AgentExchangeDto, AgentExchangeKind,
	};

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
			kind: AgentExchangeKind::Instruction,
			delivered_turn_id: None,
			assessment: None,
			assessment_note: None,
			outcome: None,
			created_at_micros: 0,
			collaboration: None,
		};

		assert_eq!(exchanges::state(&event), "Delivery unconfirmed");

		event.delivered_turn_id = Some("turn".into());

		assert_eq!(exchanges::state(&event), "Delivered");

		event.kind = AgentExchangeKind::Result;
		event.outcome = Some("interrupted".into());

		assert_eq!(exchanges::state(&event), "Check result");

		event.outcome = Some("completed".into());

		assert_eq!(exchanges::state(&event), "To review");

		event.assessment = Some(AgentExchangeAssessment::Accepted);

		assert_eq!(exchanges::state(&event), "Accepted");
	}
}
