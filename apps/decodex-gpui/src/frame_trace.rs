//! Opt-in, bounded GPUI frame measurements. No conversation content is recorded.
//! Set DECODEX_FRAME_TRACE to an output path before launching a release build.
//! Set DECODEX_FRAME_TRACE_SCROLL=1 to exercise the restored transcript after launch.
use std::{
	env,
	fs::{self, OpenOptions},
	io::Write as _,
	path::PathBuf,
	sync::{Arc, LazyLock, Mutex, OnceLock},
	thread,
	time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use gpui::{
	AnyWindowHandle, App, PlatformInput, ScrollDelta, ScrollEvent, Window,
	profiler::{self, FrameEvent, FrameTimingCollector},
};
use serde_json::Value;

use crate::ui_frame;

/// Record the first occurrence of a startup milestone at this call site.
#[macro_export]
macro_rules! startup_once {
	($name:literal) => {{
		static FIRST: std::sync::Once = std::sync::Once::new();
		FIRST.call_once(|| $crate::frame_trace::startup_milestone($name));
	}};
}

static ROWS: OnceLock<(Instant, Mutex<TraceRows>)> = OnceLock::new();

#[derive(Clone, Default)]
struct TraceRows {
	details: Vec<Value>,
	viewport: Vec<Value>,
	interactions: Vec<Value>,
}

/// Record value-free launch milestones only when a diagnostic output path is set.
pub(crate) fn startup_milestone(name: &'static str) {
	static PATH: LazyLock<Option<PathBuf>> =
		LazyLock::new(|| env::var_os("DECODEX_DESKTOP_STARTUP_TRACE").map(PathBuf::from));

	if let Some(path) = PATH.as_deref()
		&& let Ok(mut output) = OpenOptions::new().create(true).append(true).open(path)
		&& let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH)
	{
		let _ = output.write_all(format!("{name} {}\n", now.as_micros()).as_bytes());
	}
}

/// Count region rebuilds without recording conversation content or identifiers.
pub(crate) fn surface_render(surface: &'static str) {
	record(
		|at_ms| serde_json::json!({"at_ms": at_ms, "phase": "surface_render", "surface": surface}),
	);
}

/// Compare a sidebar's moving clip with its stable content canvas.
pub(crate) fn sidebar_geometry(visible_width: f32, content_width: f32) {
	record(
		|at_ms| serde_json::json!({"at_ms":at_ms,"phase":"sidebar_geometry","visible_width":visible_width,"content_width":content_width}),
	);
}

/// Compare the public native control row and GPUI placement without window text.
#[cfg(all(target_os = "macos", not(test)))]
pub(crate) fn native_chrome(center: f64, top: f64, height: f64, frame: [f64; 4], screen_top: f64) {
	record(
		|at_ms| serde_json::json!({"at_ms":at_ms,"phase":"native_chrome","native_center_y":center,"gpui_top":top,"titlebar_height":height,"window_frame":frame,"screen_top":screen_top}),
	);
}

/// Check that native titlebar layers route pointer input to the registered control.
#[cfg(all(target_os = "macos", not(test)))]
pub(crate) fn titlebar_hit(control: usize, hit: bool) {
	record(
		|at_ms| serde_json::json!({"at_ms":at_ms,"phase":"titlebar_hit","control":control,"hit":hit}),
	);
}

/// Link a menu's pointer, selection and presentation without recording user input.
pub(crate) fn popup_event(event: &'static str, menu: Option<&'static str>, visible: bool) {
	record_into(
		|rows| &mut rows.interactions,
		|at_ms| serde_json::json!({"at_ms":at_ms,"phase":"popup","event":event,"menu":menu,"visible":visible}),
	);
}

/// Record a bounded voice lifecycle stage without audio, text or identities.
pub(crate) fn voice_event(stage: &'static str) {
	record(|at_ms| serde_json::json!({"at_ms":at_ms,"phase":"voice","stage":stage}));
}

pub(crate) fn mermaid_prepared(duration: Duration, width: f32, height: f32) {
	record(|at_ms| {
		serde_json::json!({
			"at_ms": at_ms, "phase": "mermaid_prepared", "height": height, "width": width,
			"prepare_ms": duration.as_secs_f64() * 1_000.,
		})
	});
}

/// Trace row presentation alongside frame timing, without message content.
pub(crate) fn row_arrival(position: u64, phase: &str, progress: f32, height: f32) {
	record_row(Some(position), phase, Some(progress), height, None);
}

pub(crate) fn row_layout(position: u64, height: f32, scroll_offset: f32) {
	record_row(Some(position), "layout", None, height, Some(scroll_offset));
}

pub(crate) fn transcript_layout(maximum: f32, offset: f32) {
	record_into(
		|rows| &mut rows.viewport,
		|at_ms| serde_json::json!({"at_ms": at_ms, "phase": "viewport", "position": null, "progress": null, "height": maximum, "scroll_offset": offset}),
	);
}

/// Record only Graph geometry and reveal state, with no task identifiers or text.
pub(crate) fn graph_paint(zoom: f32, pan: (f32, f32), size: (f32, f32), reveal: f32) {
	record(
		|at_ms| serde_json::json!({"at_ms": at_ms, "phase": "graph", "zoom": zoom, "pan": [pan.0, pan.1], "size": [size.0, size.1], "reveal": reveal}),
	);
}

pub(crate) fn start(cx: &mut App) {
	start_for(cx, Duration::from_secs(60));
}

/// Drive the production wheel handler once per display callback. The trace's
/// viewport samples distinguish actual scrolling from time at either endpoint.
pub(crate) fn scroll_restored_transcript(window: AnyWindowHandle, cx: &mut App) {
	if !profiler::trace_enabled() || env::var("DECODEX_FRAME_TRACE_SCROLL").as_deref() != Ok("1") {
		return;
	}

	cx.spawn(async move |cx| {
		cx.background_executor().timer(Duration::from_secs(12)).await;

		let _ = window.update(cx, |_, window, _| {
			if window.is_window_active() {
				let start = Instant::now();

				scroll_probe_marker("scroll_probe_started");

				window.on_next_frame(move |window, cx| scroll_frame(start, start, window, cx));
			}
		});
	})
	.detach();
}

pub(crate) fn scroll_at_viewport_center(delta: f32, window: &mut Window, cx: &mut App) {
	window.dispatch_event(
		PlatformInput::Scroll(ScrollEvent {
			position: window.viewport_size().map(|value| value / 2.).into(),
			delta: ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(delta))),
			..Default::default()
		}),
		cx,
	);
}

/// Isolated display fixtures use the same trace with a bounded capture duration.
pub(crate) fn start_for(cx: &mut App, duration: Duration) {
	let Some(path) = env::var_os("DECODEX_FRAME_TRACE") else { return };
	let start = Instant::now();
	let _ = ROWS.set((start, Mutex::new(TraceRows::default())));
	let started_at_ms = SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|d| d.as_millis());

	profiler::set_trace_enabled(true);

	let activity = Arc::new(Mutex::new(Vec::new()));
	let observations = activity.clone();
	let mut collector = FrameTimingCollector::new();

	cx.spawn(async move |cx| {
		while start.elapsed() < duration {
			let sample = cx.update(|cx| {
				let windows: Vec<_> = cx.windows().into_iter().filter_map(|handle| {
					handle.update(cx, |_, window, _| {
						#[cfg(all(target_os = "macos", not(test)))]
						let glass = crate::ui_theme::native_material_panel::observed_style(window);
						#[cfg(all(target_os = "macos", not(test)))]
						let tinted = crate::ui_theme::native_material_panel::observed_tint(window);
						#[cfg(all(target_os = "macos", not(test)))]
						let material = crate::ui_theme::native_material_panel::observed_material(window);
						#[cfg(all(target_os = "macos", not(test)))]
						let rendering = crate::ui_theme::native_material_panel::observed_rendering(window);
						#[cfg(any(not(target_os = "macos"), test))]
						let glass = None::<isize>;
						#[cfg(any(not(target_os = "macos"), test))]
						let tinted = None::<bool>;
						#[cfg(any(not(target_os = "macos"), test))]
						let material = None::<&str>;
						#[cfg(any(not(target_os = "macos"), test))]
						let rendering = None::<Value>;

						serde_json::json!({"window": format!("{:?}", handle.window_id()), "key": window.is_window_active(), "visible": window.is_visible(), "accessibility_active": window.is_a11y_active(), "glass_style": glass, "glass_tinted": tinted, "material": material, "rendering": rendering})
					}).ok()
				}).collect();

				serde_json::json!({"at_ms": start.elapsed().as_secs_f64() * 1_000., "application_active": ui_frame::application_active(), "full_background_rendering": ui_frame::background_rendering(None), "interaction_animation":ui_frame::interaction_active(), "windows": windows})
			});

			observations.lock().expect("frame activity").push(sample);
			cx.background_executor().timer(Duration::from_millis(100)).await;
		}
	}).detach();
	thread::spawn(move || {
		// Stop completely after the capture interval. The GPUI ring is bounded.
		thread::sleep(duration);

		let frames = collector.collect_unseen();

		profiler::set_trace_enabled(false);

		let presentations: Vec<_> = frames
			.iter()
			.filter_map(|event| {
				let FrameEvent::Present(f) = event else { return None };

				Some(serde_json::json!({
					"window": format!("{:?}", f.window_id),
					"start_ms": f.present_start.duration_since(start).as_secs_f64() * 1_000.,
					"submit_ms": f.present_duration().as_secs_f64() * 1_000.,
					"animation_interval_ms": f.animation_interval.map(|d| d.as_secs_f64() * 1_000.),
				}))
			})
			.collect();
		let rows: Vec<_> = frames
			.iter()
			.filter_map(|event| {
				let FrameEvent::Draw(f) = event else { return None };

				Some(serde_json::json!({
					"window": format!("{:?}", f.window_id),
					"start_ms": f.draw_start.duration_since(start).as_secs_f64() * 1_000.,
					"draw_ms": f.draw_duration().as_secs_f64() * 1_000.,
					"dirty_to_draw_ms": f.dirty_to_draw_duration().map(|d| d.as_secs_f64() * 1_000.),
					"invalidations": f.invalidations,
				}))
			})
			.collect();
		let TraceRows { mut details, viewport, interactions } = ROWS
			.get()
			.map(|(_, rows)| rows.lock().expect("row frame measurements").clone())
			.unwrap_or_default();

		details.extend(interactions);
		details.sort_by(|left, right| {
			left["at_ms"]
				.as_f64()
				.unwrap_or_default()
				.total_cmp(&right["at_ms"].as_f64().unwrap_or_default())
		});

		let (surfaces, recorded_rows): (Vec<_>, Vec<_>) =
			details.into_iter().partition(|row| row["phase"] == "surface_render");
		let (graph, recorded_rows): (Vec<_>, Vec<_>) =
			recorded_rows.into_iter().partition(|row| row["phase"] == "graph");
		let (popups, arrivals): (Vec<_>, Vec<_>) =
			recorded_rows.into_iter().partition(|row| row["phase"] == "popup");
		let (native_panels, arrivals): (Vec<_>, Vec<_>) =
			arrivals.into_iter().partition(|row| row["phase"] == "native_panel_place");
		let report = serde_json::json!({"schema": 7, "started_at_ms": started_at_ms, "note": "CPU draw and platform submission timing; excludes GPU completion and screen scanout. Activity samples distinguish foreground from hidden or inactive windows. Native glass styles: 0 regular, 1 clear. Row arrivals record presentation progress without message content. Viewport height is the scroll maximum after layout. Graph frames record only camera geometry and reveal opacity. Surface renders count region rebuilds without identifiers or content. Popup events link pointer, selection and native presentation without user text. Native panel events measure geometry updates outside GPUI draw timing.", "frames": rows, "presentations": presentations, "activity": *activity.lock().expect("frame activity"), "row_arrivals": arrivals, "viewport": viewport, "graph_frames": graph, "surface_renders": surfaces, "popup_events": popups, "native_panels":native_panels});

		if let Err(error) = fs::write(path, report.to_string()) {
			eprintln!("Could not write frame measurements: {error}");
		}
	});
}

/// Measure native geometry work separately from GPUI frame construction.
#[cfg(all(target_os = "macos", not(test)))]
pub(crate) fn native_panel_place(started: Instant, resized: bool) {
	record_into(
		|rows| &mut rows.interactions,
		|at_ms| serde_json::json!({"at_ms":at_ms,"phase":"native_panel_place","resized":resized,"duration_ms":started.elapsed().as_secs_f64()*1_000.}),
	);
}

fn scroll_frame(start: Instant, previous: Instant, window: &mut Window, cx: &mut App) {
	let now = Instant::now();
	let elapsed = now.duration_since(start);

	if elapsed >= Duration::from_secs(16) || !window.is_window_active() {
		scroll_probe_marker("scroll_probe_stopped");

		return;
	}

	let direction = if (elapsed.as_secs() / 2).is_multiple_of(2) { 1. } else { -1. };
	let seconds = now.duration_since(previous).min(Duration::from_millis(50)).as_secs_f32();

	scroll_at_viewport_center(direction * 180. * seconds, window, cx);

	window.on_next_frame(move |window, cx| scroll_frame(start, now, window, cx));
}

fn scroll_probe_marker(phase: &'static str) {
	record_into(
		|rows| &mut rows.interactions,
		|at_ms| serde_json::json!({"at_ms": at_ms, "phase": phase}),
	);
}

fn record_row(
	position: Option<u64>,
	phase: &str,
	progress: Option<f32>,
	height: f32,
	scroll_offset: Option<f32>,
) {
	record(
		|at_ms| serde_json::json!({"at_ms": at_ms, "position": position, "phase": phase, "progress": progress, "height": height, "scroll_offset": scroll_offset}),
	);
}

fn record(row: impl FnOnce(f64) -> Value) {
	record_into(|rows| &mut rows.details, row);
}

fn record_into(channel: fn(&mut TraceRows) -> &mut Vec<Value>, row: impl FnOnce(f64) -> Value) {
	if !profiler::trace_enabled() {
		return;
	}

	let Some((start, rows)) = ROWS.get() else { return };
	let mut rows = rows.lock().expect("row frame measurements");
	let rows = channel(&mut rows);

	if rows.len() < 16_384 {
		rows.push(row(start.elapsed().as_secs_f64() * 1_000.));
	}
}
