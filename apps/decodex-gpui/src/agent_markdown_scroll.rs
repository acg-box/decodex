//! Horizontal scroll controls for Markdown that exceeds its available width.
use std::cell::Cell;

use gpui::{
	App, Bounds, DispatchPhase, Entity, EntityId, HitboxBehavior, IntoElement, KeyDownEvent,
	MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Orientation, Pixels, RenderOnce,
	Role, ScrollHandle, SharedString, Window,
	prelude::{
		InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
	},
};

use crate::ui_theme::{self, TEXT_MUTED};

pub(super) const OVERFLOW_THRESHOLD: Pixels = gpui::px(0.5);

#[derive(IntoElement)]
struct HorizontalScrollbar {
	id: SharedString,
	scroll: ScrollHandle,
	inset: Pixels,
	label: &'static str,
	owner: EntityId,
}
impl RenderOnce for HorizontalScrollbar {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let Self { id, scroll, inset, label, owner } = self;
		let grab = window.use_keyed_state(id.clone(), cx, |_, _| Cell::new(None));
		let keys = scroll.clone();

		gpui::div()
			.id(id.clone())
			.debug_selector(move || id.to_string())
			.role(Role::ScrollBar)
			.aria_label(label)
			.aria_orientation(Orientation::Horizontal)
			.tab_index(0)
			.absolute()
			.left(inset)
			.right(inset)
			.bottom(gpui::px(1.))
			.h(gpui::px(6.))
			.cursor_pointer()
			.focus_visible(|bar| bar.bg(ui_theme::rgb(TEXT_MUTED).opacity(0.16)))
			.on_key_down(move |event: &KeyDownEvent, _, cx| {
				let maximum = keys.max_offset().x;
				let current = keys.offset().x;
				let next = match event.keystroke.key.as_str() {
					"left" => current + gpui::px(40.),
					"right" => current - gpui::px(40.),
					"home" => gpui::px(0.),
					"end" => -maximum,
					_ => return,
				};

				keys.set_offset(gpui::point(next.clamp(-maximum, gpui::px(0.)), gpui::px(0.)));
				cx.notify(owner);
				cx.stop_propagation();
			})
			.child(thumb(scroll, grab, owner))
	}
}

pub(super) fn horizontal_scrollbar(
	id: String,
	scroll: ScrollHandle,
	inset: Pixels,
	label: &'static str,
	owner: EntityId,
) -> impl IntoElement {
	HorizontalScrollbar { id: id.into(), scroll, inset, label, owner }
}

fn thumb(
	scroll: ScrollHandle,
	grab: Entity<Cell<Option<Pixels>>>,
	owner: EntityId,
) -> impl IntoElement {
	gpui::canvas(
		move |bounds, window, _| {
			let viewport = scroll.bounds().size.width;
			let maximum = scroll.max_offset().x;

			if maximum <= OVERFLOW_THRESHOLD
				|| viewport <= gpui::px(0.)
				|| bounds.size.width <= gpui::px(0.)
			{
				return None;
			}

			let width = (bounds.size.width * (viewport / (viewport + maximum)))
				.clamp(gpui::px(20.).min(bounds.size.width), bounds.size.width);
			let travel = bounds.size.width - width;
			let left = bounds.left() + travel * (-scroll.offset().x / maximum);
			let thumb = Bounds::new(
				gpui::point(left, bounds.center().y - gpui::px(1.)),
				gpui::size(width, gpui::px(2.)),
			);

			Some((scroll, thumb, travel, window.insert_hitbox(bounds, HitboxBehavior::Normal)))
		},
		move |bounds, layout, window, _| {
			let Some((scroll, thumb, travel, hitbox)) = layout else { return };

			window.paint_quad(
				gpui::fill(thumb, ui_theme::rgb(TEXT_MUTED).opacity(0.50))
					.corner_radii(gpui::px(1.)),
			);

			let clicked = scroll.clone();
			let down = grab.clone();

			window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
				if phase == DispatchPhase::Bubble
					&& event.button == MouseButton::Left
					&& hitbox.is_hovered(window)
				{
					let position = event.position.x;
					let anchor = if (thumb.left()..=thumb.right()).contains(&position) {
						position - thumb.left()
					} else {
						thumb.size.width / 2.
					};

					down.read(cx).set(Some(anchor));

					seek(&clicked, position - bounds.left() - anchor, travel);

					cx.notify(owner);
					cx.stop_propagation();
				}
			});

			let up = grab.clone();

			window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
				if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
					up.read(cx).set(None);
				}
			});

			window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
				if phase != DispatchPhase::Capture {
					return;
				}
				if event.pressed_button != Some(MouseButton::Left) {
					grab.read(cx).set(None);

					return;
				}

				if let Some(anchor) = grab.read(cx).get() {
					seek(&scroll, event.position.x - bounds.left() - anchor, travel);

					cx.notify(owner);
					cx.stop_propagation();
				}
			});
		},
	)
	.size_full()
}

fn seek(scroll: &ScrollHandle, position: Pixels, travel: Pixels) {
	if travel > gpui::px(0.) {
		let fraction = (position / travel).clamp(0., 1.);

		scroll.set_offset(gpui::point(-scroll.max_offset().x * fraction, gpui::px(0.)));
	}
}
