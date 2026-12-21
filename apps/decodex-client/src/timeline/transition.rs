//! Only a change to the displayed turn can animate. Paging in older messages,
//! switching conversations and recycling virtual cells use settled geometry.
use nsh_core::prelude::{
	Memo, Signal, Stored, computed, effect, next_frame, signal, spawn, stored,
};
use std::{
	collections::{HashMap, HashSet},
	rc::Rc,
	time::{Duration, Instant},
};

use super::{
	Current,
	model::{Body, Key, Kind, Row, Turn},
};
use crate::settings::reduced_motion;

pub(super) type Status = (&'static str, Option<i64>);
const ARRIVAL: Duration = Duration::from_millis(260);
const FINISH: Duration = Duration::from_millis(280);

#[derive(Clone, PartialEq)]
struct Closing {
	answer: Key,
	group: Option<Key>,
	status: Status,
}

#[derive(Default)]
struct Previous {
	rows: Vec<Rc<Row>>,
	busy: Option<Status>,
	active: Option<Turn>,
	closing: Option<Closing>,
	arrivals: HashMap<Key, Instant>,
	mounted_streams: HashSet<Key>,
}

impl Previous {
	fn observe(
		&mut self,
		rows: &[Rc<Row>],
		busy: Option<Status>,
		active: Option<Turn>,
		now: Instant,
		reduce: bool,
	) {
		self.arrivals.retain(|_, at| !reduce && now.saturating_duration_since(*at) < ARRIVAL);
		self.mounted_streams.retain(|key| {
			rows.iter().rev().any(|row| {
				row.key == *key && matches!(&row.body, Body::Message(item) if item.streaming)
			})
		});
		self.closing = if reduce || busy.is_some() {
			None
		} else if let Some(status) = self.busy {
			self.completed(rows, status)
		} else {
			self.closing.take().filter(|old| rows.last().is_some_and(|r| r.key == old.answer))
		};
		if !reduce
			&& let Some(last) = self.rows.last()
			&& let Some(at) = rows.iter().rposition(|r| r.key == last.key)
		{
			let mut delay = 0;
			for row in &rows[at + 1..] {
				if let Body::Message(item) = &row.body
					&& matches!(item.key, Key::Native(..))
					&& !matches!(item.kind, Kind::User | Kind::Task)
					&& item.metrics.is_none()
				{
					self.arrivals.insert(row.key.clone(), now + Duration::from_millis(delay));
					delay = (delay + 40).min(120);
				}
			}
		}
		rows.clone_into(&mut self.rows);
		self.busy = busy;
		self.active = active;
	}

	fn completed(&self, rows: &[Rc<Row>], status: Status) -> Option<Closing> {
		let last = rows.last()?;
		let Key::Native(turn, _) = &last.key else { return None };
		if !matches!(&last.body,Body::Message(item) if item.metrics.is_some())
			|| self.active.as_ref().is_some_and(|active| active != turn)
			|| self.rows.iter().rev().any(|row| {
				row.key == last.key
					&& matches!(&row.body,Body::Message(item) if item.metrics.is_some())
			}) {
			return None;
		}
		// A completed tool batch already has a header. Only fold process content
		// that was actually visible before the last answer arrived.
		let group = rows.iter().rev().nth(1).and_then(|prior| {
			let Body::Steps(steps) = &prior.body else { return None };
			steps
				.iter()
				.any(|step| self.rows.iter().rev().any(|old| old.key == step.key))
				.then(|| prior.key.clone())
		});
		Some(Closing { answer: last.key.clone(), group, status })
	}
}

#[derive(Clone, Copy)]
pub(super) struct Track {
	previous: Stored<Previous>,
	closing: Memo<Option<Closing>>,
	pub waiting: Signal<Option<Key>>,
	phase: Memo<f32>,
}

impl Track {
	pub fn new(
		rows: Memo<Vec<Rc<Row>>>,
		busy: Memo<Option<Status>>,
		source: Memo<Current>,
	) -> Self {
		let previous = stored(Previous::default());
		let closing = computed(move || {
			let active = source
				.get()
				.and_then(|(thread, _, turn)| Some(Turn { thread: thread?, turn: turn? }));
			previous.with(|state| {
				rows.with(|all| {
					state.observe(all, busy.get(), active, Instant::now(), reduced_motion())
				});
				state.closing.clone()
			})
		});
		let waiting = signal(None::<Key>);
		let frame = signal(None::<(Key, f32)>);
		effect(move || {
			let Some(finish) = closing.get() else {
				frame.set(None);
				return;
			};
			if waiting.with(|key| key.as_ref() == Some(&finish.answer))
				|| frame.with_untracked(|value| {
					value.as_ref().is_some_and(|(key, p)| *key == finish.answer && *p >= 1.)
				}) {
				return;
			}
			spawn(async move {
				let start = next_frame().await;
				loop {
					let phase = progress(next_frame().await, start, FINISH);
					frame.set(Some((finish.answer.clone(), phase)));
					if phase >= 1. {
						break;
					}
				}
			});
		});
		let phase = computed(move || {
			closing.with(|finish| match finish {
				Some(finish) => frame.with(|frame| {
					frame.as_ref().filter(|(key, _)| key == &finish.answer).map_or(0., |(_, p)| *p)
				}),
				None => 1.,
			})
		});
		Self { previous, closing, waiting, phase }
	}

	pub fn arrival(self, key: &Key) -> Option<Signal<f32>> {
		self.closing.get_untracked();
		let at = self.previous.with(|state| state.arrivals.get(key).copied())?;
		let first = progress(Instant::now(), at, ARRIVAL);
		if first >= 1. || reduced_motion() {
			return None;
		}
		let fraction = signal(first);
		spawn(async move {
			loop {
				let p =
					if reduced_motion() { 1. } else { progress(next_frame().await, at, ARRIVAL) };
				fraction.set(p);
				if p >= 1. {
					break;
				}
			}
		});
		Some(fraction)
	}

	pub fn resumed(self, key: &Key) -> bool {
		self.closing.get_untracked();
		self.previous.with(|state| !state.mounted_streams.insert(key.clone()))
	}

	// A virtualized footer can remain mounted across several later replies.
	// A subsequent turn's progress must never animate that older row again.
	fn phase_for(self, answer: Key) -> Memo<f32> {
		computed(move || {
			if self
				.closing
				.with(|finish| finish.as_ref().is_some_and(|current| current.answer == answer))
			{
				self.phase.get()
			} else {
				1.
			}
		})
	}

	pub fn fold(self, key: &Key) -> Option<Memo<f32>> {
		let finish = self.closing.get_untracked()?;
		(finish.group.as_ref() == Some(key) && self.phase.get_untracked() < 1.)
			.then(|| self.phase_for(finish.answer))
	}

	pub fn footer(self, key: &Key) -> Option<(Status, Memo<f32>)> {
		let finish = self.closing.get_untracked()?;
		(&finish.answer == key && self.phase.get_untracked() < 1.)
			.then(|| (finish.status, self.phase_for(finish.answer)))
	}
}

fn progress(at: Instant, start: Instant, duration: Duration) -> f32 {
	let t = (at.saturating_duration_since(start).as_secs_f32() / duration.as_secs_f32()).min(1.);
	t * t * (3. - 2. * t)
}
