//! NSH reports the app's presented frames. Host counters have distinct process and system scopes.
use std::time::{Duration, Instant};

use nsh_core::{
	element::{Lifecycle, PerfStats},
	prelude::{
		FpsMode, Signal, cleanup, computed, effect, fps_enabled, lifecycle, perf_stats,
		set_fps_enabled, set_fps_mode, signal, spawn, timer, untracked,
	},
};

use crate::Client;

#[derive(Clone, Default, PartialEq)]
pub(super) struct Readout {
	pub(super) summary: String,
	pub(super) rows: Vec<(&'static str, String)>,
	/// Recent FPS divided by the corresponding measured display refresh rate.
	pub(super) history: Vec<f32>,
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
			self.history.push((fps / hz).min(1.));
		} else {
			self.history.clear();
		}
	}
}

pub(super) fn observe(client: Client) -> Signal<Readout> {
	let mut initial = Readout::default();
	initial.record(None, None, None, None);
	let value = signal(initial.clone());
	let visible = computed(move || client.visible.get() && lifecycle() != Lifecycle::Background);

	effect(move || {
		if !visible.get() {
			value.set(initial.clone());
			return;
		}
		// Do not stop a monitor that was already enabled outside the island.
		if !untracked(fps_enabled) {
			set_fps_mode(FpsMode::Hidden);
			set_fps_enabled(true);
			cleanup(|| set_fps_enabled(false));
		}
		spawn(async move {
			let mut previous = process_usage();
			loop {
				timer(Duration::from_secs(1)).await;
				let gpu = crate::background(async { host::gpu() }).await.ok().flatten();
				let current = process_usage();
				let cpu = current.zip(previous).and_then(|((now, used, _), (then, old, _))| {
					let elapsed = now.duration_since(then).as_secs_f64();
					(elapsed > 0. && used >= old).then(|| 100. * (used - old) / elapsed)
				});
				previous = current;
				let mut next = value.get_untracked();
				next.record(perf_stats(), cpu, current.map(|(_, _, peak)| peak), gpu);
				value.set(next);
			}
		});
	});
	value
}

fn process_usage() -> Option<(Instant, f64, u64)> {
	let mut usage = std::mem::MaybeUninit::uninit();
	// SAFETY: getrusage fills the entire output on success. macOS reports peak RSS in bytes.
	let usage = unsafe {
		if libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) != 0 {
			return None;
		}
		usage.assume_init()
	};
	let seconds = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
	Some((
		Instant::now(),
		seconds(usage.ru_utime) + seconds(usage.ru_stime),
		usage.ru_maxrss.try_into().ok()?,
	))
}

// Read the busiest device's utilization from the same IOKit counters as the previous client.
mod host {
	use std::{
		ffi::{c_char, c_void},
		ptr,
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
			std::iter::from_fn(|| {
				let entry = IOIteratorNext(iterator.0);
				(entry != 0).then(|| Io(entry))
			})
			.filter_map(utilization)
			.max_by(f64::total_cmp)
		})
	}
}

#[cfg(test)]
mod tests {
	use super::{PerfStats, Readout};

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
		assert_eq!(value.history, [0.]);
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
		assert_eq!(value.history[28..], [0.5, 1.]);
		stats.refresh_rate = None;
		value.record(Some(stats), None, None, None);
		assert!(value.history.is_empty());
	}
}
