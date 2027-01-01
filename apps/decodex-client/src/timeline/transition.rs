//! Only a change to the displayed turn can animate. Paging in older messages,
//! switching conversations and recycling virtual cells use settled geometry.
use std::{
	cell::RefCell,
	collections::{HashMap, HashSet},
	rc::{Rc, Weak},
	time::{Duration, Instant},
};

use nsh_core::prelude::{
	self, Curve, EaseMode, Easing, Element as _, KeyframeTiming, Memo, MotionChannel, MotionSpec,
	ParentElement as _, Signal, Stored, Styled as _, View,
};

use crate::{
	client::PendingInput,
	settings,
	timeline::{
		Current,
		activity::Status,
		model::{Body, Item, Key, Kind, Row, Turn},
		reveal,
	},
};

const ARRIVAL: Duration = Duration::from_millis(260);
const FINISH: Duration = Duration::from_millis(280);

#[derive(Clone, Copy)]
pub(super) struct Track {
	previous: Stored<Previous>,
	closing: Memo<Option<Closing>>,
	merges: Memo<HashMap<Key, Merge>>,
	pub waiting: Signal<Option<Key>>,
	phase: Memo<f32>,
}
impl Track {
	pub fn new(
		rows: Memo<Vec<Rc<Row>>>,
		busy: Memo<Option<Status>>,
		source: Memo<Current>,
	) -> Self {
		let previous = prelude::stored(Previous::default());
		let updates = prelude::computed(move || {
			let active = source
				.get()
				.and_then(|(thread, _, turn)| Some(Turn { thread: thread?, turn: turn? }));

			previous.with(|state| {
				rows.with(|all| {
					state.observe(
						all,
						busy.get(),
						active,
						Instant::now(),
						settings::reduced_motion(),
					)
				});

				(state.closing.clone(), state.merging.clone())
			})
		});
		let closing = prelude::computed(move || updates.with(|(closing, _)| closing.clone()));
		let merges = prelude::computed(move || updates.with(|(_, merges)| merges.clone()));
		let waiting = prelude::signal(None::<Key>);
		let frame = prelude::signal(None::<(Key, f32)>);

		prelude::effect(move || {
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

			prelude::spawn(async move {
				let start = prelude::next_frame().await;

				loop {
					let phase = progress(prelude::next_frame().await, start, FINISH);

					frame.set(Some((finish.answer.clone(), phase)));

					if phase >= 1. {
						break;
					}
				}
			});
		});

		let phase = prelude::computed(move || {
			closing.with(|finish| match finish {
				Some(finish) => frame.with(|frame| {
					frame.as_ref().filter(|(key, _)| key == &finish.answer).map_or(0., |(_, p)| *p)
				}),
				None => 1.,
			})
		});

		Self { previous, closing, merges, waiting, phase }
	}

	pub fn arrival(self, key: &Key) -> Option<Signal<f32>> {
		self.closing.get_untracked();

		let at = self.previous.with(|state| state.arrivals.get(key).copied())?;
		let first = progress(Instant::now(), at, ARRIVAL);

		if first >= 1. || settings::reduced_motion() {
			return None;
		}

		let fraction = prelude::signal(first);

		prelude::spawn(async move {
			loop {
				let p = if settings::reduced_motion() {
					1.
				} else {
					progress(prelude::next_frame().await, at, ARRIVAL)
				};

				fraction.set(p);

				if p >= 1. {
					break;
				}
			}
		});

		Some(fraction)
	}

	pub fn merge(
		self,
		key: Key,
		open: Memo<bool>,
		group: View,
		draw: impl Fn(Memo<Rc<Item>>) -> View + Copy + 'static,
	) -> View {
		let pending = prelude::computed(move || self.merges.with(|m| m.get(&key).cloned()));
		let phase = prelude::signal(1.);

		prelude::effect(move || {
			let Some(merge) = pending.get().filter(|_| !open.get() && !settings::reduced_motion())
			else {
				phase.set(1.);

				return;
			};
			let at = merge.at;
			let start = progress(Instant::now(), at, FINISH);

			phase.set(start);

			if start >= 1. {
				return;
			}

			prelude::spawn(async move {
				loop {
					let p = if settings::reduced_motion() {
						1.
					} else {
						progress(prelude::next_frame().await, at, FINISH)
					};

					phase.set(p);

					if p >= 1. {
						break;
					}
				}
			});
		});

		let header = move || {
			if pending.with(|m| m.as_ref().is_some_and(|m| m.first)) { phase.get() } else { 1. }
		};
		let old = prelude::when(
			move || phase.get() < 1.,
			move || {
				prelude::view().min_w_0().gap(prelude::px(6.)).child(prelude::each(
					move || {
						pending.with(|p| p.as_ref().map_or_else(Vec::new, |m| m.visible.clone()))
					},
					|item: &Rc<Item>| item.key.clone(),
					move |item, _| draw(prelude::computed(move || item.get())),
				))
			},
		);

		prelude::view()
			.min_w_0()
			.child(reveal::clip(header, group))
			.child(reveal::clip(move || 1. - phase.get(), old))
	}

	pub fn resumed(self, key: &Key) -> bool {
		self.closing.get_untracked();

		self.previous.with(|state| !state.mounted_streams.insert(key.clone()))
	}

	// A virtualized footer can remain mounted across several later replies.
	// A subsequent turn's progress must never animate that older row again.
	fn phase_for(self, answer: Key) -> Memo<f32> {
		prelude::computed(move || {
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

// The same submission can remount in another cell or reader before its receipt arrives.
// Keep its identity on the surface without retaining the message.
#[derive(Default)]
struct MountedPreviews(RefCell<Vec<Weak<PendingInput>>>);

#[derive(Clone, PartialEq)]
struct Closing {
	answer: Key,
	group: Option<Key>,
	status: Status,
}

#[derive(Clone, PartialEq)]
struct Merge {
	at: Instant,
	first: bool,
	visible: Vec<Rc<Item>>,
}

#[derive(Default)]
struct Previous {
	merging: HashMap<Key, Merge>,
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
		if reduce || busy.is_none() || self.active != active {
			self.merging.clear();
		} else if let Some(turn) = active.as_ref() {
			self.merge_tools(rows, turn, now);
		}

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

	fn merge_tools(&mut self, rows: &[Rc<Row>], turn: &Turn, now: Instant) {
		self.merging.retain(|_, merge| now.saturating_duration_since(merge.at) < FINISH);

		// Only shrink rows that were exposed in the last live projection.
		// A refresh may append several already finished items at once.
		for row in rows
			.iter()
			.rev()
			.take_while(|row| matches!(&row.key, Key::Native(t,..)|Key::Tools(t,..) if t==turn))
		{
			let Body::Tools { items, .. } = &row.body else {
				continue;
			};
			let prior = self.rows.iter().rev().take_while(
				|row| matches!(&row.key, Key::Native(t,..)|Key::Tools(t,..) if t==turn),
			);
			let previous = prior.clone().find(|old| old.key == row.key);

			if previous.is_some_and(|old| old == row) {
				continue;
			}

			let visible: Vec<_> = prior
				.filter_map(|old| {
					let Body::Message(item) = &old.body else {
						return None;
					};

					items.iter().any(|i| i.key == item.key).then(|| item.clone())
				})
				.collect();

			if !visible.is_empty() {
				self.merging.insert(
					row.key.clone(),
					Merge {
						at: now,
						first: previous.is_none(),
						visible: visible.into_iter().rev().collect(),
					},
				);
			}
		}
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

		// A visible batch counts once when its containing process closes.
		let group = rows.iter().rev().nth(1).and_then(|prior| {
			let Body::Steps(steps) = &prior.body else { return None };

			steps
				.iter()
				.any(|step| {
					self.rows.iter().rev().any(|old| {
						old.key == step.key
							|| matches!(&old.body,Body::Tools{items,..} if items.iter().any(|item|item.key==step.key))
					})
				})
				.then(|| prior.key.clone())
		});

		Some(Closing { answer: last.key.clone(), group, status })
	}
}

pub(super) fn sending(bubble: View, input: &Rc<PendingInput>) -> View {
	let entrance = prelude::global::<MountedPreviews>().with_untracked(|seen| {
		preview_motion(&mut seen.0.borrow_mut(), input, settings::reduced_motion())
	});

	match entrance {
		Some(spec) => bubble.bind_motion(&prelude::motion().entering(spec)),
		None => bubble,
	}
}

fn preview_motion<T>(seen: &mut Vec<Weak<T>>, input: &Rc<T>, reduced: bool) -> Option<MotionSpec> {
	seen.retain(|item| item.strong_count() > 0);

	let id = Rc::downgrade(input);

	if seen.iter().any(|item| item.ptr_eq(&id)) {
		return None;
	}

	seen.push(id);

	(!reduced).then(|| {
		let timing = KeyframeTiming::new(180.).easing(Easing::Curve(Curve::Cubic, EaseMode::Out));

		MotionSpec::new(timing)
			.values(MotionChannel::TranslateY, [8., 0.])
			.values(MotionChannel::Opacity, [0.65, 1.])
	})
}

fn progress(at: Instant, start: Instant, duration: Duration) -> f32 {
	let t = (at.saturating_duration_since(start).as_secs_f32() / duration.as_secs_f32()).min(1.);

	t * t * (3. - 2. * t)
}

#[cfg(test)]
mod tests {
	use crate::{
		cloudlet::State,
		timeline::transition::{
			self, Body, FINISH, Instant, Item, Key, Kind, MotionChannel, Previous, Rc, Row, Status,
			Turn,
		},
	};

	#[test]
	fn sending_moves_once_per_submission_even_across_reader_changes() {
		let mut seen = Vec::new();
		let first = Rc::new("Check tomorrow's train");
		let next = Rc::new(*first);
		let entrance = transition::preview_motion(&mut seen, &first, false).unwrap();

		assert_eq!(
			entrance.start_values().collect::<Vec<_>>(),
			[(MotionChannel::TranslateY, 8.), (MotionChannel::Opacity, 0.65)]
		);
		assert!(transition::preview_motion(&mut seen, &first, false).is_none());
		assert!(transition::preview_motion(&mut seen, &next, false).is_some());
		assert!(transition::preview_motion(&mut seen, &first, false).is_none());

		drop(first);
		drop(next);

		let quiet = Rc::new("Check tomorrow's train");

		assert!(transition::preview_motion(&mut seen, &quiet, true).is_none());
		assert!(transition::preview_motion(&mut seen, &quiet, false).is_none());
		assert_eq!(seen.len(), 1);
	}

	#[test]
	fn merging_two_commands_collapses_only_rows_already_on_screen() {
		let turn = Turn { thread: "root".into(), turn: "t".into() };
		let item =
			|id: &str| Rc::new(Item::new(Key::Native(turn.clone(), id.into()), Kind::Tool, ""));
		let first = item("status");
		let second = item("diff");
		let before = [Rc::new(Row {
			key: first.key.clone(),
			body: Body::Message(first.clone()),
			compact: true,
		})];
		let key = Key::Tools(turn.clone(), "status".into());
		let after = [Rc::new(Row {
			key: key.clone(),
			body: Body::Tools {
				label: "Ran git status and git diff".into(),
				items: vec![first.clone(), second],
			},
			compact: true,
		})];
		let t = Instant::now();
		let busy = Some(Status {
			action: State::Working,
			pose: State::Working,
			label: "Working",
			started: t,
		});
		let mut p = Previous::default();

		p.observe(&before, busy, Some(turn.clone()), t, false);
		p.observe(&after, busy, Some(turn.clone()), t, false);

		assert_eq!(p.merging[&key].visible, [first]);
		assert!(p.merging[&key].first);
		assert_eq!(transition::progress(t + FINISH / 2, t, FINISH), 0.5);

		p.observe(&after, busy, Some(turn.clone()), t + FINISH, false);

		assert!(p.merging.is_empty());

		p.observe(&before, busy, Some(turn.clone()), t, true);
		p.observe(&after, busy, Some(turn), t, true);

		assert!(p.merging.is_empty());
	}
}
