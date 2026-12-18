//! Check rolling metrics and keep Debug independent of full task tracing.
use std::{thread, time::Duration};

use gpui::{
	AppContext as _, Context, Entity, IntoElement, MouseExitEvent, Render, TestAppContext,
	VisualTestContext, Window,
	prelude::{ParentElement as _, Styled as _},
	profiler,
};

use crate::{
	ui_frame,
	ui_live_activity::MORPH_DURATION,
	ui_motion::HOVER_OPEN_DELAY,
	ui_performance::{self, Activity, Expansion, Metrics, PerformanceIsland, host::HostSample},
	ui_work_metrics::{Live, Sample, Summary},
};
use decodex_protocol::{AgentOutputRate, AgentThreadMetrics, AgentThreadTokenBreakdown};

struct CenteredIsland(Entity<PerformanceIsland>);
impl Render for CenteredIsland {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		gpui::div().size_full().flex().justify_center().items_start().child(self.0.clone())
	}
}

#[gpui::test]
fn disabled_idle_overlay_does_not_start_background_interaction_motion(cx: &mut TestAppContext) {
	ui_performance::preference(Some(false));

	let (_, visual) = cx.add_window_view(|_, cx| PerformanceIsland::new(cx));

	visual.update(crate::ui_frame::draw_current_frame);
	visual.update(crate::ui_frame::draw_current_frame);

	assert!(!ui_frame::interaction_active());
}

#[gpui::test]
fn island_canvas_stays_fixed_while_its_visible_contour_morphs(cx: &mut TestAppContext) {
	ui_performance::preference(Some(false));

	let (root, visual) = cx.add_window_view(|_, cx| {
		CenteredIsland(cx.new(|cx| {
			let mut island = PerformanceIsland::new(cx);

			island.work = Some(Summary {
				samples: vec![Sample { tokens: Some(2_000), ..Default::default() }],
				..Default::default()
			});

			island
		}))
	});

	visual.update(crate::ui_frame::draw_frame);

	let initial = visual.debug_bounds("activity-canvas-Work").unwrap();
	let closed = visual.debug_bounds("activity-work-island").unwrap();

	root.read_with(visual, |root, _| root.0.clone()).update(visual, |island, cx| {
		island.expansion = Expansion::Clicked;

		cx.notify();
	});

	visual.update(crate::ui_frame::draw_frame);

	thread::sleep(Duration::from_millis(110));

	visual.update(crate::ui_frame::draw_frame);

	let moving = visual.debug_bounds("activity-work-island").unwrap();

	assert!(moving.size.width > closed.size.width && moving.size.height > closed.size.height);
	assert_eq!(visual.debug_bounds("activity-canvas-Work").unwrap(), initial);

	thread::sleep(Duration::from_millis(150));

	visual.update(crate::ui_frame::draw_frame);

	assert_eq!(visual.debug_bounds("activity-canvas-Work").unwrap(), initial);
}

#[gpui::test]
fn expanding_either_capsule_keeps_the_other_in_place(cx: &mut TestAppContext) {
	ui_performance::preference(Some(true));

	let (root, visual) = cx.add_window_view(|_, cx| {
		CenteredIsland(cx.new(|cx| {
			let mut island = PerformanceIsland::new(cx);

			island.work = Some(Summary {
				samples: vec![Sample { tokens: Some(2_345_678), ..Default::default() }],
				..Default::default()
			});

			island
		}))
	});
	let island = root.read_with(visual, |root, _| root.0.clone());

	visual.update(crate::ui_frame::draw_current_frame);

	let work = visual.debug_bounds("activity-work-control").unwrap();
	let debug = visual.debug_bounds("activity-debug-control").unwrap();
	let toggle = visual.debug_bounds("performance-island-toggle").unwrap();

	visual.simulate_mouse_move(toggle.center(), None, Default::default());
	visual.run_until_parked();
	visual.executor().advance_clock(HOVER_OPEN_DELAY);
	visual.run_until_parked();
	visual.update(crate::ui_frame::draw_frame);

	thread::sleep(Duration::from_millis(70));

	visual.update(crate::ui_frame::draw_frame);

	let moving_work = visual.debug_bounds("activity-work-control").unwrap();
	let moving_debug = visual.debug_bounds("activity-debug-control").unwrap();

	assert!(
		(work.right() - moving_work.right()).abs() < gpui::px(0.5),
		"work anchor: {work:?} -> {moving_work:?}"
	);
	assert!(
		(debug.left() - moving_debug.left()).abs() < gpui::px(0.5),
		"debug anchor: {debug:?} -> {moving_debug:?}"
	);

	thread::sleep(Duration::from_millis(180));

	visual.update(crate::ui_frame::draw_frame);

	let expanded_work = visual.debug_bounds("activity-work-control").unwrap();
	let expanded_debug = visual.debug_bounds("activity-debug-control").unwrap();

	assert!((work.left() - expanded_work.left()).abs() < gpui::px(0.5));
	assert!((work.right() - expanded_work.right()).abs() < gpui::px(0.5));
	assert!((debug.left() - expanded_debug.left()).abs() < gpui::px(0.5));
	assert!(expanded_debug.right() > debug.right());
	assert_eq!(island.read_with(visual, |s, _| s.expansion), Expansion::Hover);
	assert!(
		visual.debug_bounds("performance-fps-label").unwrap().right()
			< visual.debug_bounds("performance-fps").unwrap().left()
	);

	let work_toggle = visual.debug_bounds("activity-island-toggle").unwrap();

	visual.simulate_mouse_move(work_toggle.center(), None, Default::default());
	visual.run_until_parked();
	visual.executor().advance_clock(HOVER_OPEN_DELAY);
	visual.run_until_parked();
	visual.update(crate::ui_frame::draw_frame);

	thread::sleep(Duration::from_millis(250));

	visual.update(crate::ui_frame::draw_frame);

	let expanded_work = visual.debug_bounds("activity-work-control").unwrap();
	let collapsed_debug = visual.debug_bounds("activity-debug-control").unwrap();

	assert!(expanded_work.left() < work.left());
	assert!((expanded_work.right() - work.right()).abs() < gpui::px(0.5));
	assert!((collapsed_debug.left() - debug.left()).abs() < gpui::px(0.5));
	assert!((collapsed_debug.right() - debug.right()).abs() < gpui::px(0.5));
	assert!(island.read_with(visual, |s, _| s.expanded(Activity::Work)));

	ui_performance::preference(Some(false));
}

#[gpui::test]
fn paired_islands_expand_in_the_available_space_and_keep_their_details_visible(
	cx: &mut TestAppContext,
) {
	ui_performance::preference(Some(true));

	let (root, visual) = cx.add_window_view(|_, cx| {
		CenteredIsland(cx.new(|cx| {
			let mut island = PerformanceIsland::new(cx);

			island.set_available_width(420., cx);

			island.work = Some(Summary {
				samples: vec![Sample { tokens: Some(2_000), ..Default::default() }],
				..Default::default()
			});

			island
		}))
	});

	visual.simulate_resize(gpui::size(gpui::px(800.), gpui::px(620.)));

	let island = root.read_with(visual, |root, _| root.0.clone());

	visual.update(crate::ui_frame::draw_frame);

	let work_anchor = visual.debug_bounds("activity-work-control").unwrap().right();
	let debug_anchor = visual.debug_bounds("activity-debug-control").unwrap().left();

	for (index, activity) in
		[Activity::Debug, Activity::Work, Activity::Debug, Activity::Work].into_iter().enumerate()
	{
		island.update(visual, |s, cx| {
			if index == 2 {
				s.metrics.fps = 165.;

				s.set_work(
					Some(Summary {
						samples: vec![Sample {
							tokens: Some(98_765_432_100),
							..Default::default()
						}],
						..Default::default()
					}),
					cx,
				);
			}

			s.toggle(activity);
			cx.notify();
		});

		visual.update(crate::ui_frame::draw_frame);

		thread::sleep(MORPH_DURATION + Duration::from_millis(30));

		visual.update(crate::ui_frame::draw_frame);

		let (selected, other) = if activity == Activity::Debug {
			("performance-island", "activity-work-island")
		} else {
			("activity-work-island", "performance-island")
		};
		let panel = visual.debug_bounds(selected).unwrap();
		let peer = visual.debug_bounds(other).unwrap();

		assert!(panel.size.height > gpui::px(100.), "both islands must expose their full details");
		assert!(panel.left() >= gpui::px(190.) && panel.right() <= gpui::px(610.));
		assert!(panel.right() <= peer.left() || peer.right() <= panel.left());
		assert!(
			(visual.debug_bounds("activity-work-control").unwrap().right() - work_anchor).abs()
				<= gpui::px(0.5)
		);
		assert!(
			(visual.debug_bounds("activity-debug-control").unwrap().left() - debug_anchor).abs()
				<= gpui::px(0.5)
		);
	}

	ui_performance::preference(Some(false));
}

#[gpui::test]
fn work_capsule_grows_and_shrinks_with_content_instead_of_the_agent_count(cx: &mut TestAppContext) {
	ui_performance::preference(Some(true));

	let idle = Summary { samples: vec![Default::default(); 96], ..Default::default() };
	let (island, visual) = cx.add_window_view(|_, cx| {
		let mut island = PerformanceIsland::new(cx);

		island.work = Some(idle.clone());

		island
	});

	visual.update(crate::ui_frame::draw_frame);

	let before = visual.debug_bounds("activity-work-island").unwrap();
	let label = visual.debug_bounds("activity-live-rate").unwrap();

	assert!(visual.debug_bounds("performance-live-status").is_none());
	assert!(visual.debug_bounds("performance-live-rate").is_none());
	assert!(visual.debug_bounds("performance-live-total").is_some());

	let debug = visual.debug_bounds("performance-island").unwrap();
	let fps = visual.debug_bounds("performance-fps").unwrap();

	assert!(
		(label.center().x - before.center().x - gpui::px(crate::ui_live_activity::ICON_SLOT / 2.))
			.abs()
			< gpui::px(0.5),
		"label {label:?}, island {before:?}"
	);

	let icon = visual.debug_bounds("activity-work-icon").unwrap();

	assert!(icon.right() < label.left(), "the Work icon must not overlap its value");
	assert!(
		(label.center().y - before.center().y).abs() < gpui::px(0.5),
		"work label {label:?} is not centered in {before:?}"
	);
	assert!(
		(fps.center().y - debug.center().y).abs() < gpui::px(0.5),
		"fps label {fps:?} is not centered in {debug:?}"
	);

	island.update(visual, |s, cx| {
		s.set_work(
			Some(Summary {
				working: 1,
				live: vec![],
				samples: vec![crate::ui_work_metrics::Sample {
					stats: Some(AgentThreadMetrics {
						generating: true,
						rate: Some(AgentOutputRate {
							estimated: true,
							active: true,
							output_tokens: 12_345,
							duration_ms: 1_000,
							started_at_ms: 0,
							completed_at_ms: Some(1_000),
						}),
						..Default::default()
					}),
					..Default::default()
				}],
			}),
			cx,
		);
	});
	visual.update(crate::ui_frame::draw_frame);

	thread::sleep(Duration::from_millis(250));

	visual.update(crate::ui_frame::draw_frame);

	let busy = visual.debug_bounds("activity-work-island").unwrap();

	assert_eq!(
		visual.debug_bounds("performance-island").unwrap().size.width,
		debug.size.width,
		"the FPS capsule must not grow with a wider work value"
	);

	let label = visual.debug_bounds("activity-live-rate").unwrap();

	assert!(busy.size.width > before.size.width);
	assert!(label.left() > busy.left() && label.right() < busy.right());
	assert!(visual.debug_bounds("performance-live-rate").is_some());

	island.update(visual, |s, cx| s.set_work(Some(idle), cx));
	visual.update(crate::ui_frame::draw_frame);

	thread::sleep(Duration::from_millis(250));

	visual.update(crate::ui_frame::draw_frame);

	assert_eq!(visual.debug_bounds("activity-work-island").unwrap().size.width, before.size.width);

	island.update(visual, |s, cx| {
		s.expansion = Expansion::Clicked;

		cx.notify();
	});

	visual.update(crate::ui_frame::draw_frame);

	thread::sleep(Duration::from_millis(250));

	visual.update(crate::ui_frame::draw_frame);

	assert!(visual.debug_bounds("activity-work-breakdown").is_some());

	ui_performance::preference(Some(false));
}

#[gpui::test]
fn idle_capsule_shows_current_graph_usage_without_a_stale_rate(cx: &mut TestAppContext) {
	ui_performance::preference(Some(true));

	let (island, visual) = cx.add_window_view(|_, cx| {
		let mut island = PerformanceIsland::new(cx);

		island.work = Some(Summary {
			samples: vec![Sample { tokens: Some(2_345_678), ..Default::default() }],
			..Default::default()
		});

		island
	});

	visual.update(crate::ui_frame::draw_current_frame);

	assert!(visual.debug_bounds("performance-live-total").is_some());
	assert!(
		visual.debug_bounds("performance-live-total").unwrap().right()
			< visual.debug_bounds("performance-live-total-unit").unwrap().left()
	);
	assert!(visual.debug_bounds("performance-live-rate").is_none());
	assert!(visual.debug_bounds("performance-live-status").is_none());

	for (working, generating) in [(0, false), (1, false), (1, true)] {
		island.update(visual, |s, cx| {
			s.set_work(
				Some(Summary {
					working,
					samples: vec![Sample {
						stats: Some(AgentThreadMetrics { generating, ..Default::default() }),
						..Default::default()
					}],
					..Default::default()
				}),
				cx,
			);
		});
		visual.update(crate::ui_frame::draw_frame);

		thread::sleep(Duration::from_millis(250));

		visual.update(crate::ui_frame::draw_frame);

		assert!(visual.debug_bounds("performance-live-status").is_none());
		assert_eq!(visual.debug_bounds("performance-live-total").is_some(), working == 0);
		assert_eq!(visual.debug_bounds("performance-live-rate").is_some(), working > 0);
	}

	ui_performance::preference(Some(false));
}

#[gpui::test]
fn work_statistics_fit_with_debug_and_with_more_than_ninety_agents(cx: &mut TestAppContext) {
	for debug in [false, true] {
		ui_performance::preference(Some(debug));

		let (island, visual) = cx.add_window_view(|_, cx| {
			let mut island = PerformanceIsland::new(cx);

			island.work = Some(Summary {
				working: 92,
				samples: vec![
					Sample {
						tokens: Some(13_000_000_000),
						breakdown: Some(AgentThreadTokenBreakdown {
							input_tokens: 12_000_000_000,
							cached_input_tokens: 8_000_000_000,
							output_tokens: 1_000_000_000,
							reasoning_output_tokens: 600_000_000,
						}),
						..Default::default()
					};
					92
				],
				live: (1..=92)
					.map(|index| Live {
						key: format!("live-{index}"),
						agent: format!("A{index}"),
						action: "cargo test".into(),
						sample: Sample {
							stats: Some(AgentThreadMetrics {
								active_ms: Some(8_000),
								..Default::default()
							}),
							..Default::default()
						},
					})
					.collect(),
			});
			island.expansion = Expansion::Clicked;

			island
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let pill = visual.debug_bounds("activity-work-island").unwrap();
		let work = visual.debug_bounds("activity-work-details").unwrap();

		assert!(work.bottom() <= pill.bottom());
		assert!(work.right() <= pill.right());

		let first = visual.debug_bounds("activity-live-live-1").unwrap();

		assert!(first.left() > pill.left() && first.right() < pill.right());
		assert!(
			visual.debug_bounds("activity-live-live-92").is_none(),
			"offscreen work is not rendered"
		);
		assert_eq!(pill.size.height, gpui::px(200.));

		let total = visual.debug_bounds("activity-work-total").unwrap();
		let rate = visual.debug_bounds("performance-work-rate").unwrap();

		assert!(rate.right() < total.left() && total.right() < pill.right());

		let breakdown = visual.debug_bounds("activity-work-breakdown").unwrap();

		assert!(breakdown.right() <= pill.right() && breakdown.bottom() <= pill.bottom());

		for id in [
			"performance-work-input-row",
			"performance-work-cached-row",
			"performance-work-output-row",
			"performance-work-reasoning-row",
		] {
			let cell = visual.debug_bounds(id).unwrap();

			assert!(cell.left() >= breakdown.left() && cell.right() <= breakdown.right());
		}

		let input = visual.debug_bounds("performance-work-input-row").unwrap();
		let cached = visual.debug_bounds("performance-work-cached-row").unwrap();
		let output = visual.debug_bounds("performance-work-output-row").unwrap();
		let reasoning = visual.debug_bounds("performance-work-reasoning-row").unwrap();

		assert_eq!(input.left(), cached.left());
		assert_eq!(output.left(), reasoning.left());
		assert!(input.bottom() + gpui::px(8.) <= cached.top());
		assert!(output.bottom() + gpui::px(8.) <= reasoning.top());
		assert!(output.left() - input.right() >= gpui::px(16.));

		for (unit, cell) in [
			("performance-work-input-unit", "performance-work-input-row"),
			("performance-work-output-unit", "performance-work-output-row"),
			("performance-work-cached-unit", "performance-work-cached-row"),
			("performance-work-reasoning-unit", "performance-work-reasoning-row"),
		] {
			let unit = visual.debug_bounds(unit).expect("token unit");
			let cell = visual.debug_bounds(cell).unwrap();

			assert!(unit.left() >= cell.left() && unit.right() <= cell.right());
		}

		assert!(visual.debug_bounds("performance-needs-you").is_none());
		assert!(visual.debug_bounds("performance-agent-time").is_none());
		assert_eq!(island.read_with(visual, |s, _| s.expansion), Expansion::Clicked);

		verify_statistics_layout(debug, island, visual);
	}

	ui_performance::preference(Some(false));
}

fn verify_statistics_layout(
	debug: bool,
	island: Entity<PerformanceIsland>,
	visual: &mut VisualTestContext,
) {
	if debug {
		assert!(visual.debug_bounds("performance-island-details").is_none());

		let control = visual.debug_bounds("performance-island-toggle").unwrap();

		visual.simulate_click(control.center(), Default::default());
		visual.update(crate::ui_frame::draw_frame);

		thread::sleep(Duration::from_millis(250));

		visual.update(crate::ui_frame::draw_frame);

		let details = visual.debug_bounds("performance-island-details").unwrap();
		let debug_pill = visual.debug_bounds("performance-island").unwrap();

		assert!(details.bottom() <= debug_pill.bottom(), "{details:?} outside {debug_pill:?}");
		assert!(!island.read_with(visual, |s, _| s.expanded(Activity::Work)));
		assert!(visual.debug_bounds("activity-work-details").is_none());
	} else {
		assert!(visual.debug_bounds("performance-island-details").is_none());
		assert!(island.read_with(visual, |s, _| s.task.is_none()));
	}
}

#[gpui::test]
fn hover_waits_for_dwell_cancels_on_exit_and_keeps_click_pinning(cx: &mut TestAppContext) {
	ui_performance::preference(Some(true));

	let (island, visual) = cx.add_window_view(|_, cx| {
		let mut island = PerformanceIsland::new(cx);

		island.metrics.fps = 165.;
		island.metrics.draw_frames = 1;
		island.host.gpu_percent = Some(100.);

		island
	});

	visual.update(crate::ui_frame::draw_current_frame);

	let toggle = visual.debug_bounds("performance-island-toggle").expect("island control");
	let fps = visual.debug_bounds("performance-fps").unwrap();

	assert!(fps.right() < toggle.right());
	assert!(
		visual.debug_bounds("performance-island").unwrap().size.width
			>= gpui::px(crate::ui_live_activity::MIN_CAPSULE_WIDTH)
	);

	let icon = visual.debug_bounds("activity-performance-icon").unwrap();

	assert!(icon.right() < fps.left(), "the icon has a dedicated slot before the value");
	assert!(visual.debug_bounds("performance-gpu-label").is_none());

	visual.simulate_mouse_move(toggle.center(), None, Default::default());
	visual.run_until_parked();
	visual.executor().advance_clock(HOVER_OPEN_DELAY / 2);
	visual.run_until_parked();

	assert!(!island.read_with(visual, |s, _| s.expansion.is_open()));

	// Crossing the capsule briefly must not open it after the pointer leaves.
	visual.simulate_event(MouseExitEvent {
		position: gpui::point(gpui::px(600.), gpui::px(400.)),
		pressed_button: None,
		modifiers: Default::default(),
	});
	visual.update(crate::ui_frame::draw_current_frame);
	visual.executor().advance_clock(HOVER_OPEN_DELAY);
	visual.run_until_parked();

	assert!(!island.read_with(visual, |s, _| s.expansion.is_open()));

	visual.simulate_mouse_move(toggle.center(), None, Default::default());
	visual.run_until_parked();
	visual.executor().advance_clock(HOVER_OPEN_DELAY / 2);
	visual.run_until_parked();
	// Moving inside must not restart the timer; a stationary pointer also opens.
	visual.simulate_mouse_move(
		toggle.center() + gpui::point(gpui::px(1.), gpui::px(0.)),
		None,
		Default::default(),
	);
	visual.run_until_parked();
	visual
		.executor()
		.advance_clock(HOVER_OPEN_DELAY - HOVER_OPEN_DELAY / 2 - Duration::from_millis(1));
	visual.run_until_parked();

	assert!(!island.read_with(visual, |s, _| s.expansion.is_open()));

	visual.executor().advance_clock(Duration::from_millis(1));
	visual.run_until_parked();
	visual.update(crate::ui_frame::draw_current_frame);

	assert!(island.read_with(visual, |s, _| s.expansion.is_open()));

	thread::sleep(Duration::from_millis(250));

	visual.update(crate::ui_frame::draw_frame);

	let expanded = visual.debug_bounds("performance-island-toggle").unwrap();
	let gpu = visual.debug_bounds("performance-gpu-label").unwrap();

	assert!(gpu.top() >= expanded.bottom());
	assert!(visual.debug_bounds("performance-gpu").unwrap().right() < expanded.right());

	// A native child can lose the pointer without one last MouseMove inside it.
	visual.simulate_event(MouseExitEvent {
		position: gpui::point(gpui::px(600.), gpui::px(400.)),
		pressed_button: None,
		modifiers: Default::default(),
	});
	visual.update(crate::ui_frame::draw_current_frame);
	visual.run_until_parked();

	assert!(!island.read_with(visual, |s, _| s.expansion.is_open()));

	visual.simulate_mouse_move(toggle.center(), None, Default::default());
	visual.simulate_click(toggle.center(), Default::default());

	assert_eq!(island.read_with(visual, |s, _| s.expansion), Expansion::Clicked);

	visual.run_until_parked();
	visual.executor().advance_clock(HOVER_OPEN_DELAY);
	visual.run_until_parked();
	visual.simulate_mouse_move(
		gpui::point(gpui::px(600.), gpui::px(400.)),
		None,
		Default::default(),
	);

	assert_eq!(island.read_with(visual, |s, _| s.expansion), Expansion::Clicked);

	visual.simulate_click(toggle.center(), Default::default());

	assert!(!island.read_with(visual, |s, _| s.expansion.is_open()));

	ui_performance::preference(Some(false));
}

#[gpui::test]
fn expanded_details_and_chart_fit_inside_the_compact_capsule(cx: &mut TestAppContext) {
	ui_performance::preference(Some(true));

	let (_, visual) = cx.add_window_view(|_, cx| {
		let mut island = PerformanceIsland::new(cx);

		island.expansion = Expansion::Clicked;
		island.metrics =
			Metrics { fps: 60., draw_ms: 6., submit_ms: 8., draw_frames: 1, ready_samples: 1 };
		island.host.gpu_percent = Some(40.);
		island.host.peak_memory_bytes = Some(2_000_000_000.);
		island.cpu_percent = Some(25.);

		island
	});

	visual.update(crate::ui_frame::draw_current_frame);

	let details = visual.debug_bounds("performance-island-details").expect("metric grid");
	let chart = visual.debug_bounds("performance-island-chart").expect("draw-time chart");
	let capsule = visual.debug_bounds("performance-island").unwrap();

	assert!(details.bottom() <= capsule.bottom(), "{details:?} outside {capsule:?}");
	assert!(details.right() <= capsule.right());
	assert!(chart.size.height >= gpui::px(28.));

	let cells = [
		"performance-gpu-row",
		"performance-cpu-row",
		"performance-memory-row",
		"performance-latency-row",
	]
	.map(|id| visual.debug_bounds(id).unwrap());
	let draw = visual.debug_bounds("performance-draw-row").unwrap();

	for pair in cells.as_chunks::<2>().0 {
		assert_eq!(pair[0].top(), pair[1].top());
		assert!(pair[1].left() - pair[0].right() >= gpui::px(16.));
	}

	assert_eq!(cells[0].left(), cells[2].left());
	assert_eq!(cells[1].right(), cells[3].right());
	assert!(cells[2].top() - cells[0].bottom() >= gpui::px(8.));
	assert!(draw.top() - cells[2].bottom() >= gpui::px(8.));
	assert_eq!(cells[0].left(), draw.left());
	assert_eq!(chart.top(), draw.top());
	assert_eq!(chart.left() - draw.right(), gpui::px(16.));
	assert!(chart.size.width >= gpui::px(64.));
	assert_eq!(
		visual.debug_bounds("performance-fps-label").unwrap().left(),
		draw.left() + gpui::px(crate::ui_live_activity::ICON_SLOT)
	);
	assert!(
		visual.debug_bounds("performance-fps-label").unwrap().right()
			< visual.debug_bounds("performance-fps").unwrap().left()
	);

	for id in [
		"performance-fps-unit",
		"performance-gpu-unit",
		"performance-cpu-unit",
		"performance-memory-unit",
		"performance-latency-unit",
		"performance-draw-unit",
	] {
		let unit = visual.debug_bounds(id).expect("metric unit");

		assert!(unit.left() >= capsule.left() && unit.right() <= capsule.right());
	}

	assert_eq!(capsule.size.height, gpui::px(140.));
	assert!(
		capsule.size.width <= gpui::px(240.),
		"ordinary metrics should not reserve a wide empty panel"
	);
	assert!(visual.debug_bounds("performance-island-note").is_none());

	ui_performance::preference(Some(false));
}

#[gpui::test]
fn metric_columns_fit_their_content_and_adapt_together_for_wider_values(cx: &mut TestAppContext) {
	ui_performance::preference(Some(true));

	let (island, visual) = cx.add_window_view(|_, cx| {
		let mut island = PerformanceIsland::new(cx);

		island.expansion = Expansion::Clicked;

		island
	});

	visual.update(crate::ui_frame::draw_current_frame);

	let ids = [
		"performance-fps",
		"performance-gpu",
		"performance-cpu",
		"performance-memory",
		"performance-latency",
		"performance-draw",
	];
	let before = visual.debug_bounds("performance-island").unwrap();

	island.update(visual, |s, cx| {
		s.metrics = Metrics {
			fps: 165.,
			draw_ms: 26.5,
			submit_ms: 12_345.4,
			draw_frames: 82,
			ready_samples: 82,
		};
		s.cpu_percent = Some(1_234.);
		s.host.gpu_percent = Some(100.);
		s.host.peak_memory_bytes = Some(12_300_000_000_000_000.);

		cx.notify();
	});

	visual.update(crate::ui_frame::draw_current_frame);

	thread::sleep(Duration::from_millis(250));

	visual.update(crate::ui_frame::draw_frame);

	let after = visual.debug_bounds("performance-island").unwrap();

	assert!(after.size.width > before.size.width, "wide values receive their measured width");
	assert_eq!(after.size.height, before.size.height);

	for id in ids {
		let bounds = visual.debug_bounds(id).unwrap();

		assert!(
			bounds.left() >= after.left() && bounds.right() <= after.right(),
			"{id}: {bounds:?} outside {after:?}"
		);
	}
	for (id, label) in [
		("performance-cpu", "performance-cpu-label"),
		("performance-memory", "performance-memory-label"),
		("performance-draw", "performance-draw-label"),
		("performance-latency", "performance-latency-label"),
	] {
		let label = visual.debug_bounds(label).unwrap();
		let value = visual.debug_bounds(id).unwrap();

		assert_eq!(label.left(), value.left(), "{id}");
		assert_eq!(label.bottom(), value.top(), "{id}: {label:?} overlaps {value:?}");
		assert!(label.right() <= value.right(), "{id}: label exceeds its column");
	}

	ui_performance::preference(Some(false));
}

#[gpui::test]
fn draw_history_keeps_real_samples_in_background_without_inserting_missing_zeros(
	cx: &mut TestAppContext,
) {
	let island = cx.new(PerformanceIsland::new);

	island.update(cx, |island, _| {
		for index in 1..=40 {
			island.record(Metrics { draw_frames: 5, draw_ms: index as f64, ..Default::default() });
			island.record(Metrics::default());
		}

		assert_eq!(island.history.len(), 40);
		assert_eq!(island.history.front().map(|s| s.1), Some(1.));
		assert_eq!(island.history.back().map(|s| s.1), Some(40.));
		assert!(island.history.iter().all(|value| value.1 > 0.));
	});
}

#[gpui::test]
fn metrics_use_only_the_new_histogram_samples(cx: &mut TestAppContext) {
	let (_, visual) = cx.add_window_view(|_, cx| PerformanceIsland::new(cx));

	visual.update(|window, _| {
		let mut previous = window.frame_duration_snapshot();

		previous.draw_duration_histogram.record(100_000_000).unwrap();
		previous.present_interval_histogram.record(100_000_000).unwrap();

		let mut next = previous.clone();

		for value in [2_000_000, 4_000_000] {
			next.draw_duration_histogram.record(value).unwrap();
		}
		for value in [6_000_000, 12_000_000] {
			next.present_interval_histogram.record(value).unwrap();
		}

		next.dirty_to_present_histogram.record(9_000_000).unwrap();

		let metrics = Metrics::collect(next, &previous, 0.5).unwrap();

		assert_eq!(metrics.draw_frames, 2);
		assert_eq!(metrics.fps, 4.);
		assert!((4. ..4.01).contains(&metrics.draw_ms));
		assert!((9. ..9.01).contains(&metrics.submit_ms));
	});
}

#[gpui::test]
fn collapsed_debug_updates_only_for_changed_readouts(cx: &mut TestAppContext) {
	cx.update(|cx| {
		let island = cx.new(PerformanceIsland::new);

		island.update(cx, |island, _| {
			let host = |gpu_percent| HostSample { gpu_percent, ..Default::default() };
			let frames = |fps| Metrics { fps, ..Default::default() };

			assert!(island.record_sample(frames(60.1), host(Some(40.1)), Some(120.), 0.5));
			assert!(!island.record_sample(frames(60.4), host(Some(40.4)), Some(60.), 0.5));
			assert_eq!(island.metrics.fps, 60.4);
			assert_eq!(island.display_hz, Some(60.));
			assert!(island.record_sample(frames(60.4), host(None), Some(60.), 0.5));
			assert!(island.record_sample(frames(0.), host(None), Some(60.), 0.5));

			island.activity = Activity::Debug;
			island.expansion = Expansion::Clicked;

			assert!(island.record_sample(frames(0.), host(None), Some(60.), 0.5));
		});
	});
}

#[gpui::test]
fn disabling_the_overlay_stops_sampling_without_enabling_task_traces(cx: &mut TestAppContext) {
	let was_tracing = profiler::trace_enabled();

	ui_performance::preference(Some(true));

	let (island, visual) = cx.add_window_view(|_, cx| PerformanceIsland::new(cx));

	visual.update(crate::ui_frame::draw_current_frame);

	assert!(island.read_with(visual, |s, _| s.task.is_some()));
	assert_eq!(profiler::trace_enabled(), was_tracing);

	ui_performance::preference(Some(false));

	visual.update(|window, cx| {
		cx.refresh_windows();
		window.draw(cx).clear(cx);
	});

	assert!(island.read_with(visual, |s, _| s.task.is_none()));
	assert_eq!(profiler::trace_enabled(), was_tracing);
}
