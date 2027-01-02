//! Aggregate only complete, native observations for the current nonarchived conversations.
//! The selected conversation already has a live reader. Other reads keep counters and a bounded
//! graph excerpt.
use std::{
	collections::{HashMap, HashSet},
	slice,
	time::{Duration, Instant},
};

use nsh_core::prelude::{self, Memo, Signal};

use crate::{
	Client,
	islands::{
		Readout,
		progress::{Children, Roster},
	},
	timeline::{self, metrics, metrics::meter_value},
	work::{self, Brief},
};
use decodex_protocol::{
	AgentClient, AgentDispatchStateDto, AgentSnapshotDto, AgentThreadMetrics,
	AgentThreadTokenBreakdown, AgentTimelineContent, AgentTimelinePage, AgentTimelineResult,
	EntityId,
};

#[derive(Clone, Copy)]
pub(crate) struct Observations(pub Memo<HashMap<String, Brief>>);

#[derive(Clone, Copy, Default, PartialEq)]
struct Sample {
	counts: [Option<u64>; 5],
	breakdown: Option<AgentThreadTokenBreakdown>,
	metrics: Option<AgentThreadMetrics>,
}
impl Sample {
	fn read(page: &AgentTimelinePage) -> Self {
		let total = page.thread_token_total.or_else(|| {
			timeline::own_entries(slice::from_ref(page), &page.thread_id).rev().find_map(|entry| {
				match entry {
					AgentTimelineContent::TurnBoundary { usage: Some(usage), .. } =>
						usage.details.as_ref()?.thread_total,
					_ => None,
				}
			})
		});
		let breakdown = page.thread_token_breakdown;

		Self {
			breakdown,
			counts: [
				total,
				breakdown.map(|v| v.input_tokens),
				breakdown.map(|v| v.output_tokens),
				breakdown.map(|v| v.cached_input_tokens),
				breakdown.map(|v| v.reasoning_output_tokens),
			],
			metrics: page.thread_metrics.as_deref().copied(),
		}
	}

	fn generation(self) -> Option<f64> {
		let Some(metrics) = self.metrics.filter(|m| m.generating) else {
			return Some(0.);
		};

		observed_rate(metrics)
	}
}

#[derive(Clone, PartialEq)]
struct Thread {
	work: String,
	thread: String,
	revision: i64,
	active: bool,
	awaiting_grok: bool,
	native: bool,
	slot: Option<u32>,
	name: String,
}
impl Thread {
	fn live(&self) -> bool {
		self.active || self.awaiting_grok
	}
}

#[derive(Clone, PartialEq)]
struct Saved {
	source: Thread,
	read: Instant,
	sample: Sample,
	brief: Brief,
}
impl Saved {
	fn display(&self, row: &Thread) -> Sample {
		let old = &self.source;

		if old.thread != row.thread || old.work != row.work || old.native != row.native {
			return Sample::default();
		}
		// A new revision queues a read. Keep the last observed thread totals
		// until it returns, without attributing a prior generation to a new turn.
		if old.revision != row.revision || old.active != row.active {
			Sample { metrics: None, ..self.sample }
		} else {
			self.sample
		}
	}
}

pub(crate) fn chat_speed(metrics: AgentThreadMetrics) -> Option<String> {
	observed_rate(metrics).map(format_speed)
}

pub(super) fn observe(client: Client, roster: Roster) -> Memo<Option<Readout>> {
	let children = roster.0;
	let scope = prelude::computed(move || {
		if !client.connected.get() || !client.visible.get() {
			return None;
		}

		let state = client.snapshot.get()?;

		if state.connection_initializing {
			return None;
		}

		Some((client.profile.get()?, state.runtime_source.clone()))
	});
	let rows = prelude::computed(move || {
		client.snapshot.with(|s| {
			s.as_deref()
				.map(|snapshot| children.with(|roster| threads(snapshot, roster.as_ref())))
				.unwrap_or_default()
		})
	});
	let saved = prelude::signal(HashMap::<String, Saved>::new());

	prelude::effect(move || {
		saved.set(HashMap::new());

		let Some((profile, Some(_))) = scope.get() else { return };

		prelude::spawn(async move {
			let mut updated = HashMap::<String, Saved>::new();

			loop {
				let selected = client.selected.get_untracked();
				let visible = rows.get_untracked();
				let requests = due_requests(&visible, selected.as_deref(), &mut updated);

				if !requests.is_empty() {
					let profile = profile.clone();
					let result = crate::background(async move {
						let service = AgentClient::new(profile);
						let mut batch = Vec::new();

						for (work, thread, source) in requests {
							let (sample, brief) = match service.timeline(work, thread, None).await {
								Ok(AgentTimelineResult::Available { work_id, page, .. })
									if work_id.as_str() == source.work
										&& page.thread_id == source.thread =>
									(Sample::read(&page), Brief::from_page(&page)),
								// An offline summary is not a live native observation.
								_ => Default::default(),
							};

							batch.push((
								source.thread.clone(),
								Saved { source, read: Instant::now(), sample, brief },
							));
						}

						batch
					})
					.await;

					if let Ok(result) = result {
						updated.extend(result);
					}
				}
				if saved.with_untracked(|s| s != &updated) {
					saved.set(updated.clone());
				}

				prelude::timer(Duration::from_secs(1)).await;
			}
		});
	});

	provide_observations(client, rows, saved);

	prelude::computed(move || {
		let (_, source) = scope.get()?;
		let visible = rows.get();

		// A fresh Assistant can be ready before its first native context exists.
		// Count the snapshot, but never reuse usage from an unbound runtime.
		if source.is_none() {
			return Some(summary(&visible, &[], true));
		}

		let selected = client.selected.get();
		let page = client.timeline.get();
		let samples: Vec<_> = saved.with(|cache| {
			visible
				.iter()
				.map(|t| {
					if !t.native && Some(&t.work) == selected.as_ref() {
						return page
							.last()
							.filter(|p| p.thread_id == t.thread)
							.map(Sample::read)
							.unwrap_or_default();
					}

					cache.get(&t.thread).map(|s| s.display(t)).unwrap_or_default()
				})
				.collect()
		});
		let partial = children.with(|data| data.as_ref().is_some_and(|c| c.partial));

		Some(summary(&visible, &samples, partial))
	})
}

fn due_requests(
	visible: &[Thread],
	selected: Option<&str>,
	updated: &mut HashMap<String, Saved>,
) -> Vec<(EntityId, EntityId, Thread)> {
	let bound: HashSet<_> = visible.iter().map(|t| &t.thread).collect();

	updated.retain(|key, _| bound.contains(key));

	let mut queue: Vec<_> = visible
		.iter()
		.filter(|t| {
			(t.native || Some(t.work.as_str()) != selected)
				&& updated.get(&t.thread).is_none_or(|last| {
					last.source != **t
						|| last.read.elapsed().as_secs() >= if t.active { 4 } else { 30 }
				})
		})
		.collect();

	queue.sort_by_key(|t| updated.get(&t.thread).map(|s| s.read));

	// Limit background read pressure and publish a complete batch together.
	let mut requests = Vec::new();

	for t in queue.into_iter().take(4) {
		let (Ok(work), Ok(thread)) = (EntityId::new(&t.work), EntityId::new(&t.thread)) else {
			continue;
		};

		requests.push((work, thread, t.clone()));
	}

	requests
}

// Whole-turn averages include tool waits. Both surfaces use only measured
// generation intervals with native token counts, independent of text playback.
fn observed_rate(metrics: AgentThreadMetrics) -> Option<f64> {
	let rate = metrics.rate.filter(|r| r.estimated && r.duration_ms > 0 && r.output_tokens > 0)?;

	Some(rate.output_tokens as f64 * 1_000. / rate.duration_ms as f64)
}

fn format_speed(rate: f64) -> String {
	if rate >= 999.5 {
		format!("{:.1}K tok/s", rate / 1_000.)
	} else if rate < 1. {
		"<1 tok/s".into()
	} else {
		format!("{rate:.0} tok/s")
	}
}

fn total(samples: &[Sample], index: usize) -> Option<String> {
	let count = samples.iter().try_fold(0_u64, |acc, s| acc.checked_add(s.counts[index]?));

	count.map(meter_value)
}

fn threads(snapshot: &AgentSnapshotDto, children: Option<&Children>) -> Vec<Thread> {
	if snapshot.connection_initializing {
		return Vec::new();
	}

	let mut seen = HashSet::new();
	let mut rows: Vec<_> = snapshot
		.work_items
		.iter()
		.filter_map(|item| {
			let thread = item.codex_thread_id.as_ref()?;

			// Even an archived row owns its thread. A native list must not add it back.
			if !seen.insert(thread) || snapshot.archived_work_ids.contains(&item.id) {
				return None;
			}

			Some(Thread {
				work: item.id.clone(),
				thread: thread.clone(),
				revision: item.updated_at_micros,
				active: matches!(
					item.dispatch_state,
					AgentDispatchStateDto::Running | AgentDispatchStateDto::Dispatching
				),
				awaiting_grok: snapshot.assistant.awaiting_grok(Some(thread)),
				native: false,
				slot: snapshot.agent_slots.get(&item.id).copied(),
				name: work::actor_title(snapshot, item).trim().to_owned(),
			})
		})
		.collect();

	if let Some(children) = children
		&& let Some(owner) = rows.iter().find(|t| t.work == children.owner)
	{
		let revision = owner.revision;

		for agent in &children.agents {
			if !seen.insert(&agent.thread_id) {
				continue;
			}

			rows.push(Thread {
				work: children.owner.clone(),
				thread: agent.thread_id.clone(),
				revision,
				active: matches!(agent.status.as_str(), "active" | "running"),
				awaiting_grok: false,
				native: true,
				slot: snapshot.agent_slots.get(&agent.display_slot_key(&children.owner)).copied(),
				name: agent.title.trim().to_owned(),
			});
		}
	}

	rows.sort_by_key(|t| (!t.live(), t.slot));

	rows
}

fn speed<'a>(mut samples: impl Iterator<Item = &'a Sample>) -> Option<String> {
	let rate = samples.try_fold(0., |sum, sample| Some(sum + sample.generation()?))?;

	(rate > 0.).then(|| format_speed(rate))
}

fn summary(rows: &[Thread], samples: &[Sample], partial: bool) -> Readout {
	// A completed empty scope sums to zero. A missing or incomplete native
	// sample must not turn into zero or remove the control under the pointer.
	let amount = |index| {
		if rows.len() != samples.len() || (partial && rows.is_empty()) {
			None
		} else {
			total(samples, index)
		}
		.unwrap_or_else(|| "—".into())
	};
	let scope = if partial { "Observed" } else { "Total" };
	let label = format!("{scope} {} tok", amount(0));
	let active = rows.iter().zip(samples).filter(|(t, _)| t.live());
	// The same chat can have multiple output streams. Count it once and sum
	// each distinct stream only while it is generating.
	let count = rows.iter().filter(|t| t.live()).map(|t| &t.work).collect::<HashSet<_>>().len();
	let value = format!("{count} live {}", if count == 1 { "chat" } else { "chats" });
	let rate = (count > 0).then(|| {
		speed(active.clone().filter(|(t, _)| t.active).map(|(_, sample)| sample))
			.unwrap_or_else(|| "— tok/s".into())
	});
	let mut live = Vec::new();

	for (thread, sample) in active {
		let name = match (thread.slot, thread.name.is_empty()) {
			(Some(n), false) => format!("A{n}  {}", thread.name),
			(Some(n), true) => format!("A{n}"),
			(None, false) => thread.name.clone(),
			(None, true) if thread.native => "Subagent".into(),
			_ => "Agent".into(),
		};

		if !thread.active {
			live.push((name, "Waiting for Grok".into()));

			continue;
		}

		let action = match sample.metrics {
			Some(m) if m.generating => "Generating",
			Some(m) if m.active_ms.is_some() => "Working",
			_ => "Active",
		};
		let action = sample
			.metrics
			.and_then(|m| m.active_ms)
			.map_or_else(|| action.into(), |ms| format!("{action} ({})", metrics::duration(ms)));

		live.push((name, action));
	}

	let fields = ["Input", "Output", "Cached input", "Reasoning"]
		.into_iter()
		.enumerate()
		.map(|(i, name)| (name, amount(i + 1)))
		.collect();

	Readout { label, value, rate, fields, live }
}

fn provide_observations(
	client: Client,
	rows: Memo<Vec<Thread>>,
	saved: Signal<HashMap<String, Saved>>,
) {
	prelude::provide_context(Observations(prelude::computed(move || {
		let visible = rows.get();
		let selected = client.selected.get();
		let active = client.timeline.get();
		let mut observations = HashMap::new();

		saved.with(|cache| {
			for t in &visible {
				if !t.native && Some(&t.work) == selected.as_ref() {
					if let Some(page) = active.last().filter(|p| p.thread_id == t.thread) {
						let mut brief = Brief::from_page(page);

						brief.breakdown = page.thread_token_breakdown;

						brief.metrics(
							Sample::read(page).counts[0],
							page.thread_metrics.as_deref().copied(),
						);
						observations.insert(t.thread.clone(), brief);
					}
				} else if let Some(data) = cache.get(&t.thread).filter(|d| d.source == *t) {
					let mut brief = data.brief.clone();

					brief.metrics(data.sample.counts[0], data.sample.metrics);

					brief.breakdown = data.sample.breakdown;

					if t.active {
						brief.read_at = Some(data.read);
					}

					observations.insert(t.thread.clone(), brief);
				}
			}
		});

		observations
	})));
}

#[cfg(test)]
mod tests {
	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::Root,
		prelude::{self, IntoElement, component},
	};

	use crate::islands::{
		self,
		fixtures::{self},
		work::{self, Children, Sample},
	};
	use decodex_core::{DecodexClientConfig, DecodexRoot};
	use decodex_protocol::{AgentOutputRate, AgentThreadMetrics, ClientProfile};

	#[test]
	fn a_connected_assistant_has_an_idle_island_before_its_first_native_context() {
		#[component]
		fn FreshAssistant() -> impl IntoElement {
			let home = tempfile::TempDir::new_in("/private/tmp").unwrap();
			let root = DecodexRoot::from_home(home.path()).unwrap();

			DecodexClientConfig::load_or_initialize_local(&root.paths()).unwrap();

			let client = crate::Client::new();

			client.profile.set(Some(ClientProfile::load(root.as_path(), None).unwrap()));
			client.connected.set(true);
			client.visible.set(true);
			client.snapshot.set(Some(fixtures::snapshot(vec![]).into()));

			islands::title(client)
		}

		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(480.), prelude::px(360.)));

		core.mount_root(&Root::of::<FreshAssistant>());

		let first = core.commit().unwrap();

		assert!(first.items.iter().any(|i| matches!(i,
			MountItem::ViewProps { props, .. } if props.accessibility.label.as_deref()
				== Some("Chat activity. 0 live chats. Observed — tok")
		)));
	}

	#[test]
	fn empty_usage_stays_visible_and_distinguishes_a_partial_roster() {
		let empty = work::summary(&[], &[], false);

		assert_eq!(empty.value, "0 live chats");
		assert_eq!(empty.rate, None);
		assert_eq!(empty.label, "Total 0 tok");
		assert_eq!(empty.fields.len(), 4);
		assert!(empty.fields.iter().all(|(_, value)| value == "0"));
		assert_eq!(work::summary(&[], &[], true).label, "Observed — tok");
	}

	#[test]
	fn a_grok_contribution_keeps_one_chat_live_without_inventing_a_rate() {
		let mut state = fixtures::snapshot(vec![fixtures::item("museum", None)]);
		let read = |s: &decodex_protocol::AgentSnapshotDto| {
			let stale = AgentOutputRate {
				estimated: true,
				active: true,
				output_tokens: 10,
				duration_ms: 500,
				started_at_ms: 0,
				completed_at_ms: None,
			};
			let sample = Sample {
				metrics: Some(AgentThreadMetrics {
					rate: Some(stale),
					generating: true,
					..Default::default()
				}),
				..Default::default()
			};

			work::summary(&work::threads(s, None), &[sample], false)
		};

		state.assistant.pending_grok_threads.insert("museum-thread".into());

		let waiting = read(&state);

		assert_eq!(waiting.value, "1 live chat");
		assert_eq!(waiting.rate.as_deref(), Some("— tok/s"));
		assert_eq!(waiting.live[0].1, "Waiting for Grok");

		state.work_items[0].dispatch_state = decodex_protocol::AgentDispatchStateDto::Running;

		assert_eq!(read(&state).value, "1 live chat");
		assert!(read(&state).rate.unwrap().contains("20 tok/s"));

		state.work_items[0].dispatch_state = decodex_protocol::AgentDispatchStateDto::Idle;
		state.work_items[0].codex_thread_id = Some("different-thread".into());

		assert_eq!(read(&state).rate, None);

		state.assistant.pending_grok_threads.clear();

		assert_eq!(read(&state).value, "0 live chats");
	}

	#[test]
	fn native_children_contribute_once_and_cannot_restore_an_archived_thread() {
		let mut state = fixtures::snapshot(vec![
			fixtures::item("event", None),
			fixtures::item("room", Some("event")),
			fixtures::item("flight", Some("event")),
		]);

		state.archived_work_ids.insert("flight".into());
		state.agent_slots.insert("bus".into(), 8);
		state.agent_slots.insert("native:event:bus".into(), 4);

		let children = Children {
			owner: "event".into(),
			agents: vec![
				fixtures::child("room-thread", "active"),
				fixtures::child("bus", "active"),
				fixtures::child("bus", "active"),
				fixtures::child("flight-thread", "idle"),
			],
			partial: true,
		};
		let rows = work::threads(&state, Some(&children));

		assert_eq!(rows.len(), 3);
		assert_eq!(rows.iter().filter(|t| t.native).count(), 1);
		assert_eq!(rows[0].work, "event");
		assert_eq!(rows[0].thread, "bus");
		assert!(rows[0].active);

		let sample = Sample { counts: [Some(2); 5], ..Default::default() };
		let readout = work::summary(&rows, &[sample; 3], children.partial);

		assert_eq!(readout.label, "Observed 6 tok");
		assert_eq!(readout.live, [("A4  Planner".into(), "Active".into())]);
		assert_eq!(readout.rate.as_deref(), Some("— tok/s"));
		assert_eq!(readout.value, "1 live chat");

		let mut simultaneous = rows.clone();

		simultaneous.iter_mut().find(|t| t.thread == "event-thread").unwrap().active = true;

		let together = work::summary(&simultaneous, &[sample; 3], false);

		assert_eq!(together.value, "1 live chat");
		assert_eq!(together.live.len(), 2);

		let unknown = work::summary(&rows, &[Sample::default(); 3], false);

		assert_eq!(unknown.label, "Total — tok");
		assert!(unknown.fields.iter().all(|(_, value)| value == "—"));
		assert_eq!(unknown.value, "1 live chat");
		assert_eq!(work::summary(&rows[1..], &[Sample::default(); 2], false).label, "Total — tok");
		assert_eq!(
			work::summary(&rows[1..], &[sample, Sample::default()], false).label,
			"Total — tok"
		);
		assert_eq!(work::summary(&rows[1..], &[sample; 2], false).label, "Total 4 tok");

		state.archived_work_ids.insert("event".into());

		assert_eq!(work::threads(&state, Some(&children)).len(), 1);
	}

	#[test]
	fn usage_fallback_ignores_history_from_a_retired_assistant_context() {
		let mut page: decodex_protocol::AgentTimelinePage =
			serde_json::from_value(serde_json::json!({
				"thread_id":"current","weather":{},"entries":[
					{"position":7,"content":{"type":"turn_boundary","turn_id":"previous",
						"completed":true,"usage":{"input_tokens":100,"output_tokens":50,
							"details":{"thread_total":4_250}}}}
				]
			}))
			.unwrap();

		assert_eq!(Sample::read(&page).counts[0], Some(4_250));

		page.source_threads.insert(7, "retired".into());

		assert_eq!(Sample::read(&page).counts[0], None);

		page.thread_token_total = Some(135);

		assert_eq!(Sample::read(&page).counts[0], Some(135));
	}

	#[test]
	fn totals_require_complete_counts_without_aliasing_overflow_to_zero() {
		let mut sample = Sample { counts: [Some(0); 5], ..Default::default() };

		assert_eq!(work::total(&[sample], 0).as_deref(), Some("0"));
		assert_eq!(work::total(&[sample, Sample::default()], 0), None);

		sample.counts[0] = Some(39_000);

		assert_eq!(work::total(&[sample], 0).as_deref(), Some("39.0K"));

		sample.counts[0] = Some(u64::MAX);

		assert_eq!(work::total(&[sample, sample], 0), None);
	}

	#[test]
	fn a_background_refresh_keeps_only_counts_from_the_same_thread() {
		let mut row =
			work::threads(&fixtures::snapshot(vec![fixtures::item("museum", None)]), None)
				.remove(0);
		let saved = super::Saved {
			source: row.clone(),
			sample: Sample {
				counts: [Some(43); 5],
				metrics: Some(AgentThreadMetrics { generating: true, ..Default::default() }),
				..Default::default()
			},
			read: std::time::Instant::now(),
			brief: Default::default(),
		};

		row.name = "Exhibit".into();

		assert!(saved.display(&row).metrics.is_some());

		row.revision += 1;

		assert_eq!(saved.display(&row).counts, saved.sample.counts);
		assert!(saved.display(&row).metrics.is_none());

		row.thread = "renewed".into();

		assert_eq!(saved.display(&row).counts, [None; 5]);
	}

	#[test]
	fn generation_excludes_tool_waits_and_whole_turn_averages() {
		let rate = AgentOutputRate {
			estimated: true,
			active: true,
			output_tokens: 50,
			duration_ms: 500,
			started_at_ms: 0,
			completed_at_ms: None,
		};
		let mut stats =
			AgentThreadMetrics { rate: Some(rate), generating: true, ..Default::default() };
		let measure = |m| Sample { metrics: Some(m), ..Default::default() }.generation();
		let sample = |m| Sample { metrics: Some(m), ..Default::default() };

		assert_eq!(work::speed([Sample::default()].iter()), None);
		assert_eq!(
			work::speed([sample(stats), Sample::default()].iter()).as_deref(),
			Some("100 tok/s")
		);
		assert_eq!(work::speed([sample(stats); 12].iter()).as_deref(), Some("1.2K tok/s"));
		assert_eq!(work::speed([sample(AgentThreadMetrics { rate: None, ..stats })].iter()), None);

		let mut chats = work::threads(
			&fixtures::snapshot(vec![fixtures::item("visit", None), fixtures::item("train", None)]),
			None,
		);

		chats[0].active = true;

		let one = work::summary(&chats, &[sample(stats); 2], false);

		assert_eq!(one.value, "1 live chat");
		assert_eq!(one.rate.as_deref(), Some("100 tok/s"));

		chats[1].active = true;

		let two = work::summary(&chats, &[sample(stats); 2], false);

		assert_eq!(two.value, "2 live chats");
		assert_eq!(two.rate.as_deref(), Some("200 tok/s"));
		assert_eq!(super::chat_speed(stats).as_deref(), Some("100 tok/s"));
		assert_eq!(measure(stats), Some(100.));

		stats.generating = false;

		assert_eq!(measure(stats), Some(0.));
		assert_eq!(super::chat_speed(stats).as_deref(), Some("100 tok/s"));

		stats.generating = true;
		stats.rate = Some(AgentOutputRate { estimated: false, ..rate });

		assert_eq!(measure(stats), None);
		assert_eq!(super::chat_speed(stats), None);
	}
}
