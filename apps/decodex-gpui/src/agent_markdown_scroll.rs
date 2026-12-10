//! Horizontal scroll controls for Markdown that exceeds its available width.
use std::cell::Cell;

use gpui::{
	App, Bounds, DispatchPhase, Entity, EntityId, HitboxBehavior, IntoElement, KeyDownEvent,
	MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, RenderOnce, ScrollHandle,
	SharedString, Window,
	prelude::{
		InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
	},
	px,
};

use crate::ui_theme::{self, TEXT_MUTED};

pub(super) const OVERFLOW_THRESHOLD: Pixels = px(0.5);

pub(super) fn horizontal_scrollbar(
	id: String,
	scroll: ScrollHandle,
	inset: Pixels,
	label: &'static str,
	owner: EntityId,
) -> impl IntoElement {
	HorizontalScrollbar { id: id.into(), scroll, inset, label, owner }
}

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
			.role(gpui::Role::ScrollBar)
			.aria_label(label)
			.aria_orientation(gpui::Orientation::Horizontal)
			.tab_index(0)
			.absolute()
			.left(inset)
			.right(inset)
			.bottom(px(1.))
			.h(px(6.))
			.cursor_pointer()
			.focus_visible(|bar| bar.bg(ui_theme::rgb(TEXT_MUTED).opacity(0.16)))
			.on_key_down(move |event: &KeyDownEvent, _, cx| {
				let maximum = keys.max_offset().x;
				let current = keys.offset().x;
				let next = match event.keystroke.key.as_str() {
					"left" => current + px(40.),
					"right" => current - px(40.),
					"home" => px(0.),
					"end" => -maximum,
					_ => return,
				};
				keys.set_offset(gpui::point(next.clamp(-maximum, px(0.)), px(0.)));
				cx.notify(owner);
				cx.stop_propagation();
			})
			.child(thumb(scroll, grab, owner))
	}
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
			if maximum <= OVERFLOW_THRESHOLD || viewport <= px(0.) || bounds.size.width <= px(0.) {
				return None;
			}
			let width = (bounds.size.width * (viewport / (viewport + maximum)))
				.clamp(px(20.).min(bounds.size.width), bounds.size.width);
			let travel = bounds.size.width - width;
			let left = bounds.left() + travel * (-scroll.offset().x / maximum);
			let thumb = Bounds::new(
				gpui::point(left, bounds.center().y - px(1.)),
				gpui::size(width, px(2.)),
			);
			Some((scroll, thumb, travel, window.insert_hitbox(bounds, HitboxBehavior::Normal)))
		},
		move |bounds, layout, window, _| {
			let Some((scroll, thumb, travel, hitbox)) = layout else { return };
			window.paint_quad(
				gpui::fill(thumb, ui_theme::rgb(TEXT_MUTED).opacity(0.50)).corner_radii(px(1.)),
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
	if travel > px(0.) {
		let fraction = (position / travel).clamp(0., 1.);
		scroll.set_offset(gpui::point(-scroll.max_offset().x * fraction, px(0.)));
	}
}
