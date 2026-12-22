//! Local input that is still missing a delivery receipt. A read never sends input.
use super::{Client, caption, control};
use crate::settings::{ink, palette};
use decodex_protocol::{
	AgentClient, AgentDispatchStateDto as State, AgentHistoryEntryDto as Entry,
	AgentHistoryResult as History, AgentInputReceiptsResult as Receipts,
	DesktopMessageState as DeliveryState, EntityId,
};
use nsh_core::prelude::{
	Element, Interactive, IntoElement, Memo, ParentElement, Resource, Signal, Styled, View,
	computed, dynamic, px, relative, rgb, rgba, signal, text, view,
};

#[derive(Default)]
struct Page {
	entries: Vec<Entry>,
	shortened: bool,
	next: Option<i64>,
}

fn unconfirmed(entry: &Entry) -> bool {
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

#[derive(Clone, Copy)]
pub(super) struct Delivery {
	archived: bool,
	after: Signal<Option<i64>>,
	ready: Memo<Option<EntityId>>,
	rows: Resource<Page, ()>,
}

impl Delivery {
	pub fn new(client: Client, archived: bool) -> Self {
		let after = signal(None);
		// Only query after a turn settles. A live input is already in the transcript.
		let ready = computed(move || {
			if archived
				|| !client.connected.get()
				|| client.pending.get().is_some()
				|| client.input_preview().is_some()
			{
				return None;
			}
			let id = client.selected.get()?;
			let snapshot = client.snapshot.get()?;
			let work = snapshot.work_items.iter().find(|w| w.id == id)?;
			if matches!(work.dispatch_state, State::Running | State::Dispatching)
				|| snapshot.connection_initializing
				|| snapshot.archived_work_ids.contains(&id)
			{
				return None;
			}
			work.codex_thread_id.as_ref()?;
			EntityId::new(id).ok()
		});
		// The history window may be shorter than the list of pending messages.
		// Changes in the visible delivery evidence should invalidate the independent page.
		let visible = computed(move || {
			client.history.with(|history| match history.as_deref() {
				Some(History::Available { entries, .. }) =>
					entries.iter().filter(|e| unconfirmed(e)).map(|e| e.id).collect::<Vec<_>>(),
				_ => vec![],
			})
		});
		let rows = nsh_core::prelude::resource(
			move || Some((ready.get()?, client.profile.get()?, after.get(), visible.get())),
			|(id, profile, after, _), _| async move {
				let result = crate::background(async move {
					AgentClient::new(profile).input_receipts(id, after).await
				})
				.await
				.map_err(|_| ())?
				.map_err(|_| ())?;
				let Receipts::Available { entries, next_after, shortened, .. } = result else {
					return Err(());
				};
				Ok(Page {
					entries: entries.into_iter().filter(unconfirmed).collect(),
					next: next_after,
					shortened,
				})
			},
		);
		Self { archived, after, ready, rows }
	}

	pub fn showing(self, client: Client) -> bool {
		(!self.archived && client.has_local_input())
			|| self.ready.get().is_some()
				&& (self.after.get().is_some()
					|| self.rows.error().is_some()
					|| self.rows.with(|page| {
						page.is_some_and(|p| !p.entries.is_empty() || p.next.is_some())
					}))
	}

	pub fn panel(self, client: Client) -> impl IntoElement {
		dynamic(move || {
			if !self.showing(client) {
				return view();
			}
			let mut group = view().w_full().max_w(px(880.)).gap(px(6.)).mt(px(16.)).items_end();
			for (key, input) in client.local_inputs() {
				let failed = input.state == DeliveryState::Failed;
				let title = if failed { "Not sent" } else { "Delivery unconfirmed" };
				let mut status = view()
					.flex_row()
					.items_center()
					.flex_wrap()
					.justify_end()
					.gap(px(4.))
					.child(caption(title).text_color(|| rgb(super::warning())));
				if failed {
					if client.can_resend(&input) {
						let id = key.clone();
						status = status.child(button("Resend", move || client.resend(&id)));
					}
					if client.pending.get().is_none() {
						status = status.child(button("Dismiss", move || {
							if client.pending.get_untracked().is_none()
								&& client.book.messages.with_untracked(|all| {
									all.get(&key)
										.is_some_and(|input| input.state == DeliveryState::Failed)
								}) {
								client.book.resolve(client, key.as_str(), None);
							}
						}));
					}
				} else if client.checking.with(|set| set.contains(&key)) {
					status = status.child(caption("Checking…"));
				} else if client.connected.get() {
					status = status.child(button("Check status", move || client.check_input(&key)));
				}
				group = group.child(bubble(crate::client::preview(&input))).child(status);
				if let Some(error) = &input.error {
					group = group
						.child(view().max_w(relative(0.78)).child(caption(error).selectable(true)));
				}
			}
			if self.ready.get().is_none() {
				return group;
			}
			if self.after.get().is_some() {
				group =
					group.child(button("First unconfirmed inputs", move || self.after.set(None)));
			}
			if self.rows.error().is_some() {
				return group
					.child(caption("Delivery records unavailable."))
					.child(button("Check status", move || self.rows.refetch()));
			}
			self.rows.with(|page| {
				let Some(page) = page else {
					return group.child(caption("Loading delivery records…"));
				};
				for entry in &page.entries {
					group = group.child(bubble(entry.text.clone())).child(button(
						"Delivery unconfirmed. Check status",
						move || {
							client.refresh();
							self.rows.refetch();
						},
					));
				}
				if page.shortened {
					group = group.child(caption("Some local input text is shortened."));
				}
				if let Some(next) = page.next {
					group = group.child(button("More unconfirmed inputs", move || {
						self.after.set(Some(next))
					}));
				} else if page.entries.is_empty() {
					group = group.child(caption("No more unconfirmed inputs on this page."));
				}
				group
			})
		})
	}
}

fn button(label: &'static str, press: impl Fn() + 'static) -> View {
	control(label).self_end().px(px(8.)).min_h(px(24.)).on_press(press).child(caption(label))
}

pub(super) fn surface(v: View) -> View {
	v.max_w(px(520.))
		.px(px(14.))
		.py(px(7.))
		.rounded(px(14.))
		.bg(|| rgba(palette().message_material))
}

fn bubble(message: String) -> View {
	view().max_w(relative(0.78)).child(
		surface(view()).child(
			text(message)
				.selectable(true)
				.text_size(px(12.5))
				.line_height(px(20.))
				.text_color(|| rgb(ink())),
		),
	)
}

pub(super) fn refused(client: Client, id: i64, item: Memo<std::rc::Rc<super::Item>>) -> View {
	view()
		.self_end()
		.max_w(relative(0.78))
		.pr(px(14.))
		.flex_row()
		.items_center()
		.flex_wrap()
		.justify_end()
		.gap(px(4.))
		.child(
			text(move || item.with(|message| message.text.clone()))
				.selectable(true)
				.text_size(px(11.))
				.line_height(px(16.))
				.text_color(|| rgb(super::warning())),
		)
		.child(crate::requests::recovery(client, id))
}
