//! Local input that is still missing a delivery receipt. A read never sends input.
use std::rc::Rc;

use nsh_core::prelude::{
	self, Element as _, Interactive as _, IntoElement, Memo, ParentElement as _, Resource, Signal,
	Styled as _, View,
};

use crate::{
	client, requests,
	settings::{self},
	timeline::{self, Client, Item},
};
use decodex_protocol::{
	AgentClient, AgentDispatchStateDto, AgentHistoryEntryDto, AgentHistoryResult,
	AgentInputReceiptsResult, AgentPendingEventDto, DesktopMessageState, EntityId,
};

#[derive(Clone, Copy)]
pub(super) struct Delivery {
	archived: bool,
	after: Signal<Option<i64>>,
	live: Memo<Vec<String>>,
	ready: Memo<Option<EntityId>>,
	rows: Resource<Page, ()>,
}
impl Delivery {
	pub fn new(client: Client, archived: bool) -> Self {
		let after = prelude::signal(None);
		// Local history can contain another accepted message before Codex starts its turn.
		// Use the same snapshot as the conversation. Never poll receipts during a live turn.
		let live = prelude::computed(move || {
			if archived || !client.connected.get() || client.pending.get().is_some() {
				return Vec::new();
			}

			live_queue(client).unwrap_or_default()
		});
		let ready = prelude::computed(move || {
			if archived
				|| !client.connected.get()
				|| client.pending.get().is_some()
				|| client.prompt.busy.get()
				|| client.input_preview().is_some()
			{
				return None;
			}

			let id = client.selected.get()?;
			let snapshot = client.snapshot.get()?;
			let work = snapshot.work_items.iter().find(|w| w.id == id)?;

			if matches!(
				work.dispatch_state,
				AgentDispatchStateDto::Running | AgentDispatchStateDto::Dispatching
			) || snapshot.connection_initializing
				|| snapshot.archived_work_ids.contains(&id)
			{
				return None;
			}

			work.codex_thread_id.as_ref()?;

			EntityId::new(id).ok()
		});
		// The history window may be shorter than the list of pending messages.
		// Changes in the visible delivery evidence should invalidate the independent page.
		let visible = prelude::computed(move || {
			client.history.with(|history| match history.as_deref() {
				Some(AgentHistoryResult::Available { entries, .. }) =>
					entries.iter().filter(|e| unconfirmed(e)).map(|e| e.id).collect::<Vec<_>>(),
				_ => vec![],
			})
		});
		let rows = prelude::resource(
			move || Some((ready.get()?, client.profile.get()?, after.get(), visible.get())),
			|(id, profile, after, _), _| async move {
				let result = crate::background(async move {
					AgentClient::new(profile).input_receipts(id, after).await
				})
				.await
				.map_err(|_| ())?
				.map_err(|_| ())?;
				let AgentInputReceiptsResult::Available { entries, next_after, shortened, .. } =
					result
				else {
					return Err(());
				};

				Ok(Page {
					entries: entries.into_iter().filter(unconfirmed).collect(),
					next: next_after,
					shortened,
				})
			},
		);

		Self { archived, after, live, ready, rows }
	}

	pub fn showing(self, client: Client) -> bool {
		(!self.archived && client.has_local_input())
			|| self.live.with(|messages| !messages.is_empty())
			|| self.ready.get().is_some()
				&& (self.after.get().is_some()
					|| self.rows.error().is_some()
					|| self.rows.with(|page| {
						page.is_some_and(|p| !p.entries.is_empty() || p.next.is_some())
					}))
	}

	pub fn panel(self, client: Client) -> impl IntoElement {
		prelude::dynamic(move || {
			if !self.showing(client) {
				return prelude::view();
			}

			let mut group = prelude::view()
				.w_full()
				.max_w(prelude::px(880.))
				.gap(prelude::px(6.))
				.mt(prelude::px(16.))
				.items_end();

			for (key, input) in client.local_inputs() {
				let failed = input.state == DesktopMessageState::Failed;
				let title = if failed { "Not sent" } else { "Delivery unconfirmed" };
				let mut status = prelude::view()
					.flex_row()
					.items_center()
					.flex_wrap()
					.justify_end()
					.gap(prelude::px(4.))
					.child(timeline::caption(title).text_color(|| prelude::rgb(super::warning())));

				if failed {
					if client.can_resend(&input) {
						let id = key.clone();

						status = status.child(button("Resend", move || client.resend(&id)));
					}
					if client.pending.get().is_none() {
						status = status.child(button("Dismiss", move || {
							if client.pending.get_untracked().is_none()
								&& client.book.messages.with_untracked(|all| {
									all.get(&key).is_some_and(|input| {
										input.state == DesktopMessageState::Failed
									})
								}) {
								client.book.resolve(client, key.as_str(), None);
							}
						}));
					}
				} else if client.checking.with(|set| set.contains(&key)) {
					status = status.child(timeline::caption("Checking…"));
				} else if client.connected.get() {
					status = status.child(button("Check status", move || client.check_input(&key)));
				}

				group = group.child(bubble(client::preview(&input))).child(status);

				if let Some(error) = &input.error {
					group = group.child(
						prelude::view()
							.max_w(prelude::relative(0.78))
							.child(timeline::caption(error).selectable(true)),
					);
				}
			}
			for text in self.live.get() {
				group = group.child(bubble(text)).child(timeline::caption("Queued"));
			}

			let Some(work) = self.ready.get() else {
				return group;
			};

			if self.after.get().is_some() {
				group =
					group.child(button("First unconfirmed inputs", move || self.after.set(None)));
			}
			if self.rows.error().is_some() {
				return group
					.child(timeline::caption("Delivery records unavailable."))
					.child(button("Check status", move || self.rows.refetch()));
			}

			self.rows.with(|page| {
				let Some(page) = page else {
					return group.child(timeline::caption("Loading delivery records…"));
				};

				for entry in &page.entries {
					group = group.child(bubble(entry.text.clone()));

					if client.snapshot.with(|s| {
						s.as_ref().is_some_and(|s| {
							s.work_items.iter().find(|w| w.id == work.as_str()).is_some_and(|w| {
								queued(w.dispatch_state, &s.pending_events, &w.id, entry.id)
							})
						})
					}) {
						group = group.child(timeline::caption("Queued"));

						continue;
					}

					group = group.child(button("Delivery unconfirmed. Check status", move || {
						client.refresh();
						self.rows.refetch();
					}));
				}

				if page.shortened {
					group = group.child(timeline::caption("Some local input text is shortened."));
				}

				if let Some(next) = page.next {
					group = group.child(button("More unconfirmed inputs", move || {
						self.after.set(Some(next))
					}));
				} else if page.entries.is_empty() {
					group =
						group.child(timeline::caption("No more unconfirmed inputs on this page."));
				}

				group
			})
		})
	}
}

#[derive(Default)]
struct Page {
	entries: Vec<AgentHistoryEntryDto>,
	shortened: bool,
	next: Option<i64>,
}

pub(super) fn surface(v: View) -> View {
	v.max_w(prelude::px(520.))
		.px(prelude::px(14.))
		.py(prelude::px(7.))
		.rounded(prelude::px(14.))
		.bg(|| prelude::rgba(settings::palette().message_material))
}

pub(super) fn refused(client: Client, id: i64, item: Memo<Rc<Item>>) -> View {
	prelude::view()
		.self_end()
		.max_w(prelude::relative(0.78))
		.pr(prelude::px(14.))
		.flex_row()
		.items_center()
		.flex_wrap()
		.justify_end()
		.gap(prelude::px(4.))
		.child(
			prelude::text(move || item.with(|message| message.text.clone()))
				.selectable(true)
				.text_size(prelude::px(11.))
				.line_height(prelude::px(16.))
				.text_color(|| prelude::rgb(super::warning())),
		)
		.child(requests::recovery(client, id))
}

fn live_queue(client: Client) -> Option<Vec<String>> {
	let snapshot = client.snapshot.get()?;
	let id = client.selected.get()?;

	if snapshot.connection_initializing
		|| snapshot.pending_events.is_empty()
		|| snapshot.archived_work_ids.contains(&id)
	{
		return None;
	}

	let work = snapshot.work_items.iter().find(|w| w.id == id)?;

	if !matches!(
		work.dispatch_state,
		AgentDispatchStateDto::Dispatching | AgentDispatchStateDto::Running
	) || client.timeline.with(|pages| pages.is_empty())
		|| client.input_preview().is_some()
	{
		return None;
	}

	let history = client.history.get()?;
	let AgentHistoryResult::Available { entries, .. } = history.as_ref() else {
		return None;
	};

	Some(
		entries
			.iter()
			.filter(|entry| {
				entry.kind == "user"
					&& unconfirmed(entry)
					&& queued(work.dispatch_state, &snapshot.pending_events, &id, entry.id)
			})
			.map(|entry| entry.text.clone())
			.collect(),
	)
}

fn unconfirmed(entry: &AgentHistoryEntryDto) -> bool {
	entry.kind != "unsent_input"
		&& entry.receipt.as_ref().is_some_and(|r| {
			r.unsent_reason.is_none()
				&& !r.disposed
				&& r.delivered_turn_id.is_none()
				&& matches!(
					r.event_kind.as_str(),
					"user_message" | "async_question_answer" | "work_instruction"
				)
		})
}

// The service can accept a message before the scheduler claims its turn.
// A queued event has no native receipt yet. An unknown dispatch still needs recovery.
fn queued(
	state: AgentDispatchStateDto,
	events: &[AgentPendingEventDto],
	work: &str,
	id: i64,
) -> bool {
	events.iter().any(|e| {
		e.work_item_id == work
			&& e.id == id
			&& !e.delivery_claimed
			&& match state {
				AgentDispatchStateDto::Idle => true,
				AgentDispatchStateDto::Running | AgentDispatchStateDto::Dispatching =>
					e.event_kind == "user_message",
				_ => false,
			}
	})
}

fn button(label: &'static str, press: impl Fn() + 'static) -> View {
	timeline::control(label)
		.self_end()
		.px(prelude::px(8.))
		.min_h(prelude::px(24.))
		.on_press(press)
		.child(timeline::caption(label))
}

fn bubble(message: String) -> View {
	prelude::view().max_w(prelude::relative(0.78)).child(
		surface(prelude::view()).child(
			prelude::text(message)
				.selectable(true)
				.text_size(prelude::px(12.5))
				.line_height(prelude::px(20.))
				.text_color(|| prelude::rgb(settings::ink())),
		),
	)
}

#[cfg(test)]
mod tests {
	use crate::timeline::delivery::{self, AgentDispatchStateDto, AgentPendingEventDto};

	#[test]
	fn queued_requires_the_exact_unclaimed_input_and_a_known_dispatch() {
		let mut events = [AgentPendingEventDto {
			id: 9,
			work_item_id: "visit".into(),
			event_kind: "user_message".into(),
			created_at_micros: 1,
			source_event_id: "edit".into(),
			is_blocking: None,
			delivery_claimed: false,
		}];

		assert!(delivery::queued(AgentDispatchStateDto::Idle, &events, "visit", 9));
		assert!(!delivery::queued(AgentDispatchStateDto::Idle, &events, "other", 9));
		assert!(!delivery::queued(AgentDispatchStateDto::Idle, &events, "visit", 8));
		assert!(!delivery::queued(AgentDispatchStateDto::Unknown, &events, "visit", 9));
		assert!(delivery::queued(AgentDispatchStateDto::Running, &events, "visit", 9));
		assert!(delivery::queued(AgentDispatchStateDto::Dispatching, &events, "visit", 9));

		events[0].event_kind = "grok_result".into();

		assert!(!delivery::queued(AgentDispatchStateDto::Running, &events, "visit", 9));

		events[0].event_kind = "user_message".into();
		events[0].delivery_claimed = true;

		assert!(!delivery::queued(AgentDispatchStateDto::Running, &events, "visit", 9));
		assert!(!delivery::queued(AgentDispatchStateDto::Idle, &events, "visit", 9));
	}
}
