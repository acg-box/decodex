//! Count visible pose evaluations and list movements separately from display callbacks.
use std::{
	cell::{Cell, RefCell},
	rc::Rc,
	time::{Duration, Instant},
};

use nsh_core::prelude::{self, ElementRef};
use serde_json::Value;

use crate::{Client, settings, workspace, workspace::benchmark::scenario::Usage};

thread_local! {
	static ACTIVE: RefCell<Option<Trace>> = const { RefCell::new(None) };
}

#[derive(PartialEq)]
pub(crate) enum Probe {
	Working,
	Actors,
	Scroll,
}
impl Probe {
	pub(crate) fn updated(self) {
		self.observe(|trace| {
			trace.updates.push(trace.start.at.elapsed().as_micros() as u64);
		});
	}

	// NSH stamps next_frame on the platform thread. Record when that same wait resumes
	// on the engine thread without scheduling more frames or starting another clock.
	pub(crate) fn frame(self, at: Instant) {
		self.observe(|trace| {
			let issued = at.saturating_duration_since(trace.start.at).as_micros() as u64;
			let resumed = trace.start.at.elapsed().as_micros() as u64;

			trace.frames.push([issued, resumed]);
		});
	}

	fn observe(self, record: impl FnOnce(&mut Trace)) {
		ACTIVE.with_borrow_mut(|trace| {
			if let Some(trace) = trace
				&& trace.source == self
			{
				record(trace);
			}
		});
	}
}

#[derive(Clone, Copy, Default)]
struct ResetZoom(bool);

struct Trace {
	source: Probe,
	start: Usage,
	updates: Vec<u64>,
	frames: Vec<[u64; 2]>,
}
impl Trace {
	fn begin(source: Probe) -> Result<(), &'static str> {
		ACTIVE.set(Some(Self {
			source,
			start: Usage::read().map_err(|_| "Cannot read process usage.")?,
			updates: Vec::with_capacity(1_600),
			frames: Vec::with_capacity(1_600),
		}));

		Ok(())
	}

	fn take() -> Result<Value, &'static str> {
		let trace = ACTIVE.take().ok_or("No active trace.")?;
		let usage = trace.start.finish().map_err(|_| "Cannot read process usage.")?;

		Ok(serde_json::json!({
			"wall_us": usage.wall_us, "updates_us": trace.updates,
			"cpu_us": usage.cpu_us, "footprint_bytes": usage.footprint_bytes,
			"peak_bytes": usage.peak_bytes,
			"frames_us": trace.frames, "monitor": prelude::fps_enabled(),
		}))
	}

	fn finish(name: &str, zoom: Option<Value>) -> Result<(), &'static str> {
		let mut pass = Self::take()?;

		pass["name"] = name.into();

		if let Some(zoom) = zoom {
			pass["zoom"] = zoom;
		}

		println!("REFRESH {pass}");

		Ok(())
	}
}

pub(crate) fn on_zoom(reset: impl Fn() + 'static) {
	prelude::effect(move || {
		if prelude::global::<ResetZoom>().get().0 {
			prelude::untracked(&reset);
		}
	});
}

pub(super) async fn run(client: Client) -> Result<(), &'static str> {
	if settings::reduced_motion() {
		return Err("Motion is reduced. Run without --refresh.");
	}
	// Even a hidden NSH monitor keeps the display link running between requests.
	if prelude::fps_enabled() {
		return Err("Disable the NSH performance monitor for the display passes.");
	}

	// The fitted 35-item overview can show dots. Use the toolbar's 100% view for actor timing.
	workspace::show_graph(client);
	prelude::timer(Duration::from_millis(500)).await;
	// Keep the first second separate. A stall on the first few draws would
	// otherwise be invisible in the four-second steady-state pass.
	Trace::begin(Probe::Actors)?;
	prelude::global::<ResetZoom>().set(ResetZoom(true));

	// The regular workload leaves a running conversation with the graph open.
	// Observe both animations passively. Requesting frames here would distort idle behavior.
	for (source, name) in [(Probe::Actors, "graph"), (Probe::Working, "working")] {
		prelude::timer(Duration::from_secs(1)).await;

		let zoom = (source == Probe::Actors).then(Trace::take).transpose()?;

		Trace::begin(source)?;
		prelude::timer(Duration::from_secs(4)).await;
		Trace::finish(name, zoom)?;

		if name == "graph" {
			workspace::toggle_dock(client);
		}
	}

	client.open("tides".into());

	prelude::timer(Duration::from_secs(1)).await;

	let list = client.benchmark_list.get().ok_or("The transcript is not mounted.")?;
	let offset = Rc::new(Cell::new(None));
	let previous = offset.clone();

	prelude::watch_scroll(
		move || list.node(),
		move |event| {
			let offset = event.offset.y.0;

			if previous.replace(Some(offset)) != Some(offset) {
				Probe::Scroll.updated();
			}
		},
	);

	for speed in [600, 1_800] {
		scroll(list, speed).await?;

		if offset.get().is_none_or(|y| y < 3.9 * speed as f32) {
			return Err("The transcript did not reach the expected offset.");
		}
	}

	Ok(())
}

async fn scroll(list: ElementRef, speed: u32) -> Result<(), &'static str> {
	list.scroll_to_offset(prelude::px(0.), false);

	prelude::timer(Duration::from_millis(500)).await;

	if list.measure_scroll_position().await.is_none_or(|p| p.index != 0) {
		return Err("Cannot reach the first row.");
	}

	// Use elapsed time so a missed callback cannot slow the requested travel.
	let start = prelude::next_frame().await;

	Trace::begin(Probe::Scroll)?;

	loop {
		let now = prelude::next_frame().await;
		let elapsed = now.saturating_duration_since(start).as_secs_f32();

		Probe::Scroll.frame(now);
		list.scroll_to_offset(prelude::px(elapsed.min(4.) * speed as f32), false);

		if elapsed >= 4. {
			break;
		}
	}

	Trace::finish(&format!("scroll_{speed}"), None)?;

	if list.measure_scroll_position().await.is_none_or(|p| p.index == 0) {
		return Err("The transcript did not move.");
	}

	Ok(())
}
