//! Compact response statistics with hover details, independent of transcript layout.

use std::{cell::Cell, rc::Rc, time::Instant};

use gpui::{
	self, Anchor, AnyElement, AnyWindowHandle, App, Bounds, Context, Div, IntoElement, Pixels,
	RenderOnce, Role, SharedString, Stateful, Window,
	prelude::{
		FluentBuilder as _, InteractiveElement as _, ParentElement as _,
		StatefulInteractiveElement as _, Styled as _,
	},
};

use crate::{
	shell::agent_surface::{
		self,
		conversation_metric::{self, Metric},
		markdown,
		ui_theme::{CAPTION_SIZE, TEXT, TEXT_MUTED},
	},
	ui_motion::{self, HoverIntent, Tween},
	ui_theme::{
		self, ACTION_GROUP_GAP, METADATA_GAP, POPOVER_GAP, RESPONSE_FOOTER_EXTENT,
		RESPONSE_FOOTER_HEIGHT, foreground::BODY, typography,
	},
};
use decodex_protocol::{
	AgentHistoryEntryDto, AgentSpendDto, AgentTurnTimingDto, AgentTurnUsageDto,
};

const LEGACY_API_PRICE_EXPLANATION: &str = concat!(
	"API price equivalent from recorded model, speed and token usage, including cached input. ",
	"This is an estimate of model usage value, not a subscription invoice.",
);

#[derive(Clone, Default)]
pub(super) struct FooterPresentation {
	pub ready: Rc<Cell<bool>>,
	pub progress: Rc<Cell<f32>>,
}

#[derive(IntoElement)]
pub(super) struct FinishedFooter {
	pub visible: bool,
	pub presentation: Option<FooterPresentation>,
	pub child: Option<AnyElement>,
}
impl RenderOnce for FinishedFooter {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let target =
			if self.visible && self.presentation.as_ref().is_none_or(|state| state.ready.get()) {
				1.
			} else {
				0.
			};
		// Keep this slot mounted while streaming. Saved replies start at their final size.
		let state = window.use_keyed_state("response-footer-motion", cx, |_, _| Tween::new(target));
		let now = Instant::now();
		let (progress, moving) = state.update(cx, |motion, _| {
			motion.target(target, now);

			(motion.sample(now), motion.moving(now))
		});

		if let Some(state) = &self.presentation {
			state.progress.set(progress);
		}

		if moving {
			ui_motion::request_frame(window, cx);
		}

		gpui::div()
			.debug_selector(|| "response-footer".into())
			.flex()
			.flex_col()
			.w_full()
			.flex_none()
			.h(gpui::px(RESPONSE_FOOTER_EXTENT * progress))
			.when(progress == 0. || (self.presentation.is_none() && moving), |row| {
				row.overflow_hidden()
			})
			.opacity(progress)
			.children(self.child)
	}
}

#[derive(IntoElement)]
pub(super) struct ResponseMetrics {
	pub key: String,
	pub spend: Option<AgentSpendDto>,
	pub duration_ms: Option<u64>,
	pub status: Option<String>,
	pub usage: Option<AgentTurnUsageDto>,
	pub timing: Option<AgentTurnTimingDto>,
}
impl RenderOnce for ResponseMetrics {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let parent = window.window_handle();
		let revision = ui_motion::anchor_scroll_revision(parent, cx);
		let state = window.use_keyed_state(
			SharedString::from(format!("turn-details-{}", self.key)),
			cx,
			|_, _| MetricsPopover::default(),
		);
		let (open, pinned, anchor) = state.update(cx, |state, _| {
			state.observe_scroll(revision);

			(state.open, state.pinned, state.anchor)
		});
		let details = open.then(|| MetricsDetails::new(&self));
		let summary = match (self.duration_ms, self.status) {
			(None, Some(status)) => Metric::Status(status),
			(duration, _) => Metric::Duration(duration),
		};
		let hover = state.clone();
		let leave = state.clone();
		let click = state.clone();
		let measure = state.clone();
		let outside = state.clone();
		let dismiss = state.clone();
		let key = SharedString::from(format!("turn-metrics-popover-{}", self.key));

		gpui::div()
			.id(SharedString::from(format!("response-metrics-{}", self.key)))
			.debug_selector(|| "turn-metrics-hover".into())
			.role(Role::Button)
			.aria_label("Turn metrics")
			.relative()
			.cursor_pointer()
			.flex_none()
			.whitespace_nowrap()
			.h(gpui::px(RESPONSE_FOOTER_HEIGHT))
			.flex()
			.items_center()
			.gap(gpui::px(6.))
			.text_size(typography::text_size(CAPTION_SIZE))
			.text_color(ui_theme::metric_ink())
			.child(summary.element())
			.child(Metric::Input(self.usage.as_ref().map(|u| u.input_tokens)).element())
			.child(Metric::Output(self.usage.as_ref().map(|u| u.output_tokens)).element())
			.child(Metric::Spend(self.spend.clone()).element())
			.hover(|d| d.text_color(ui_theme::rgb(TEXT)))
			.active(|d| d.text_color(ui_theme::rgb(TEXT).opacity(0.8)))
			// Only deliberate pointer movement starts a dwell. A scroll can move this
			// trigger under a stationary pointer without requesting a preview.
			.on_mouse_move(move |_, _, cx| hover.update(cx, |state, cx| state.hover(parent, cx)))
			.on_hover(move |inside, _, cx| {
				if !inside {
					leave.update(cx, |state, _| state.hover_intent.cancel());
				}
			})
			.on_click(move |_, _, cx| {
				cx.stop_propagation();

				click.update(cx, |state, cx| {
					let pinned = state.pinned;

					state.set_open(!pinned, !pinned, cx);
				});
			})
			.child(
				gpui::canvas(
					move |bounds, _, cx| {
						measure.update(cx, |state, _| state.measure_anchor(bounds))
					},
					|_, _, _, _| {},
				)
				.absolute()
				.inset_0(),
			)
			.child(
				gpui::deferred(
					gpui::anchored()
						.anchor(Anchor::BottomLeft)
						.position(anchor.origin)
						.offset(gpui::point(gpui::px(0.), gpui::px(-POPOVER_GAP)))
						.snap_to_window_with_margin(gpui::px(8.))
						.child(
							gpui::div().w(gpui::px(260.)).child(
								ui_motion::popover_lazy(key, open, move |_, _| {
									let Some(details) = &details else {
										return gpui::div().into_any_element();
									};
									let outside = outside.clone();

									details_panel(details)
										.on_mouse_down_out(move |event, _, cx| {
											outside.update(cx, |state, cx| {
												if !state.anchor.contains(&event.position) {
													state.set_open(false, false, cx);
												}
											})
										})
										.into_any_element()
								})
								.hover_preview(260., !pinned)
								.when(open && !pinned, |popover| {
									let scroll_dismiss = state.downgrade();

									popover.dismiss_on_anchor_scroll(move |cx| {
										scroll_dismiss
											.upgrade()
											.is_none_or(|state| !state.read(cx).pinned)
									})
								})
								.trigger(Rc::new(Cell::new(Some(anchor))))
								.on_dismiss(move |cx| {
									dismiss
										.update(cx, |state, cx| state.set_open(false, false, cx));
								}),
							),
						),
				)
				.with_priority(4),
			)
	}
}

struct MetricsDetails {
	key: String,
	spend: Option<AgentSpendDto>,
	duration: Option<String>,
	input: Option<u64>,
	output: Option<u64>,
	calls: Option<u64>,
	tokens: Vec<(&'static str, String)>,
	activity: Vec<(&'static str, String)>,
}
impl MetricsDetails {
	fn new(metrics: &ResponseMetrics) -> Self {
		Self {
			key: metrics.key.clone(),
			spend: metrics.spend.clone(),
			duration: metrics.duration_ms.map(conversation_metric::duration_label),
			input: metrics.usage.as_ref().map(|usage| usage.input_tokens),
			output: metrics.usage.as_ref().map(|usage| usage.output_tokens),
			calls: metrics
				.usage
				.as_ref()
				.and_then(|usage| usage.details.as_ref())
				.and_then(|details| details.responses)
				.filter(|count| *count > 0),
			tokens: metrics.usage.as_ref().map(usage_rows).unwrap_or_default(),
			activity: metrics.timing.as_ref().map(timing_rows).unwrap_or_default(),
		}
	}
}
#[derive(Default)]
struct MetricsPopover {
	open: bool,
	pinned: bool,
	hover_intent: HoverIntent<()>,
	anchor: Bounds<Pixels>,
	scroll_revision: u64,
}
impl MetricsPopover {
	fn observe_scroll(&mut self, revision: u64) {
		if self.scroll_revision != revision {
			self.scroll_revision = revision;

			if !self.pinned {
				self.hover_intent.cancel();

				self.open = false;
			}
		}
	}

	fn measure_anchor(&mut self, bounds: Bounds<Pixels>) {
		if self.anchor != bounds {
			self.anchor = bounds;

			if !self.open {
				self.hover_intent.cancel();
			}
		}
	}

	fn set_open(&mut self, open: bool, pinned: bool, cx: &mut Context<Self>) {
		if self.open != open || self.pinned != pinned {
			ui_motion::begin_interaction();
		}

		self.hover_intent.cancel();

		self.open = open;
		self.pinned = pinned;

		cx.notify();
	}

	fn hover(&mut self, parent: AnyWindowHandle, cx: &mut Context<Self>) {
		if self.open {
			return;
		}

		let anchor = self.anchor;
		let revision = ui_motion::anchor_scroll_revision(parent, cx);

		self.hover_intent.update((), true, None, cx, move |state, next, cx| {
			if state.anchor != anchor || ui_motion::anchor_scroll_revision(parent, cx) != revision {
				state.hover_intent.cancel();

				return;
			}

			state.hover_intent.settled();

			state.open = next.is_some();

			cx.notify();
		});
	}
}

pub(super) fn footer(
	entry: &AgentHistoryEntryDto,
	identity: &str,
	metrics: Option<AnyElement>,
	action: Option<AnyElement>,
) -> AnyElement {
	let text = markdown::response_text(&entry.text);
	let text = if entry.weather.is_empty() {
		text
	} else {
		format!(
			"{}\n\n{}",
			text,
			entry.weather.iter().map(|f| f.markdown()).collect::<Vec<_>>().join("\n\n")
		)
	};

	actions_footer(
		identity,
		metrics.unwrap_or_else(|| agent_surface::reply_metrics(entry).into_any_element()),
		(entry.kind == "assistant").then_some(("Copy response", text)),
		action,
	)
}

pub(super) fn actions_footer(
	identity: &str,
	metrics: AnyElement,
	copy: Option<(&'static str, String)>,
	action: Option<AnyElement>,
) -> AnyElement {
	gpui::div()
		.mt(gpui::px(METADATA_GAP))
		.flex()
		.items_center()
		.gap(gpui::px(ACTION_GROUP_GAP))
		.child(metrics)
		.when(copy.is_some() || action.is_some(), |row| {
			row.child(
				ui_theme::inline_action_group()
					.children(copy.map(|(label, text)| {
						markdown::copy_button(&format!("copy-response-{identity}"), label, text)
					}))
					.children(action),
			)
		})
		.into_any_element()
}

fn row(label: &'static str, value: impl Into<SharedString>) -> Div {
	gpui::div()
		.h(gpui::px(20.))
		.flex()
		.items_center()
		.justify_between()
		.gap(gpui::px(12.))
		.whitespace_nowrap()
		.child(gpui::div().text_color(ui_theme::rgb(BODY)).child(label))
		.child(
			gpui::div()
				.debug_selector(move || format!("turn-metric-value-{label}"))
				.flex_none()
				.font_features(ui_theme::tabular_figures())
				.text_color(ui_theme::rgb(TEXT))
				.child(value.into()),
		)
}

fn exact_tokens(value: u64) -> String {
	format!("{} tok", super::grouped_count(value))
}

fn details_section(title: &'static str, rows: &[(&'static str, String)]) -> Div {
	gpui::div()
		.flex()
		.flex_col()
		.gap(gpui::px(4.))
		.child(
			gpui::div()
				.text_size(typography::text_size(11.))
				.line_height(typography::text_size(14.))
				.text_color(ui_theme::rgb(TEXT_MUTED))
				.child(title),
		)
		.child(gpui::div().flex().flex_col().children(rows.iter().map(|(k, v)| row(k, v.clone()))))
}

fn usage_rows(usage: &AgentTurnUsageDto) -> Vec<(&'static str, String)> {
	let Some(details) = usage.details.as_ref() else { return Vec::new() };
	let tokens = |value| format!("{} tok", agent_surface::compact_tokens(value));
	let part = |value, total: Option<u64>| {
		let value_label = tokens(value);

		match total.filter(|total| *total > 0) {
			Some(total) => format!("{value_label} ({:.0}%)", value as f64 / total as f64 * 100.),
			None => value_label,
		}
	};

	[
		(
			"Cached input",
			details
				.cached_input
				.filter(|value| *value > 0)
				.map(|value| part(value, details.last_input)),
		),
		(
			"Reasoning output",
			details
				.reasoning_output
				.filter(|value| *value > 0)
				.map(|value| part(value, details.last_output)),
		),
	]
	.into_iter()
	.filter_map(|(label, value)| value.map(|value| (label, value)))
	.collect()
}

fn timing_rows(timing: &AgentTurnTimingDto) -> Vec<(&'static str, String)> {
	[
		("Output activity", timing.model_output_ms),
		("Tools", timing.tool_activity_ms),
		("Compaction", timing.compaction_ms),
		("Review", timing.auto_review_ms),
		("Waiting for you", timing.user_request_ms),
	]
	.into_iter()
	.filter_map(|(label, value)| {
		value.filter(|ms| *ms > 0).map(|ms| {
			(
				label,
				if ms < 1_000 {
					format!("{ms}ms")
				} else {
					conversation_metric::duration_label(ms)
				},
			)
		})
	})
	.collect()
}

fn details_panel(details: &MetricsDetails) -> Stateful<Div> {
	// Render one surface for both hover previews and immediate click inspection.
	gpui::div()
		.id(SharedString::from(format!("response-detail-panel-{}", details.key)))
		.debug_selector(|| "native-turn-usage".into())
		.role(Role::Group)
		.aria_label("Turn metrics details")
		.cursor_default()
		.occlude()
		.on_click(|_, _, cx| cx.stop_propagation())
		.w_full()
		.whitespace_normal()
		.p(gpui::px(12.))
		.text_color(ui_theme::rgb(TEXT))
		.text_size(typography::text_size(12.))
		.line_height(typography::text_size(18.))
		.flex()
		.flex_col()
		.gap(gpui::px(10.))
		.child(
			gpui::div()
				.flex()
				.flex_col()
				.child(row("Time", details.duration.clone().unwrap_or_else(|| "—".into())))
				.child(row("Input", details.input.map(exact_tokens).unwrap_or_else(|| "—".into())))
				.child(row(
					"Output",
					details.output.map(exact_tokens).unwrap_or_else(|| "—".into()),
				))
				.child(row(
					"Spend",
					details
						.spend
						.as_ref()
						.map(super::conversation_metric::spend_label)
						.unwrap_or_else(|| "—".into()),
				))
				.children(details.calls.map(|count| row("Model calls", count.to_string()))),
		)
		.when(details.input.is_none() || details.output.is_none(), |panel| {
			panel.child(
				gpui::div()
					.text_color(ui_theme::rgb(TEXT_MUTED))
					.child("Token usage has not been reported for this record."),
			)
		})
		.children(
			details
				.spend
				.as_ref()
				.filter(|spend| {
					let explanation = spend.explanation.trim();

					!explanation.is_empty() && explanation != LEGACY_API_PRICE_EXPLANATION
				})
				.map(|spend| {
					gpui::div()
						.text_color(ui_theme::rgb(TEXT_MUTED))
						.child(spend.explanation.clone())
				}),
		)
		.when(details.spend.as_ref().is_some_and(|spend| spend.partial), |panel| {
			panel.child(gpui::div().text_color(ui_theme::rgb(TEXT_MUTED)).child(
				"Some requests could not be priced. The plus sign marks a partial estimate.",
			))
		})
		.when(!details.tokens.is_empty(), |panel| {
			panel.child(details_section("Last model call", &details.tokens))
		})
		.when(!details.activity.is_empty(), |panel| {
			panel.child(
				details_section("Activity (may overlap)", &details.activity)
					.debug_selector(|| "observed-timing-details".into()),
			)
		})
}

#[cfg(test)]
mod tests {
	use gpui::{ParentElement as _, Styled as _};

	use crate::{
		shell::agent_surface::response_metrics::{self, AgentTurnTimingDto, AgentTurnUsageDto},
		ui_motion,
	};

	struct HoverFixture {
		top: gpui::Pixels,
	}
	impl gpui::Render for HoverFixture {
		fn render(
			&mut self,
			_: &mut gpui::Window,
			_: &mut gpui::Context<Self>,
		) -> impl gpui::IntoElement {
			gpui::div().size_full().relative().child(
				gpui::div().absolute().left(gpui::px(50.)).top(self.top).child(
					super::ResponseMetrics {
						key: "scroll-hover".into(),
						spend: None,
						duration_ms: Some(100),
						status: None,
						usage: None,
						timing: None,
					},
				),
			)
		}
	}

	#[gpui::test]
	fn metrics_scroll_dismisses_hover_and_preserves_a_pinned_preview(
		cx: &mut gpui::TestAppContext,
	) {
		let (view, visual) = cx.add_window_view(|_, _| HoverFixture { top: gpui::px(100.) });
		let hover = |visual: &mut gpui::VisualTestContext| {
			visual.update(crate::ui_frame::draw_frame);

			let trigger = visual.debug_bounds("turn-metrics-hover").unwrap();

			visual.simulate_mouse_move(trigger.center(), None, Default::default());
			visual.run_until_parked();
		};
		let settle = |visual: &mut gpui::VisualTestContext| {
			visual.executor().advance_clock(crate::ui_motion::HOVER_OPEN_DELAY);
			visual.run_until_parked();
			visual.update(crate::ui_frame::draw_frame);
		};
		let wheel = |visual: &mut gpui::VisualTestContext| {
			visual.update(|window, cx| {
				ui_motion::dismiss_anchored_hover_previews(window.window_handle(), cx);
			});
			visual.update(crate::ui_frame::draw_frame);
		};

		hover(visual);

		view.update(visual, |view, cx| {
			view.top += gpui::px(5.);

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_frame);

		settle(visual);

		assert!(visual.debug_bounds("native-turn-usage").is_none(), "moving anchor cancels dwell");

		hover(visual);
		wheel(visual);
		settle(visual);

		assert!(visual.debug_bounds("native-turn-usage").is_none(), "wheel cancels pending dwell");

		hover(visual);
		settle(visual);

		assert!(
			visual.debug_bounds("native-turn-usage").is_some(),
			"hover works again after scroll"
		);

		wheel(visual);

		assert!(
			visual.debug_bounds("native-turn-usage").is_none(),
			"wheel dismisses transient hover"
		);

		let trigger = visual.debug_bounds("turn-metrics-hover").unwrap();

		visual.simulate_click(trigger.center(), Default::default());
		visual.update(crate::ui_frame::draw_frame);

		wheel(visual);

		assert!(visual.debug_bounds("native-turn-usage").is_some(), "click pin survives the wheel");
	}

	#[test]
	fn details_omit_unobserved_and_zero_duration_activity() {
		let rows = response_metrics::timing_rows(&AgentTurnTimingDto {
			model_output_ms: Some(1_500),
			tool_activity_ms: Some(0),
			auto_review_ms: Some(42),
			..Default::default()
		});

		assert_eq!(rows, vec![("Output activity", "1.5s".into()), ("Review", "42ms".into())]);
		assert!(response_metrics::timing_rows(&Default::default()).is_empty());
	}

	#[test]
	fn cache_and_reasoning_shares_use_the_last_call_instead_of_the_turn_total() {
		let mut usage = AgentTurnUsageDto {
			input_tokens: 800,
			output_tokens: 400,
			details: Some(decodex_protocol::AgentUsageDetailsDto {
				last_input: Some(100),
				cached_input: Some(80),
				last_output: Some(40),
				reasoning_output: Some(10),
				thread_total: Some(99_000),
				context_capacity: Some(1_000_000),
				..Default::default()
			}),
		};

		assert_eq!(
			response_metrics::usage_rows(&usage),
			vec![
				("Cached input", "80 tok (80%)".into()),
				("Reasoning output", "10 tok (25%)".into()),
			]
		);

		usage.input_tokens = 100;
		usage.output_tokens = 40;

		let details = usage.details.as_mut().unwrap();

		details.cached_input = Some(0);
		details.reasoning_output = Some(0);

		assert!(
			response_metrics::usage_rows(&usage).is_empty(),
			"thread totals and context limits do not describe one turn"
		);
	}
}
