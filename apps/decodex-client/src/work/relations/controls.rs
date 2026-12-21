use super::{Mode, Presentation, Stage, camera::Target, groups};
use crate::{
	icon,
	settings::{self, ink, muted},
	workspace,
};
use nsh_core::prelude::{
	AccessibilityRole, Accessible, FontWeight, Interactive, ParentElement, Styled, View, computed,
	dynamic, px, rgb, rgba, text, view, when,
};

pub(super) fn button(label: &'static str, click: impl Fn() + 'static) -> View {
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
pub(super) fn toolbar(s: Stage) -> View {
	let width = computed(move || s.viewport.get().0);
	let option = computed(move || s.options.get().mode);
	let presentation = computed(move || s.options.get().presentation);
	let client = s.client;
	view()
		.w_full()
		.h(px(38.))
		.flex_none()
		.flex_row()
		.items_center()
		.gap(px(8.))
		.px(px(8.))
		.test_id("relations-toolbar")
		.child(when(
			move || width.get() >= 376.,
			move || {
				dynamic(move || {
					settings::segmented(
						"Graph layout",
						&Mode::ALL.map(|m| (m, m.label())),
						option.get(),
						Some(60.),
						move |mode, _| {
							s.switch_layout(mode);
						},
					)
				})
			},
		))
		.child(when(
			move || width.get() >= 654.,
			move || {
				dynamic(move || {
					settings::segmented(
						"Agent view",
						&[(Presentation::Links, "Links"), (Presentation::Together, "Together")],
						presentation.get(),
						Some(60.),
						move |mode, _| {
							s.switch_presentation(mode);
						},
					)
				})
			},
		))
		.child(when(
			move || width.get() >= 692.,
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
						super::Inspection::SubagentSpeed(_) | super::Inspection::Overview =>
							tile("link", "Add a Codex conversation", move || {
								crate::sidebar::native_browser(client)
							}),
						_ => view(),
					}
				})
			},
		))
		.child(view().flex_1())
		.child(when(
			move || width.get() >= 530.,
			move || {
				group()
					.child(tile("arrange", "Restore automatic layout", move || s.arrange()))
					.child(tile("fit", "Frame agents (minimum 5%)", move || s.fit(Target::All)))
					.child(dynamic(move || {
						tile(
							if s.options.get().legend { "eye-slash" } else { "eye" },
							"Relationship legend",
							move || s.options.update(|p| p.legend = !p.legend),
						)
					}))
					.child(super::usage::options(s))
			},
		))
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
		.child(dynamic(|| {
			if workspace::dock_expanded() {
				tile("restore", "Restore Dock", workspace::expand_dock)
			} else {
				tile("expand", "Expand Dock", workspace::expand_dock)
			}
		}))
		.child(tile("close", "Close Dock", move || workspace::toggle_dock(client)))
}
pub(super) fn legend(s: Stage) -> View {
	view()
		.absolute()
		.top(px(42.))
		.right(px(16.))
		.p(px(10.))
		.gap(px(5.))
		.rounded(px(10.))
		.bg(|| rgba(settings::palette().surface_overlay_material))
		.children(
			[
				(super::Kind::Assigned, "Owner"),
				(super::Kind::Spawned, "Spawned"),
				(super::Kind::Context, "Context"),
				(super::Kind::Message, "Message"),
				(super::Kind::Wait, "Dependency"),
				(super::Kind::Returned, "Result"),
			]
			.map(|(kind, name)| {
				view()
					.flex_row()
					.gap(px(7.))
					.items_center()
					.child(view().w(px(18.)).h(px(1.)).bg(rgb(kind.color())))
					.child(text(name).text_size(px(11.)).text_color(|| rgb(ink())))
			}),
		)
		.child(dynamic(move || {
			let key = s.picked.get().key().to_owned();
			let depth = groups::descendants(&s.picture.get().0, &key);
			if depth.len() > 1 {
				button("Frame team", move || s.fit(Target::Team(&key)))
					.w_full()
					.child(text("Frame team").text_size(px(11.)).text_color(|| rgb(ink())))
			} else {
				view()
			}
		}))
}
