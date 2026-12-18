//! Menu activity labels and values keep their natural width, including tabular digits.
#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui::{
		Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
		Styled as _, Window,
	};

	use crate::{
		shell::menubar_panel::metrics::{
			FontWeight, MenuColors, grid,
			ui_theme::{self, typography},
		},
		ui_frame,
	};

	#[test]
	fn each_metric_has_room_for_its_last_glyph_at_both_menu_insets() {
		let mut cx = gpui::TestAppContext::build_with_text_system(
			gpui::TestDispatcher::new(0),
			None,
			std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
		);

		const LABELS: [&str; 4] = ["Total tokens", "Daily peak", "Streak", "Longest task"];
		const LABEL_IDS: [&str; 4] = [
			"menu-metric-label-0",
			"menu-metric-label-1",
			"menu-metric-label-2",
			"menu-metric-label-3",
		];
		const VALUE_IDS: [&str; 4] = [
			"menu-metric-value-0",
			"menu-metric-value-1",
			"menu-metric-value-2",
			"menu-metric-value-3",
		];

		struct Fixture {
			width: Pixels,
			values: [&'static str; 4],
		}

		impl Render for Fixture {
			fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
				let data: Vec<_> = LABELS.into_iter().zip(self.values.map(str::to_owned)).collect();

				gpui::div().w(self.width).font_family(typography::text_family()).child(
					grid(&data, MenuColors::fallback()).debug_selector(|| "activity-grid".into()),
				)
			}
		}

		let normal = ["28.4M", "4.7M", "31d (best 101d)", "10h 58m"];
		let extreme = [
			"18446744073.7B",
			"18446744073.7B",
			"4294967295d (best 4294967295d)",
			"5124095576030431h",
		];
		let (fixture, w) =
			cx.add_window_view(|_, _| Fixture { width: gpui::px(256.), values: normal });

		for width in [252., 256.] {
			for values in [normal, ["—"; 4], extreme] {
				fixture.update(w, |s, cx| {
					s.width = gpui::px(width);
					s.values = values;

					cx.notify();
				});

				w.update(ui_frame::draw_current_frame);

				let grid = w.debug_bounds("activity-grid").unwrap();
				let mut spans = Vec::new();

				for (i, value) in values.iter().enumerate() {
					let name = w.debug_bounds(LABEL_IDS[i]).unwrap();
					let number = w.debug_bounds(VALUE_IDS[i]).unwrap();

					for (bounds, text, is_value) in
						[(name, LABELS[i], false), (number, *value, true)]
					{
						let shaped = w.update(|w, _| measure_metric_text(text, is_value, w));

						assert!(
							bounds.size.width + gpui::px(0.5) >= shaped,
							"{text} has {}pt for a {shaped}pt line",
							bounds.size.width
						);
						assert!(
							bounds.left() >= grid.left() && bounds.right() <= grid.right(),
							"{text} crosses the card inset at {width}pt"
						);
					}

					assert!(name.right() + gpui::px(2.) <= number.left());

					spans.push(name.union(&number));
				}
				for (i, a) in spans.iter().enumerate() {
					for b in &spans[i + 1..] {
						assert!(a.intersect(b).is_empty(), "{values:?} at {width}pt overlaps");
					}
				}

				if values == extreme {
					assert!(spans[1].top() > spans[0].bottom(), "large values use another line");
				} else {
					assert_eq!(
						spans[0].top(),
						spans[1].top(),
						"ordinary profiles keep two columns"
					);
					assert_eq!(spans[2].top(), spans[3].top());
				}
			}
		}
	}

	fn measure_metric_text(text: &str, is_value: bool, w: &mut Window) -> Pixels {
		let mut font = gpui::font(typography::text_family());

		if is_value {
			font.weight = FontWeight::MEDIUM;
			font.features = ui_theme::tabular_figures();
		}

		let run = gpui::TextRun { len: text.len(), font, ..Default::default() };

		w.text_system()
			.shape_line(
				text.into(),
				typography::text_size(if is_value { 10.4 } else { 9.8 }),
				&[run],
				None,
			)
			.width
	}
}

use gpui::Rgba;

use crate::shell::menubar_panel::{
	self, Div, FontWeight, InteractiveElement, MenuColors, ParentElement, Role,
	StatefulInteractiveElement, Styled,
	ui_theme::{self, TEXT, TEXT_MUTED},
};

pub(super) fn grid(metrics: &[(&'static str, String)], colors: MenuColors) -> Div {
	metric_grid(metrics, colors.secondary, colors.primary.opacity(0.9))
}

pub(super) fn account_grid(metrics: &[(&'static str, String)], colors: MenuColors) -> Div {
	let details = colors.detail_colors();

	metric_grid(metrics, details.rgb(TEXT_MUTED), details.rgb(TEXT))
}

fn metric_grid(metrics: &[(&'static str, String)], label_ink: Rgba, value_ink: Rgba) -> Div {
	let pair = |index: usize, name: &'static str, value: &str| {
		gpui::div()
			.id(("menu-activity-metric", index))
			.role(Role::Label)
			.aria_label(format!("{name}: {value}"))
			.flex()
			.items_center()
			.justify_between()
			.whitespace_nowrap()
			.gap(gpui::px(2.))
			.child(
				menubar_panel::label(name, 9.8)
					.text_color(label_ink)
					.flex_none()
					.debug_selector(move || format!("menu-metric-label-{index}")),
			)
			.child(
				menubar_panel::label(value.to_owned(), 10.4)
					.flex_none()
					.debug_selector(move || format!("menu-metric-value-{index}"))
					.font_weight(FontWeight::MEDIUM)
					.font_features(ui_theme::tabular_figures())
					.text_color(value_ink),
			)
	};
	let mut grid = gpui::div()
		.w_full()
		.flex()
		.flex_wrap()
		.justify_between()
		.gap_x(gpui::px(12.))
		.gap_y(gpui::px(4.));

	for offset in 0..metrics.len().min(2) {
		let cells = metrics
			.iter()
			.enumerate()
			.skip(offset)
			.step_by(2)
			.map(|(i, (name, value))| pair(i, name, value));

		grid = grid.child(menubar_panel::column().flex_none().gap(gpui::px(4.)).children(cells));
	}

	grid
}
