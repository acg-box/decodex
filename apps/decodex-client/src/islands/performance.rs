//! NSH reports the app's presented frames. Host counters have distinct process and system scopes.
// Read the busiest device's utilization from the same IOKit counters as the previous client.
mod host {
	use std::{
		ffi::{c_char, c_void},
		iter, ptr,
	};

	use objc2::{
		rc::{Retained, autoreleasepool},
		runtime::AnyObject,
	};
	use objc2_foundation::{NSDictionary, NSNumber, NSString};

	#[link(name = "IOKit", kind = "framework")]
	unsafe extern "C" {
		fn IOServiceMatching(name: *const c_char) -> *const c_void;
		fn IOServiceGetMatchingServices(
			port: u32,
			matching: *const c_void,
			iterator: *mut u32,
		) -> i32;
		fn IOIteratorNext(iterator: u32) -> u32;
		fn IORegistryEntryCreateCFProperty(
			entry: u32,
			key: *const c_void,
			allocator: *const c_void,
			options: u32,
		) -> *const c_void;
		fn IOObjectRelease(object: u32) -> i32;
	}
	struct Io(u32);
	impl Drop for Io {
		fn drop(&mut self) {
			unsafe {
				IOObjectRelease(self.0);
			}
		}
	}

	pub(super) fn gpu() -> Option<f64> {
		// SAFETY: IOKit consumes the matching dictionary. The iterator and every
		// successful IOIteratorNext call return a handle that Io releases once.
		autoreleasepool(|_| unsafe {
			let matching = IOServiceMatching(c"IOAccelerator".as_ptr());
			let mut iterator = 0;

			if matching.is_null()
				|| IOServiceGetMatchingServices(0, matching, &mut iterator) != 0
				|| iterator == 0
			{
				return None;
			}

			let iterator = Io(iterator);

			iter::from_fn(|| {
				let entry = IOIteratorNext(iterator.0);

				(entry != 0).then(|| Io(entry))
			})
			.filter_map(utilization)
			.max_by(f64::total_cmp)
		})
	}

	fn utilization(entry: Io) -> Option<f64> {
		let key = NSString::from_str("PerformanceStatistics");
		// SAFETY: IOKit returns a retained property list, bridged to Foundation.
		// The entry and the property key remain valid until the read finishes.
		let property = unsafe {
			let raw = IORegistryEntryCreateCFProperty(
				entry.0,
				(&*key as *const NSString).cast(),
				ptr::null(),
				0,
			);

			Retained::<AnyObject>::from_raw(raw.cast_mut().cast())?
		};
		let dictionary = property.downcast_ref::<NSDictionary>()?;
		let value = dictionary.objectForKey(&NSString::from_str("Device Utilization %"))?;
		let percent = value.downcast_ref::<NSNumber>()?.doubleValue();

		(0. ..=100.).contains(&percent).then_some(percent)
	}
}

use std::{
	f32::consts::TAU,
	mem::MaybeUninit,
	time::{Duration, Instant},
};

use libc::{RUSAGE_SELF, timeval};
use nsh_core::{
	element::{Lifecycle, PerfStats},
	prelude::{
		self, AccessibilityRole, Accessible as _, FpsMode, IntoElement, Painter, Signal,
		Styled as _, fps_enabled,
	},
};

use crate::{Client, settings};

#[derive(Clone, Default, PartialEq)]
pub(super) struct Readout {
	pub(super) summary: String,
	pub(super) rows: Vec<(&'static str, String)>,
	/// Recent FPS divided by the corresponding measured display refresh rate.
	pub(super) history: Vec<(Instant, f32)>,
}
impl Readout {
	fn record(
		&mut self,
		stats: Option<PerfStats>,
		cpu: Option<f64>,
		peak: Option<u64>,
		gpu: Option<f64>,
	) {
		let fps = stats.map(|s| s.fps).filter(|v| v.is_finite() && *v >= 0.);
		let hz = stats.and_then(|s| s.refresh_rate).filter(|v| v.is_finite() && *v > 0.);
		let late = stats
			.filter(|_| fps.is_some_and(|v| v > 0.) && hz.is_some())
			.map(|s| s.dropped.0)
			.filter(|v| (0. ..=1.).contains(v));
		let percent = |v: Option<f64>| v.map_or_else(|| "—".into(), |v| format!("{v:.0}%"));
		let memory =
			|v: Option<u64>| v.map_or_else(|| "—".into(), |v| format!("{:.1} GB", v as f64 / 1e9));

		self.summary = fps.map_or_else(|| "— FPS".into(), |v| format!("{v:.0} FPS"));
		self.rows = vec![
			("System GPU", percent(gpu)),
			("UI CPU", percent(cpu)),
			("UI RAM", memory(stats.and_then(|s| s.memory))),
			("UI peak RAM", memory(peak)),
			("Display", hz.map_or_else(|| "—".into(), |v| format!("{v:.0} Hz"))),
			("Late frames", late.map_or_else(|| "—".into(), |v| format!("{:.1}%", 100. * v))),
		];

		if let Some((fps, hz)) = fps.zip(hz) {
			if self.history.len() == 30 {
				self.history.remove(0);
			}

			let now = Instant::now();

			if self
				.history
				.last()
				.is_some_and(|&(at, _)| now.duration_since(at) > Duration::from_secs(2))
			{
				self.history.clear();
			}

			self.history.push((now, (fps / hz).min(1.)));
		} else {
			self.history.clear();
		}
	}
}

pub(super) fn sparkline(history: &[(Instant, f32)], width: f32) -> impl IntoElement {
	let samples = points(history, width);

	prelude::canvas(move || {
		let color = prelude::rgb(settings::accent());
		let Some(&(mut x, mut y)) = samples.first() else { return Painter::new() };
		let mut path =
			Painter::new().stroke_color(color).line_width(1.8).begin_path().move_to(x, y);

		for &(u, v) in &samples[1..] {
			let mid = prelude::px((x + u) * 0.5);

			path = path.bezier_curve_to(
				prelude::point(mid, prelude::px(y)),
				prelude::point(mid, prelude::px(v)),
				prelude::point(prelude::px(u), prelude::px(v)),
			);
			(x, y) = (u, v);
		}

		path.stroke().begin_path().fill_color(color).arc(x, y, 2., 0., TAU).fill()
	})
	.w_full()
	.h(prelude::px(24.))
	.role(AccessibilityRole::Image)
	.label("Recent frame rate relative to display refresh")
}

pub(super) fn observe(client: Client) -> Signal<Readout> {
	let mut initial = Readout::default();

	initial.record(None, None, None, None);

	let value = prelude::signal(initial.clone());
	let visible = prelude::computed(move || {
		super::debug_enabled()
			&& client.visible.get()
			&& prelude::lifecycle() != Lifecycle::Background
	});

	prelude::effect(move || {
		if !visible.get() {
			value.set(initial.clone());

			return;
		}
		// Do not stop a monitor that was already enabled outside the island.
		if !prelude::untracked(fps_enabled) {
			prelude::set_fps_mode(FpsMode::Hidden);
			prelude::set_fps_enabled(true);
			prelude::cleanup(|| prelude::set_fps_enabled(false));
		}

		prelude::spawn(async move {
			let mut previous = process_usage();

			loop {
				prelude::timer(Duration::from_secs(1)).await;

				let gpu = crate::background(async { host::gpu() }).await.ok().flatten();
				let current = process_usage();
				let cpu = current.zip(previous).and_then(|((now, used, _), (then, old, _))| {
					let elapsed = now.duration_since(then).as_secs_f64();

					if elapsed > 0. && used >= old {
						Some(100. * (used - old) / elapsed)
					} else {
						None
					}
				});

				previous = current;

				let mut next = value.get_untracked();

				next.record(prelude::perf_stats(), cpu, current.map(|(_, _, peak)| peak), gpu);
				value.set(next);
			}
		});
	});

	value
}

// Keep one time scale from the first sample. Redraw with the measurement,
// without a frame loop that would change the very rate we are measuring.
fn points(history: &[(Instant, f32)], width: f32) -> Vec<(f32, f32)> {
	let Some(&(end, _)) = history.last() else { return Vec::new() };

	history
		.iter()
		.map(|&(at, value)| {
			let x = 2. + (width - 4.) * (1. - end.duration_since(at).as_secs_f32() / 16.);

			(x, 22. - 20. * value)
		})
		.filter(|&(x, _)| x >= 0.)
		.collect()
}

fn process_usage() -> Option<(Instant, f64, u64)> {
	let mut usage = MaybeUninit::uninit();
	// SAFETY: getrusage fills the entire output on success. macOS reports peak RSS in bytes.
	let usage = unsafe {
		if libc::getrusage(RUSAGE_SELF, usage.as_mut_ptr()) != 0 {
			return None;
		}

		usage.assume_init()
	};
	let seconds = |t: timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;

	Some((
		Instant::now(),
		seconds(usage.ru_utime) + seconds(usage.ru_stime),
		usage.ru_maxrss.try_into().ok()?,
	))
}
#[cfg(test)]
mod tests {
	use std::time::{Duration, Instant};

	use crate::islands::performance::{PerfStats, Readout};

	#[test]
	fn sparkline_uses_elapsed_time_and_does_not_stretch_short_history() {
		let now = Instant::now();
		let history =
			[(now - Duration::from_secs(17), 1.), (now - Duration::from_secs(4), 0.5), (now, 1.)];

		assert_eq!(super::points(&history, 164.), [(122., 12.), (162., 2.)]);
	}

	#[test]
	fn idle_is_distinct_from_missing() {
		let mut value = Readout::default();

		value.record(None, None, None, None);

		assert_eq!(value.summary, "— FPS");
		assert!(value.rows.iter().all(|(_, v)| v == "—"));

		let mut idle = PerfStats::default();

		idle.refresh_rate = Some(60.);

		value.record(Some(idle), Some(0.), None, None);

		assert_eq!(value.summary, "0 FPS");
		assert_eq!(value.rows[1].1, "0%");
		assert_eq!(value.rows[5].1, "—");
		assert_eq!(value.history[0].1, 0.);
	}

	#[test]
	fn sparkline_scales_each_sample_with_its_own_display_and_drops_stale_values() {
		let mut value = Readout::default();
		let mut stats = PerfStats::default();

		stats.fps = 60.;
		stats.refresh_rate = Some(120.);

		for _ in 0..40 {
			value.record(Some(stats), None, None, None);
		}

		stats.refresh_rate = Some(60.);

		value.record(Some(stats), None, None, None);

		assert_eq!(value.history.len(), 30);
		assert_eq!((value.history[28].1, value.history[29].1), (0.5, 1.));

		value.history.last_mut().unwrap().0 -= std::time::Duration::from_secs(5);

		value.record(Some(stats), None, None, None);

		assert_eq!(value.history.len(), 1);

		stats.refresh_rate = None;

		value.record(Some(stats), None, None, None);

		assert!(value.history.is_empty());
	}
}
