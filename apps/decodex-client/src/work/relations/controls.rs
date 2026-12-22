use super::{Kind, Mode, Presentation, Stage, camera::Target};
use crate::{
	icon,
	settings::{self, ink, muted},
	workspace,
};
use nsh_core::prelude::{
	AccessibilityRole, Accessible, FontWeight, Interactive, Painter, ParentElement, PointerEvents,
	Signal, Styled, View, canvas, computed, dynamic, px, rgb, rgba, text, view, when,
};

pub(in crate::work) fn button(label: &'static str, click: impl Fn() + 'static) -> View {
	view()
		.flex_none()
		.size(px(24.))
		.items_center()
		.justify_center()
		.role(AccessibilityRole::Button)
		.label(label)
		.focusable(true)
		.tooltip(view().px(px(8.)).py(px(6.)).child(text(label).text_size(px(12.))))
		.cursor_pointer()
		.rounded(px(5.))
		.transition_colors()
		.duration(|| if settings::reduced_motion() { 0. } else { 120_f32 })
		.ease_out()
		.hover(|s| s.bg(rgba(0x8897ad35)))
		.active(|s| s.bg(rgba(0x8090ab44)))
		.focus_visible(|s| s.bg(rgba(0x719bdf60)))
		.on_press(click)
}
fn tile(name: &'static str, label: &'static str, click: impl Fn() + 'static) -> View {
	button(label, click).child(dynamic(move || icon(name, 14., muted)))
}
fn group() -> View {
	view()
		.flex_row()
		.items_center()
		.flex_none()
		.p(px(2.))
		.rounded(px(9.))
		.bg(|| rgba(if crate::dark() { 0xffffff08 } else { 0x26193008 }))
}
pub(super) fn layout(s: Stage) -> impl nsh_core::prelude::IntoElement {
	let current = computed(move || s.options.get().mode);
	dynamic(move || {
		settings::segmented(
			"Graph layout",
			&Mode::ALL.map(|m| (m, m.label())),
			current.get(),
			Some(60.),
			move |mode, _| {
				s.switch_layout(mode);
				s.menu.set(false);
			},
		)
	})
}
pub(super) fn presentation(s: Stage) -> impl nsh_core::prelude::IntoElement {
	let current = computed(move || s.options.get().presentation);
	dynamic(move || {
		settings::segmented(
			"Agent view",
			&[(Presentation::Links, "Links"), (Presentation::Together, "Together")],
			current.get(),
			Some(60.),
			move |mode, _| {
				s.switch_presentation(mode);
				s.menu.set(false);
			},
		)
	})
}

pub(super) fn toolbar(s: Stage) -> View {
	let width = computed(move || s.viewport.get().0);
	// Keep Frame agents and zoom within reach. Move only the segmented
	// controls that cannot fit into the existing settings popover.
	let tabbed = computed(move || width.get() >= 296. + settings::control_size(108.));
	let wide = computed(move || width.get() >= 368. + settings::control_size(408.));
	let show_layout = computed(move || width.get() >= 320. + settings::control_size(288.));
	let client = s.client;
	view()
		.w_full()
		.h(px(38.))
		.flex_none()
		.flex_row()
		.items_center()
		.gap(move || px(if wide.get() { 8. } else { 6. }))
		.px(px(8.))
		.test_id("relations-toolbar")
		.child(
			when(tabbed, || crate::work::overview::tabs(true))
				.otherwise(crate::work::overview::compact_switch),
		)
		.child(when(show_layout, move || layout(s)))
		.child(when(wide, move || presentation(s)))
		.child(when(
			move || width.get() >= 406. + settings::control_size(408.),
			move || {
				dynamic(move || {
					let picked = s.picked.get();
					match picked {
						super::Inspection::Actor { work, native: None, .. }
							if client.snapshot.with(|data| {
								data.as_ref().is_some_and(|snapshot| {
									snapshot.agents.iter().any(|a| a.id == work)
								})
							}) =>
							tile("link", "Adopt a conversation for this Agent", move || {
								crate::sidebar::adopt(client, work.clone())
							}),
						super::Inspection::SubagentSpeed(_)
						| super::Inspection::Overview
						| super::Inspection::Collaboration => tile("link", "Add a Codex conversation", move || {
							crate::sidebar::native_browser(client)
						}),
						_ => view(),
					}
				})
			},
		))
		.child(view().flex_1())
		.child(
			group()
				.child(tile("arrange", "Restore automatic layout", move || s.arrange()))
				.child(tile("fit", "Frame agents (minimum 5%)", move || s.fit(Target::All)))
				.child(dynamic(move || {
					tile(
						if s.options.get().legend { "eye-slash" } else { "eye" },
						if s.options.get().legend { "Hide legend" } else { "Show legend" },
						move || s.options.update(|p| p.legend = !p.legend),
					)
				}))
				.child(super::usage::options(s, show_layout, wide)),
		)
		.child(
			group()
				.child(
					button("Zoom out", move || s.zoom(s.camera.get_untracked().zoom - 0.05, None))
						.child(text("−").text_size(px(12.)).text_color(|| rgb(ink()))),
				)
				.child(
					button("Reset zoom to 100%", move || s.zoom(1., None)).w(px(48.)).child(
						text(move || format!("{:.0}%", s.camera.get().zoom * 100.))
							.text_size(px(11.5))
							.font_weight(FontWeight::MEDIUM)
							.text_color(|| rgb(ink())),
					),
				)
				.child(
					button("Zoom in", move || s.zoom(s.camera.get_untracked().zoom + 0.05, None))
						.child(text("+").text_size(px(12.)).text_color(|| rgb(ink()))),
				),
		)
		.child(dock_actions(client))
}

pub(in crate::work) fn dock_actions(client: crate::Client) -> View {
	view()
		.flex_row()
		.items_center()
		.gap(px(6.))
		.flex_none()
		.child(dynamic(|| {
			if workspace::dock_expanded() {
				tile("restore", "Restore Dock", workspace::expand_dock)
			} else {
				tile("expand", "Expand Dock", workspace::expand_dock)
			}
		}))
		.child(tile("close", "Close Dock", move || workspace::toggle_dock(client)))
}
fn legend_text(name: &'static str) -> nsh_core::prelude::Text {
	text(name).text_size(px(10.)).line_height(px(13.)).text_color(|| rgb(muted()))
}

fn legend_links() -> View {
	view().flex_row().flex_wrap().items_center().justify_end().gap(px(14.)).children(
		[
			(Kind::Assigned, "Ownership"),
			(Kind::Message, "Collaboration"),
			(Kind::Resource, "Reference"),
			(Kind::Wait, "Dependency"),
		]
		.map(|(kind, label)| {
			let line = move || {
				let mut p = Painter::new().line_width(1.2).stroke_color(rgb(kind.color()));
				if let Some((on, off)) = kind.pattern() {
					p = p.line_dash(&[px(on), px(off)]);
				}
				p.begin_path().move_to(1., 5.).line_to(21., 5.).stroke()
			};
			view()
				.flex_row()
				.flex_none()
				.items_center()
				.gap(px(5.))
				.child(canvas(line).w(px(22.)).h(px(10.)))
				.child(legend_text(label))
		}),
	)
}

fn legend_lights() -> View {
	let palette = settings::palette();
	view().flex_row().flex_wrap().items_center().justify_end().gap(px(12.)).children(
		[
			(palette.blue, "Active"),
			(palette.status_success, "Complete"),
			(palette.status_warning, "Waiting"),
			(palette.status_error, "Error"),
			(palette.text_muted, "Inactive / unknown"),
		]
		.map(|(color, label)| {
			view()
				.flex_row()
				.flex_none()
				.items_center()
				.gap(px(5.))
				.child(view().size(px(5.)).rounded_full().bg(rgb(color)))
				.child(legend_text(label))
		}),
	)
}

pub(super) fn legend(stage: Stage, height: Signal<f32>) -> View {
	let compact = computed(move || height.get() < 400.);
	let short = computed(move || height.get() < super::MIN_DISTRIBUTION_HEIGHT);
	let open = computed(move || stage.options.get().legend);
	let metrics = computed(move || {
		!short.get()
			&& (!compact.get()
				|| stage.source.with(|s| {
					s.rows.iter().any(|r| r.brief.tokens.is_some() || r.brief.time().is_some())
				}))
	});
	view().flex_none().w_full().px(px(12.)).pointer_events(PointerEvents::None).child(
		crate::motion::disclosure(open, None, move || {
			view()
				.w_full()
				.min_w_0()
				.flex_none()
				.items_end()
				.style_when(compact, |s| s.flex_row().flex_wrap().justify_end().items_center())
				.pb(px(8.))
				.gap_x(px(12.))
				.gap_y(px(5.))
				.style_when(short, |s| s.gap_y(px(2.)).pb(px(2.)))
				.child(legend_links())
				.child(dynamic(legend_lights))
				.child(when(metrics, || {
					vec![
						legend_text("Bars: tokens, time, speed"),
						legend_text("Scales: tokens 2M, time 30 min, speed 100 tok/s"),
						legend_text("Display scales show neither limits nor completion"),
					]
				}))
		}),
	)
}
