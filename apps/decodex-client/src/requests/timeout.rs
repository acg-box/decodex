//! The app-server waits for a reply. Match Codex TUI's nonblocking question timer.
use std::{
	cell::Cell,
	rc::Rc,
	time::{Duration, Instant},
};

use nsh_core::prelude::{self, IntoElement, ParentElement as _, Signal};
use serde_json::Value;

use crate::requests::{self, Client, Pending, Request};
use decodex_protocol::AgentDispatchStateDto;

#[derive(Default)]
pub(crate) struct Timers(Vec<(Pending, Clock)>);
impl Timers {
	fn find(&self, target: &Pending) -> Option<Clock> {
		self.0
			.iter()
			.find(|(saved, _)| {
				saved.profile == target.profile
					&& saved.source == target.source
					&& saved.event.id == target.event.id
					&& saved.event.source_event_id == target.event.source_event_id
					&& saved.event.work_item_id == target.event.work_item_id
			})
			.map(|(_, clock)| clock.clone())
	}

	pub(super) fn snooze(&self, target: &Pending) {
		if let Some(clock) = self.find(target) {
			clock.0.set(None);
		}
	}

	fn start(&mut self, target: &Pending) -> Clock {
		if let Some(clock) = self.find(target) {
			return clock;
		}

		let clock = Clock(Rc::new(Cell::new(Some(Instant::now()))));

		self.0.push((target.clone(), clock.clone()));

		clock
	}
}

#[derive(Clone)]
struct Clock(Rc<Cell<Option<Instant>>>);
impl Clock {
	fn remaining(&self, now: Instant) -> Option<u64> {
		let elapsed = now.saturating_duration_since(self.0.get()?).as_secs();

		Some(120_u64.saturating_sub(elapsed))
	}

	fn claim(&self, now: Instant) -> bool {
		self.remaining(now) == Some(0) && self.0.take().is_some()
	}
}

pub(super) fn nonblocking(request: &Value) -> bool {
	request["isBlocking"].as_bool() == Some(false)
}

pub(super) fn prune(client: Client) {
	prelude::effect(move || {
		let Some(snapshot) = client.snapshot.get() else { return };

		if snapshot.connection_initializing || !client.connected.get() {
			return;
		}

		client.question_timers.with(|timers| {
			timers.0.retain(|(saved, _)| {
				saved.source == snapshot.runtime_source
					&& snapshot.pending_events.iter().any(|event| {
						event.id == saved.event.id && event.work_item_id == saved.event.work_item_id
					})
			})
		});
	});
}

pub(super) fn countdown(request: Request, inputs: Vec<Signal<String>>) -> impl IntoElement {
	let client = request.client;
	let clock = client.question_timers.with(|timers| timers.start(&request.target));
	let remaining = prelude::signal(None::<u64>);
	let snooze = clock.clone();
	let sent = request.sent;

	prelude::effect(move || {
		if sent.get() || inputs.iter().any(|input| !input.get().is_empty()) {
			snooze.0.set(None);
			remaining.set(None);
		}
	});

	let ticking = clock.clone();

	prelude::spawn(async move {
		while let Some(seconds) = ticking.remaining(Instant::now()) {
			if seconds > 60 {
				prelude::timer(Duration::from_secs(seconds - 60)).await;

				continue;
			}
			if seconds == 0 {
				remaining.set(None);

				let running = client.snapshot.with_untracked(|snapshot| {
					snapshot.as_ref().is_some_and(|state| {
						state.work_items.iter().any(|work| {
							work.id == request.target.event.work_item_id
								&& work.dispatch_state == AgentDispatchStateDto::Running
								&& work.active_turn_id.is_some()
						})
					})
				});

				if running
					&& request.current()
					&& !client.has_chat_error()
					&& ticking.claim(Instant::now())
				{
					if let Ok(action) = requests::answer(
						&request.details,
						&request.params,
						serde_json::json!({"answers":{}}),
					) {
						request.sent.set(true);
						client.action(action);
					}

					return;
				}
			} else {
				remaining.set(Some(seconds));
			}

			prelude::timer(Duration::from_secs(1)).await;
		}

		remaining.set(None);
	});

	prelude::dynamic(move || {
		let Some(seconds) = remaining.get() else { return prelude::view() };
		let pause = clock.clone();
		let unit = if seconds == 1 { "second" } else { "seconds" };

		requests::row()
			.child(requests::note(format!("Skipping this question in {seconds} {unit}.")))
			.child(requests::control("Keep open", move || {
				pause.0.set(None);
				remaining.set(None);
			}))
	})
}

#[test]
fn only_explicitly_nonblocking_questions_offer_skip_and_expiry() {
	for request in [
		serde_json::json!({}),
		serde_json::json!({"isBlocking":true}),
		serde_json::json!({"isBlocking":"false"}),
		serde_json::json!({"autoResolutionMs":1}),
	] {
		assert!(!nonblocking(&request));
	}

	assert!(nonblocking(&serde_json::json!({"isBlocking":false,"autoResolutionMs":1})));
}

#[test]
fn an_idle_question_can_expire_once_and_editing_disables_expiry() {
	let start = Instant::now();
	let clock = Clock(Rc::new(Cell::new(Some(start))));
	let at = |seconds| start + Duration::from_secs(seconds);

	assert_eq!(clock.remaining(at(59)), Some(61));
	assert_eq!(clock.remaining(at(60)), Some(60));
	assert!(!clock.claim(at(119)));
	assert!(clock.claim(at(120)));
	assert!(!clock.claim(at(121)));

	let snoozed = Clock(Rc::new(Cell::new(Some(start))));

	snoozed.0.set(None);

	assert!(!snoozed.claim(at(121)));
}
