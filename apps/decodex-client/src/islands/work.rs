//! Aggregate only complete, native observations for the current nonarchived conversations.
//! The selected conversation already has a live reader. Other reads keep counters and a bounded
//! graph excerpt.
use std::{
	collections::{HashMap, HashSet},
	time::{Duration, Instant},
};

use decodex_protocol::{
	AgentClient, AgentDispatchStateDto as Dispatch, AgentSnapshotDto, AgentThreadMetrics,
	AgentTimelineContent, AgentTimelinePage, AgentTimelineResult, EntityId,
};
use nsh_core::prelude::{Memo, computed, effect, signal, spawn, timer};

use super::{
	Readout,
	progress::{Children, Roster},
};
use crate::{Client, timeline::compact, work::Brief};

#[derive(Clone, Copy, Default, PartialEq)]
struct Sample {
	counts: [Option<u64>; 5],
	breakdown: Option<decodex_protocol::AgentThreadTokenBreakdown>,
	metrics: Option<AgentThreadMetrics>,
}

impl Sample {
	fn read(page: &AgentTimelinePage) -> Self {
		let total = page.thread_token_total.or_else(|| {
			crate::timeline::own_entries(std::slice::from_ref(page), &page.thread_id)
				.rev()
				.find_map(|entry| match entry {
					AgentTimelineContent::TurnBoundary { usage: Some(usage), .. } =>
						usage.details.as_ref()?.thread_total,
					_ => None,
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
		let rate = metrics.rate?;
		// Whole-turn averages include tool waits. Only generation intervals describe output.
		if !rate.estimated || rate.duration_ms == 0 {
			return None;
		}
		Some(rate.output_tokens as f64 * 1000. / rate.duration_ms as f64)
	}
}

fn total(samples: &[Sample], index: usize) -> Option<String> {
	let count = samples.iter().try_fold(0_u64, |acc, s| acc.checked_add(s.counts[index]?));
	count.map(compact)
}

#[derive(Clone, PartialEq)]
struct Thread {
	work: String,
	thread: String,
	revision: i64,
	active: bool,
	native: bool,
	slot: Option<u32>,
	name: String,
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
				active: matches!(item.dispatch_state, Dispatch::Running | Dispatch::Dispatching),
				native: false,
				slot: snapshot.agent_slots.get(&item.id).copied(),
				name: crate::work::actor_title(snapshot, item).trim().to_owned(),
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
				native: true,
				slot: snapshot.agent_slots.get(&agent.display_slot_key(&children.owner)).copied(),
				name: agent.title.trim().to_owned(),
			});
		}
	}
	rows.sort_by_key(|t| (!t.active, t.slot));
	rows
}

fn speed(samples: &[Sample]) -> Option<String> {
	let rate = samples.iter().try_fold(0., |sum, sample| Some(sum + sample.generation()?))?;
	if rate >= 1_000. {
		Some(format!("{:.1}K tok/s", rate / 1_000.))
	} else if rate > 0. {
		Some(format!("{rate:.1} tok/s"))
	} else {
		None
	}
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
	let count = format!("{} tok", amount(0));
	let mut live = Vec::new();
	for (thread, sample) in rows.iter().zip(samples).filter(|(t, _)| t.active) {
		let name = match (thread.slot, thread.name.is_empty()) {
			(Some(n), false) => format!("A{n}  {}", thread.name),
			(Some(n), true) => format!("A{n}"),
			(None, false) => thread.name.clone(),
			(None, true) if thread.native => "Subagent".into(),
			_ => "Agent".into(),
		};
		let action = match sample.metrics {
			Some(m) if m.generating => "Generating",
			Some(m) if m.active_ms.is_some() => "Working",
			_ => "Active",
		};
		let action = sample.metrics.and_then(|m| m.active_ms).map_or_else(
			|| action.into(),
			|ms| format!("{action} ({})", crate::timeline::metrics::duration(ms)),
		);
		live.push((name, action));
	}
	let label = if partial { "Observed" } else { "Total" }.into();
	let (value, live_total) = if live.is_empty() {
		(count, None)
	} else {
		// Waiting for tools or missing samples do not establish a measured
		// generation speed. The active count still opens the same live list.
		let value = speed(samples).unwrap_or_else(|| {
			// A chat remains live while its helpers run. Count it once, even
			// when the Assistant is also replying to another question.
			let chats = rows.iter().filter(|t| t.active).map(|t| &t.work).collect::<HashSet<_>>();
			match chats.len() {
				1 => "1 live chat".to_owned(),
				n => format!("{n} live chats"),
			}
		});

		(value, Some(count))
	};
	let fields = ["Input", "Output", "Cached input", "Reasoning"]
		.into_iter()
		.enumerate()
		.map(|(i, name)| (name, amount(i + 1)))
		.collect();

	Readout { label, value, live_total, fields, live, history: vec![] }
}

#[derive(Clone, PartialEq)]
struct Saved {
	source: Thread,
	read: Instant,
	sample: Sample,
	brief: Brief,
}

#[derive(Clone, Copy)]
pub(crate) struct Observations(pub Memo<HashMap<String, Brief>>);

fn provide_observations(
	client: Client,
	rows: Memo<Vec<Thread>>,
	saved: nsh_core::prelude::Signal<HashMap<String, Saved>>,
) {
	nsh_core::prelude::provide_context(Observations(computed(move || {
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

pub(super) fn observe(client: Client, roster: Roster) -> Memo<Option<Readout>> {
	let children = roster.0;
	let scope = computed(move || {
		if !client.connected.get() || !client.visible.get() {
			return None;
		}

		let state = client.snapshot.get()?;

		if state.connection_initializing {
			return None;
		}

		Some((client.profile.get()?, state.runtime_source.clone()?))
	});
	let rows = computed(move || {
		client.snapshot.with(|s| {
			s.as_deref()
				.map(|snapshot| children.with(|roster| threads(snapshot, roster.as_ref())))
				.unwrap_or_default()
		})
	});
	let saved = signal(HashMap::<String, Saved>::new());
	effect(move || {
		saved.set(HashMap::new());
		let Some((profile, _)) = scope.get() else { return };
		spawn(async move {
			let mut updated = HashMap::<String, Saved>::new();
			loop {
				let selected = client.selected.get_untracked();
				let visible = rows.get_untracked();
				let bound: HashSet<_> = visible.iter().map(|t| &t.thread).collect();
				updated.retain(|key, _| bound.contains(key));
				let mut queue: Vec<_> = visible
					.iter()
					.filter(|t| {
						(t.native || Some(&t.work) != selected.as_ref())
							&& updated.get(&t.thread).is_none_or(|last| {
								last.source != **t
									|| last.read.elapsed().as_secs()
										>= if t.active { 4 } else { 30 }
							})
					})
					.collect();
				queue.sort_by_key(|t| updated.get(&t.thread).map(|s| s.read));
				// Limit background read pressure and publish a complete batch together.
				let mut requests = Vec::new();
				for t in queue.into_iter().take(4) {
					let (Ok(work), Ok(thread)) = (EntityId::new(&t.work), EntityId::new(&t.thread))
					else {
						continue;
					};
					requests.push((work, thread, t.clone()));
				}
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
				timer(Duration::from_secs(1)).await;
			}
		});
	});
	provide_observations(client, rows, saved);
	computed(move || {
		scope.get()?;
		let visible = rows.get();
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
					cache
						.get(&t.thread)
						.filter(|s| s.source == *t)
						.map(|s| s.sample)
						.unwrap_or_default()
				})
				.collect()
		});
		let partial = children.with(|data| data.as_ref().is_some_and(|c| c.partial));

		Some(summary(&visible, &samples, partial))
	})
}

#[cfg(test)]
mod tests {
	use super::{Children, Sample, speed, summary, threads, total};
	use crate::islands::fixtures::{child, item, snapshot};
	use decodex_protocol::{AgentOutputRate, AgentThreadMetrics};

	#[test]
	fn empty_usage_stays_visible_and_distinguishes_a_partial_roster() {
		let empty = summary(&[], &[], false);

		assert_eq!(empty.value, "0 tok");
		assert_eq!(empty.fields.len(), 4);
		assert!(empty.fields.iter().all(|(_, value)| value == "0"));
		assert_eq!(summary(&[], &[], true).value, "— tok");
	}

	#[test]
	fn native_children_contribute_once_and_cannot_restore_an_archived_thread() {
		let mut state = snapshot(vec![
			item("event", None),
			item("room", Some("event")),
			item("flight", Some("event")),
		]);
		state.archived_work_ids.insert("flight".into());
		state.agent_slots.insert("bus".into(), 8);
		state.agent_slots.insert("native:event:bus".into(), 4);
		let children = Children {
			owner: "event".into(),
			agents: vec![
				child("room-thread", "active"),
				child("bus", "active"),
				child("bus", "active"),
				child("flight-thread", "idle"),
			],
			partial: true,
		};
		let rows = threads(&state, Some(&children));
		assert_eq!(rows.len(), 3);
		assert_eq!(rows.iter().filter(|t| t.native).count(), 1);
		assert_eq!(rows[0].work, "event");
		assert_eq!(rows[0].thread, "bus");
		assert!(rows[0].active);
		let sample = Sample { counts: [Some(2); 5], ..Default::default() };
		let readout = summary(&rows, &[sample; 3], children.partial);
		assert_eq!(readout.label, "Observed");
		assert_eq!(readout.live, [("A4  Planner".into(), "Active".into())]);
		assert_eq!(readout.live_total.as_deref(), Some("6 tok"));
		assert_eq!(readout.value, "1 live chat");
		let mut simultaneous = rows.clone();
		simultaneous.iter_mut().find(|t| t.thread == "event-thread").unwrap().active = true;
		let together = summary(&simultaneous, &[sample; 3], false);
		assert_eq!(together.value, "1 live chat");
		assert_eq!(together.live.len(), 2);

		let unknown = summary(&rows, &[Sample::default(); 3], false);

		assert_eq!(unknown.live_total.as_deref(), Some("— tok"));
		assert!(unknown.fields.iter().all(|(_, value)| value == "—"));
		assert_eq!(unknown.value, "1 live chat");
		assert_eq!(summary(&rows[1..], &[Sample::default(); 2], false).value, "— tok");
		assert_eq!(summary(&rows[1..], &[sample, Sample::default()], false).value, "— tok");
		assert_eq!(summary(&rows[1..], &[sample; 2], false).value, "4 tok");
		state.archived_work_ids.insert("event".into());
		assert_eq!(threads(&state, Some(&children)).len(), 1);
	}

	#[test]
	fn usage_fallback_ignores_history_from_a_retired_assistant_context() {
		let mut page: decodex_protocol::AgentTimelinePage =
			serde_json::from_value(serde_json::json!({
				"thread_id":"current","weather":{},"entries":[
					{"position":7,"content":{"type":"turn_boundary","turn_id":"previous",
						"completed":true,"usage":{"input_tokens":100,"output_tokens":50,
							"details":{"thread_total":4250}}}}
				]
			}))
			.unwrap();
		assert_eq!(Sample::read(&page).counts[0], Some(4250));
		page.source_threads.insert(7, "retired".into());
		assert_eq!(Sample::read(&page).counts[0], None);
		page.thread_token_total = Some(135);
		assert_eq!(Sample::read(&page).counts[0], Some(135));
	}

	#[test]
	fn totals_require_complete_counts_without_aliasing_overflow_to_zero() {
		let mut sample = Sample { counts: [Some(0); 5], ..Default::default() };
		assert_eq!(total(&[sample], 0).as_deref(), Some("0"));
		assert_eq!(total(&[sample, Sample::default()], 0), None);
		sample.counts[0] = Some(u64::MAX);
		assert_eq!(total(&[sample, sample], 0), None);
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
		assert_eq!(speed(&[Sample::default()]), None);
		assert_eq!(speed(&[sample(stats), Sample::default()]).as_deref(), Some("100.0 tok/s"));
		assert_eq!(speed(&[sample(stats); 12]).as_deref(), Some("1.2K tok/s"));
		assert_eq!(speed(&[sample(AgentThreadMetrics { rate: None, ..stats })]), None);
		assert_eq!(measure(stats), Some(100.));
		stats.generating = false;
		assert_eq!(measure(stats), Some(0.));
		stats.generating = true;
		stats.rate = Some(AgentOutputRate { estimated: false, ..rate });
		assert_eq!(measure(stats), None);
	}
}
