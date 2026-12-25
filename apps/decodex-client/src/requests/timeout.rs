//! The app-server waits for a reply. Match Codex TUI's nonblocking question timer.
use std::{
	cell::Cell,
	rc::Rc,
	time::{Duration, Instant},
};

use decodex_protocol::AgentDispatchStateDto;
use nsh_core::prelude::{
	IntoElement, ParentElement, Signal, dynamic, effect, signal, spawn, timer, view,
};
use serde_json::{Value, json};

use super::{Client, Pending, Request, answer, control, note, row};

#[derive(Default)]
pub(crate) struct Timers(Vec<(Pending, Clock)>);

pub(super) fn nonblocking(request: &Value) -> bool {
	request["isBlocking"].as_bool() == Some(false)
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

pub(super) fn prune(client: Client) {
	effect(move || {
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
	let remaining = signal(None::<u64>);
	let snooze = clock.clone();
	let sent = request.sent;
	effect(move || {
		if sent.get() || inputs.iter().any(|input| !input.get().is_empty()) {
			snooze.0.set(None);
			remaining.set(None);
		}
	});
	let ticking = clock.clone();
	spawn(async move {
		while let Some(seconds) = ticking.remaining(Instant::now()) {
			if seconds > 60 {
				timer(Duration::from_secs(seconds - 60)).await;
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
					&& client.chat_alert.get_untracked().is_none()
					&& ticking.claim(Instant::now())
				{
					if let Ok(action) =
						answer(&request.details, &request.params, json!({"answers":{}}))
					{
						request.sent.set(true);
						client.action(action);
					}
					return;
				}
			} else {
				remaining.set(Some(seconds));
			}
			timer(Duration::from_secs(1)).await;
		}
		remaining.set(None);
	});
	dynamic(move || {
		let Some(seconds) = remaining.get() else { return view() };
		let pause = clock.clone();
		let unit = if seconds == 1 { "second" } else { "seconds" };
		row().child(note(format!("Skipping this question in {seconds} {unit}."))).child(control(
			"Keep open",
			move || {
				pause.0.set(None);
				remaining.set(None);
			},
		))
	})
}

#[test]
fn only_explicitly_nonblocking_questions_offer_skip_and_expiry() {
	for request in [
		json!({}),
		json!({"isBlocking":true}),
		json!({"isBlocking":"false"}),
		json!({"autoResolutionMs":1}),
	] {
		assert!(!nonblocking(&request));
	}
	assert!(nonblocking(&json!({"isBlocking":false,"autoResolutionMs":1})));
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
