//! A turn may contain several scheduled deliveries. Read by its original thread and turn.
//! The normal history catalog is paged separately and need not contain this run.
use nsh_core::prelude::{self, AccessibilityRole, Element as _, Owner, Stored};

use crate::{
	Section,
	work::{
		self, automations,
		automations::{
			Accessible, AgentAutomationRun, AgentAutomationSchedule, AgentClient, Client,
			ClientProfile, EntityId, FluentBuilder, Interactive, ParentElement, Reader, Signal,
			Styled, View, catalog,
		},
	},
};
use decodex_protocol::{AgentScheduledFollowupOccurrence, AgentScheduledFollowupResult};

#[derive(Clone, PartialEq)]
pub(crate) struct Delivery {
	binding: Binding,
	items: Vec<AgentScheduledFollowupOccurrence>,
	after: Option<i64>,
}
impl Delivery {
	pub(super) fn first(&self) -> &AgentScheduledFollowupOccurrence {
		&self.items[0]
	}

	pub(super) fn key(&self) -> Option<AgentAutomationSchedule> {
		let key = schedule(self.first());

		key.is_valid().then_some(key)
	}
}

#[derive(Clone, Copy)]
pub(super) struct Linked {
	pub(super) visible: Signal<bool>,
	data: Signal<Option<Delivery>>,
	loading: Signal<bool>,
	failed: Signal<bool>,
	profile: Stored<ClientProfile>,
	owner: Owner,
}
impl Linked {
	pub(super) fn new(client: Client, profile: ClientProfile) -> Self {
		let delivery = client.delivery.replace(None);

		Self {
			visible: prelude::signal(delivery.is_some()),
			data: prelude::signal(delivery),
			loading: prelude::signal(false),
			failed: prelude::signal(false),
			profile: prelude::stored(profile),
			owner: Owner::current(),
		}
	}

	pub(super) fn with_items<T>(
		self,
		read: impl FnOnce(&[AgentScheduledFollowupOccurrence]) -> T,
	) -> T {
		self.data.with(|d| read(d.as_ref().map_or(&[], |x| x.items.as_slice())))
	}

	pub(super) fn key(self) -> Option<AgentAutomationSchedule> {
		self.data.with_untracked(|d| d.as_ref().and_then(Delivery::key))
	}

	fn next(self) {
		if self.loading.get_untracked() {
			return;
		}

		let Some((binding, after)) = self.data.with_untracked(|d| {
			d.as_ref().and_then(|delivery| Some((delivery.binding.clone(), delivery.after?)))
		}) else {
			return;
		};

		self.loading.set(true);
		self.failed.set(false);

		self.owner.run(|| {
			prelude::spawn(async move {
				let result = binding.read(self.profile.get(), Some(after)).await;

				self.loading.set(false);

				match result {
					Err(_) => self.failed.set(true),
					Ok(page) => self.data.update(|d| {
						if let Some(current) = d {
							current.items.extend(page.items);

							current.after = page.after;
						}
					}),
				}
			})
		});
	}

	pub(super) fn panel(
		self,
		client: Client,
		history: Reader,
		picked: Signal<Option<AgentAutomationSchedule>>,
		wide: bool,
	) -> View {
		prelude::view().flex_1().min_h_0().child(prelude::dynamic(move || {
			let data = self.data.get()?;
			let snapshot = client.snapshot.get()?;
			let multiple = data.items.len() > 1;
			let name = if multiple {
				"Scheduled follow-ups".to_owned()
			} else {
				automations::title(&snapshot, &schedule(data.first()))
			};
			let mut content = prelude::view()
				.gap(prelude::px(12.))
				.pb(prelude::px(12.))
				.when(wide, |v| v.pl(prelude::px(8.)).pr(prelude::px(28.)));

			for receipt in &data.items {
				let key = schedule(receipt);
				let title = automations::title(&snapshot, &key);
				let (status, message) = history.history.with(|h| {
					let run = data.binding.run(&h.runs, receipt);

					(run.map(|r| r.status), run.and_then(|r| super::run_message(client, r)))
				});
				let subtitle = status.map_or_else(
					|| "Scheduled run".into(),
					|s| format!("Scheduled run ({})", automations::run_status(&s)),
				);
				let mut section = prelude::view()
					.gap(prelude::px(12.))
					.when(multiple, |v| v.child(work::heading(title.clone()).selectable(true)))
					.child(automations::caption(subtitle));

				if key.is_valid() {
					section = section.child(
						work::actions().child(
							work::action("View schedule", move || {
								picked.set(Some(key.clone()));
								self.visible.set(false);
							})
							.accessibility_label(format!("View schedule ({title})")),
						),
					);
				}

				content = content.child(
					section.child(
						automations::receipt_details(
							automations::owner(&snapshot, &receipt.origin).to_owned(),
							receipt,
							message,
						)
						.py(prelude::px(8.))
						.border_t_1()
						.border_color(automations::rgba(work::tint())),
					),
				);
			}

			if self.loading.get() {
				content = content.child(automations::caption("Loading…"));
			} else if data.after.is_some() {
				let failed = self.failed.get();

				content = content
					.when(failed, |v| v.child(work::note("Could not load the rest of this run.")))
					.child(work::actions().child(work::action(
						if failed { "Retry" } else { "Show more" },
						move || self.next(),
					)));
			}

			Some(
				prelude::view()
					.flex_1()
					.min_h_0()
					.child(catalog::article(wide, name))
					.child(automations::scroll().flex_1().min_h_0().child(content)),
			)
		}))
	}
}

#[derive(Clone, PartialEq)]
struct Binding {
	work: EntityId,
	thread: EntityId,
	turn: EntityId,
}
impl Binding {
	fn run<'a>(
		&self,
		history: &'a [AgentAutomationRun],
		receipt: &AgentScheduledFollowupOccurrence,
	) -> Option<&'a AgentAutomationRun> {
		history.iter().find(|run| {
			run.work_id == self.work
				&& run.thread_id == self.thread
				&& run.turn_id == self.turn
				&& run.occurrence.occurrence_id == receipt.occurrence_id
				&& run.occurrence.origin == receipt.origin
				&& run.occurrence.task_id == receipt.task_id
		})
	}

	async fn read(self, profile: ClientProfile, after: Option<i64>) -> Result<Delivery, String> {
		// AgentClient validates all three identities, result bounds and the receipt cursor.
		let Self { work, thread, turn } = self.clone();
		let result = crate::background(async move {
			AgentClient::new(profile).scheduled_followup(work, thread, turn, after).await
		})
		.await;

		match result {
			Ok(Ok(AgentScheduledFollowupResult::Available { occurrences, next_after, .. }))
				if !occurrences.is_empty() =>
				Ok(Delivery { binding: self, items: occurrences, after: next_after }),
			Ok(Ok(_)) => Err("No scheduled run is available for this turn.".into()),
			_ => Err("Could not read the scheduled run. Try again.".into()),
		}
	}
}

pub(crate) fn schedule_marker(client: Client, thread: &str, turn: &str) -> View {
	let binding = client.selected.get_untracked().and_then(|work| {
		Some(Binding {
			work: EntityId::new(work).ok()?,
			thread: EntityId::new(thread).ok()?,
			turn: EntityId::new(turn).ok()?,
		})
	});
	let session = work::source(client);
	let busy = prelude::signal(false);
	let label =
		move || if busy.get() { "Checking scheduled run…" } else { "Scheduled follow-up" };
	let row = prelude::view()
		.self_start()
		.flex_row()
		.items_center()
		.gap(prelude::px(6.))
		.px(prelude::px(4.))
		.rounded(prelude::px(5.))
		.child(crate::icon("activity-performance", 12., work::muted))
		.child(
			prelude::text(label)
				.text_color(|| prelude::rgb(work::muted()))
				.text_size(prelude::px(12.))
				.line_height(prelude::px(19.)),
		);
	let Some(binding) = binding.filter(|_| client.connected.get_untracked()) else {
		return row;
	};

	row.role(AccessibilityRole::Button)
		.label("View scheduled run")
		.focusable(true)
		.hover(|v| v.bg(automations::rgba(work::tint())))
		.focus_visible(|v| v.bg(automations::rgba(work::tint())))
		.cursor_pointer()
		.on_press(move || {
			if busy.get_untracked() {
				return;
			}

			let Some((profile, runtime)) = session.get_untracked() else {
				return;
			};

			busy.set(true);

			let request = binding.clone();

			prelude::spawn(async move {
				let result = request.clone().read(profile.clone(), None).await;

				busy.set(false);

				if session.get_untracked() != Some((profile, runtime))
					|| client.selected.get_untracked().as_deref() != Some(request.work.as_str())
					|| client.section.get_untracked() != Section::Chat
					|| !client.timeline.with_untracked(|pages| {
						pages.iter().any(|p| {
							p.scheduled_followup_turns.contains(request.turn.as_str())
								&& p.turn_source(request.turn.as_str())
									== Some(request.thread.as_str())
						})
					}) {
					return;
				}

				match result {
					Ok(run) => {
						client.delivery.replace(Some(run));
						client.section.set(Section::Automations);
					},
					Err(message) => client.error(message),
				}
			});
		})
}

fn schedule(receipt: &AgentScheduledFollowupOccurrence) -> AgentAutomationSchedule {
	AgentAutomationSchedule { origin: receipt.origin.clone(), task_id: receipt.task_id.clone() }
}

#[cfg(test)]
mod tests {
	use crate::work::automations::link::{
		self, AgentScheduledFollowupOccurrence, Binding, EntityId,
	};
	use decodex_protocol::{
		AgentAutomationRun, AgentAutomationRunStatus, AgentScheduledFollowupOrigin, WireText,
	};

	#[test]
	fn a_shared_turn_does_not_share_the_first_schedule_or_status() {
		let id = |s: &str| EntityId::new(s).unwrap();
		let binding = Binding { work: id("a"), thread: id("chat"), turn: id("turn") };
		let item = |occurrence_id, name: &str| AgentScheduledFollowupOccurrence {
			occurrence_id,
			origin: AgentScheduledFollowupOrigin::Agent { owner_id: id("a") },
			task_id: Some(WireText::new(name).unwrap()),
			due_at_micros: 100,
			interval_seconds: None,
			instruction: None,
			instruction_truncated: false,
		};
		let run = |occurrence: AgentScheduledFollowupOccurrence, status| AgentAutomationRun {
			work_id: binding.work.clone(),
			thread_id: binding.thread.clone(),
			turn_id: binding.turn.clone(),
			occurrence,
			status,
		};
		let a = item(1, "review");
		let b = item(2, "report");
		let runs = [
			run(a.clone(), AgentAutomationRunStatus::Failed),
			run(b.clone(), AgentAutomationRunStatus::Completed),
		];

		assert_ne!(link::schedule(&a), link::schedule(&b));
		assert_eq!(binding.run(&runs, &a), Some(&runs[0]));
		assert_eq!(binding.run(&runs, &b), Some(&runs[1]));
		assert_eq!(binding.run(&runs, &item(1, "report")), None);
		assert_eq!(binding.run(&runs, &item(3, "report")), None);
	}
}
