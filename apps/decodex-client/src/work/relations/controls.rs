use nsh_core::prelude::{
	self, FontWeight, Interactive as _, IntoElement, Painter, ParentElement as _, PointerEvents,
	Signal, Styled as _, Text, View,
};

use crate::{
	motion,
	settings::{self},
	sidebar,
	work::{
		muted,
		relations::{
			Inspection, Kind, MIN_DISTRIBUTION_HEIGHT, Mode, Presentation, Stage,
			camera::Target,
			card::{MAX_ZOOM, MIN_ZOOM},
			usage,
		},
	},
	workspace,
};

pub(in crate::work) fn dock_button(label: &'static str, click: impl Fn() + 'static) -> View {
	workspace::toolbar_button(label, || false).on_press(click)
}

pub(super) fn layout(s: Stage) -> impl IntoElement {
	let current = prelude::computed(move || s.options.get().mode);

	prelude::dynamic(move || {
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

pub(super) fn presentation(s: Stage) -> impl IntoElement {
	let current = prelude::computed(move || s.options.get().presentation);

	prelude::dynamic(move || {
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
	let width = prelude::computed(move || s.viewport.get().0);
	// Keep the layout chooser in reach. Secondary display options live together.
	let show_layout = prelude::computed(move || width.get() >= 300. + settings::control_size(180.));
	let client = s.client;

	prelude::view()
		.w_full()
		.h(prelude::px(38.))
		.flex_none()
		.flex_row()
		.items_center()
		.gap(prelude::px(6.))
		.px(prelude::px(8.))
		.test_id("relations-toolbar")
		.child(prelude::when(show_layout, move || layout(s)))
		.child(prelude::when(
			move || width.get() >= 338. + settings::control_size(180.),
			move || {
				prelude::dynamic(move || {
					let picked = s.picked.get();

					match picked {
						Inspection::Actor { work, native: None, .. }
							if client.snapshot.with(|data| {
								data.as_ref()
									.is_some_and(|snapshot| sidebar::can_adopt(snapshot, &work))
							}) =>
							tile("link", "Assign a Codex chat to this agent…", move || {
								sidebar::adopt(client, work.clone())
							}),
						Inspection::SubagentSpeed(_)
						| Inspection::Overview
						| Inspection::Collaboration => tile("link", "Add a Codex conversation", move || {
							sidebar::native_browser(client)
						}),
						_ => prelude::view(),
					}
				})
			},
		))
		.child(prelude::view().flex_1())
		.child(
			group()
				.child(tile("arrange", "Restore automatic layout", move || s.arrange()))
				.child(tile("fit", "Frame agents (minimum 5%)", move || s.fit(Target::All)))
				.child(prelude::dynamic(move || {
					tile(
						if s.options.get().legend { "eye-slash" } else { "eye" },
						if s.options.get().legend { "Hide legend" } else { "Show legend" },
						move || s.options.update(|p| p.legend = !p.legend),
					)
				}))
				.child(usage::options(s, show_layout)),
		)
		.child(
			group()
				.child(
					dock_button("Zoom out (minimum 5%)", move || {
						s.zoom(s.camera.get_untracked().zoom - 0.05, None)
					})
					.disabled(move || s.camera.get().zoom <= MIN_ZOOM)
					.disabled_style(|v| v.opacity(0.4))
					.child(
						prelude::text("−")
							.text_size(prelude::px(12.))
							.text_color(|| prelude::rgb(settings::ink())),
					),
				)
				.child(
					dock_button("Reset zoom to 100%", move || s.zoom(1., None))
						.w(prelude::px(48.))
						.child(
							prelude::text(move || format!("{:.0}%", s.camera.get().zoom * 100.))
								.text_size(prelude::px(11.5))
								.font_weight(FontWeight::MEDIUM)
								.text_color(|| prelude::rgb(settings::ink())),
						),
				)
				.child(
					dock_button("Zoom in (maximum 100%)", move || {
						s.zoom(s.camera.get_untracked().zoom + 0.05, None)
					})
					.disabled(move || s.camera.get().zoom >= MAX_ZOOM)
					.disabled_style(|v| v.opacity(0.4))
					.child(
						prelude::text("+")
							.text_size(prelude::px(12.))
							.text_color(|| prelude::rgb(settings::ink())),
					),
				),
		)
		.child(prelude::dynamic(|| {
			if workspace::dock_expanded() {
				tile("restore", "Restore Dock", workspace::expand_dock)
			} else {
				tile("expand", "Expand Dock", workspace::expand_dock)
			}
		}))
		.child(tile("close", "Close Dock", move || workspace::toggle_dock(client)))
}

pub(super) fn legend(stage: Stage, height: Signal<f32>) -> View {
	let compact = prelude::computed(move || height.get() < 400.);
	let short = prelude::computed(move || height.get() < MIN_DISTRIBUTION_HEIGHT);
	let open = prelude::computed(move || stage.options.get().legend);

	prelude::view()
		.flex_none()
		.w_full()
		.px(prelude::px(12.))
		.pointer_events(PointerEvents::None)
		.child(motion::disclosure(open, None, move || {
			prelude::view()
				.w_full()
				.min_w_0()
				.flex_none()
				.items_end()
				.style_when(compact, |s| s.flex_row().flex_wrap().justify_end().items_center())
				.pb(prelude::px(8.))
				.gap_x(prelude::px(12.))
				.gap_y(prelude::px(5.))
				.style_when(short, |s| s.gap_y(prelude::px(2.)).pb(prelude::px(2.)))
				.child(legend_links())
				.child(prelude::dynamic(legend_lights))
		}))
}

fn tile(name: &'static str, label: &'static str, click: impl Fn() + 'static) -> View {
	dock_button(label, click).child(prelude::dynamic(move || crate::icon(name, 14., muted)))
}

fn group() -> View {
	prelude::view()
		.flex_row()
		.items_center()
		.flex_none()
		.p(prelude::px(2.))
		.rounded(prelude::px(9.))
		.bg(|| prelude::rgba(if crate::dark() { 0xffffff08 } else { 0x26193008 }))
}

fn legend_text(name: &'static str) -> Text {
	prelude::text(name)
		.text_size(prelude::px(10.))
		.line_height(prelude::px(13.))
		.text_color(|| prelude::rgb(settings::muted()))
}

fn legend_links() -> View {
	prelude::view()
		.flex_row()
		.flex_wrap()
		.items_center()
		.justify_end()
		.gap(prelude::px(14.))
		.children(
			[
				(Kind::Assigned, "Ownership"),
				(Kind::Message, "Collaboration"),
				(Kind::Resource, "Reference"),
				(Kind::Wait, "Waiting"),
			]
			.map(|(kind, label)| {
				let line = move || {
					let mut p = Painter::new()
						.line_width(1.2)
						.stroke_color(prelude::rgb(kind.color(settings::palette())));

					if let Some((on, off)) = kind.pattern() {
						p = p.line_dash(&[prelude::px(on), prelude::px(off)]);
					}

					p.begin_path().move_to(1., 5.).line_to(21., 5.).stroke()
				};

				prelude::view()
					.flex_row()
					.flex_none()
					.items_center()
					.gap(prelude::px(5.))
					.child(prelude::canvas(line).w(prelude::px(22.)).h(prelude::px(10.)))
					.child(legend_text(label))
			}),
		)
}

fn legend_lights() -> View {
	let palette = settings::palette();

	prelude::view()
		.flex_row()
		.flex_wrap()
		.items_center()
		.justify_end()
		.gap(prelude::px(12.))
		.children(
			[
				(palette.blue, "Active"),
				(palette.status_success, "Complete"),
				(palette.status_warning, "Waiting"),
				(palette.status_error, "Error"),
				(palette.text_muted, "Inactive / unknown"),
			]
			.map(|(color, label)| {
				prelude::view()
					.flex_row()
					.flex_none()
					.items_center()
					.gap(prelude::px(5.))
					.child(
						prelude::view()
							.size(prelude::px(5.))
							.rounded_full()
							.bg(prelude::rgb(color)),
					)
					.child(legend_text(label))
			}),
		)
}
