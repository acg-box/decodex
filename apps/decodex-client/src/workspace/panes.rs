//! Allocate space for the conversation first. A pane floats when it cannot fit next to it.
use super::{RAIL, motion, settings};
use nsh_core::{
	Cursor,
	prelude::{
		Accessible, Interactive, KeyEvent, ParentElement, PointerEvents, PressEvent,
		ResponderEvent, Signal, Styled, TouchClaim, View, global, px, rgba, stored, view,
	},
};

const GUTTER: f32 = 8.;
const MIN_CHAT: f32 = 360.;
const MIN_SIDE: f32 = 160.;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Pane {
	Navigation,
	Collaboration,
	Dock,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Panels {
	pub left: f32,
	pub right: f32,
	pub bottom: f32,
	pub show_right: bool,
	pub show_bottom: bool,
	pub dock_expanded: bool,
	pub expanded: bool,
	pub dragging: Option<Pane>,
	pub focused: Option<Pane>,
	in_work: bool,
	parked: (bool, bool),
}

impl Default for Panels {
	fn default() -> Self {
		let saved = settings::preference("DecodexPanelDefaults", None)
			.and_then(|s| s.parse::<u32>().ok())
			.unwrap_or(240 | (240 << 16));
		let width = ((saved & 65535) as f32).clamp(MIN_SIDE, 480.);
		Self {
			left: width,
			right: width,
			bottom: ((saved >> 16) as f32).clamp(320., 640.),
			show_right: false,
			show_bottom: false,
			dock_expanded: false,
			expanded: false,
			dragging: None,
			focused: None,
			in_work: false,
			parked: (false, false),
		}
	}
}

impl Panels {
	pub(super) fn narrow(self, width: f32, has_panels: bool) -> bool {
		// Unmounting the divider during a drag loses its remaining pointer events.
		if self.dragging == Some(Pane::Navigation) {
			return false;
		}
		// A tiled window may be just too narrow for both full sidebars.
		// Use the existing rail before covering the map or composer.
		let extra = if has_panels && self.show_right { self.right + GUTTER } else { 0. };
		width < MIN_CHAT + 3. * GUTTER + self.left + extra
	}

	pub(super) fn overview_width(self, width: f32) -> f32 {
		let beside_rail = width - RAIL - 4. * GUTTER - MIN_CHAT;
		if beside_rail >= MIN_SIDE {
			self.right.min(beside_rail)
		} else {
			// A true overlay can use the preferred width.
			self.right.min(width - 2. * GUTTER)
		}
	}

	pub(super) fn right_slot(self, width: f32, expanded: bool) -> f32 {
		let left = if expanded { self.left } else { RAIL };
		let right = self.overview_width(width);
		if self.show_right && width >= left + 4. * GUTTER + MIN_CHAT + right {
			right + GUTTER
		} else {
			0.
		}
	}

	pub(super) fn duration(self) -> f32 {
		if self.dragging.is_some() { 0. } else { motion() }
	}

	fn resize(&mut self, start: f32, dx: f32, dy: f32) {
		match self.dragging {
			Some(Pane::Navigation) => self.left = (start + dx).clamp(MIN_SIDE, 480.),
			Some(Pane::Collaboration) => self.right = (start - dx).clamp(MIN_SIDE, 480.),
			Some(Pane::Dock) => self.bottom = (start + dy).clamp(120., 640.),
			None => {},
		}
	}
}

pub(super) fn focus(pane: Option<Pane>) {
	let panels = global::<Panels>();
	if panels.get_untracked().focused != pane {
		panels.update(|p| p.focused = pane);
	}
}

fn adjust(p: &mut Panels, left: bool, all: bool, delta: f32, defaults: Panels) {
	let applies = |pane| all || p.focused == Some(pane);
	let value =
		|old: f32, reset, min, max| if delta == 0. { reset } else { (old + delta).clamp(min, max) };
	if !p.expanded && left && applies(Pane::Navigation) {
		p.left = value(p.left, defaults.left, MIN_SIDE, 480.);
	}
	if !p.expanded && p.show_right && applies(Pane::Collaboration) {
		p.right = value(p.right, defaults.right, MIN_SIDE, 480.);
	}
	if !p.expanded && p.show_bottom && !p.dock_expanded && applies(Pane::Dock) {
		p.bottom = value(p.bottom, defaults.bottom, 120., 640.);
	}
}

// Restore the destination before applying an explicit navigation action. The
// surface effect can then run in either order without undoing that action.
pub(super) fn select_surface(work: bool) {
	let panels = global::<Panels>();
	if panels.with_untracked(|p| p.in_work == work) {
		return;
	}
	panels.update(|p| {
		p.in_work = work;
		std::mem::swap(&mut p.show_bottom, &mut p.parked.0);
		std::mem::swap(&mut p.show_right, &mut p.parked.1);
		p.expanded = false;
		p.dock_expanded = false;
		p.focused = None;
	});
	crate::work::reset_inspector();
}

pub(super) fn bind(client: crate::Client) {
	use nsh_core::{
		keymap::When,
		prelude::{KeyOptions, effect, on_key_with},
	};
	// Work and Chat share the dividers but remember their own open panels.
	// Opening a Work detail must never hide the editor behind a maximized Dock.
	let in_work = nsh_core::prelude::computed(move || client.surface.get() == crate::Section::Work);
	effect(move || select_surface(in_work.get()));
	let active = move || {
		matches!(client.section.get(), crate::Section::Chat | crate::Section::Work)
			&& !client.search.get()
			&& client.visible.get()
	};
	effect(move || {
		if !active() {
			return;
		}
		let options = || KeyOptions { when: When::Always, ..Default::default() };
		on_key_with(&settings::shortcut("shift+escape"), options(), move |_| {
			let state = global::<Panels>().get_untracked();
			if state.dock_expanded
				|| (!state.expanded && state.show_bottom && state.focused == Some(Pane::Dock))
			{
				super::expand_dock();
			} else {
				super::toggle_chat_expansion(client);
			}
		});
		for (binding, all, delta) in [
			("ctrl+alt+-", false, -24.),
			("ctrl+alt+=", false, 24.),
			("ctrl+alt+0", false, 0.),
			("ctrl+alt+shift+-", true, -24.),
			("ctrl+alt+shift+=", true, 24.),
			("ctrl+alt+shift+0", true, 0.),
		] {
			let mut key = options();
			key.repeat = delta != 0.;
			on_key_with(&settings::shortcut(binding), key, move |_| {
				let defaults = Panels::default();
				let left = !client.collapsed.get_untracked();
				global::<Panels>().update(|p| adjust(p, left, all, delta, defaults));
			});
		}
	});
}

pub(super) fn divider(pane: Pane, visible: Signal<f32>) -> View {
	let panels = global::<Panels>();
	let horizontal = pane == Pane::Dock;
	let initial = stored(0.);
	let resize = move |e: &ResponderEvent| {
		// The gesture delta stops at the last move. The mouse can travel
		// further before the release arrives.
		let origin = e.gesture.origin;
		panels
			.update(|p| p.resize(initial.get(), e.page.x.0 - origin.x.0, e.page.y.0 - origin.y.0));
	};
	let label = match pane {
		Pane::Navigation => "Resize sidebar",
		Pane::Collaboration => "Resize overview",
		Pane::Dock => "Resize Dock",
	};
	let v = view()
		.absolute()
		.label(label)
		.rounded(px(4.))
		.cursor(if horizontal { Cursor::RowResize } else { Cursor::ColResize })
		.items_center()
		.justify_center()
		.focusable(true)
		.on_key_down(move |event: &KeyEvent| {
			focus(Some(pane));
			let delta = match (horizontal, event.key.as_str()) {
				(false, "ArrowRight") | (true, "ArrowDown") => 16.,
				(false, "ArrowLeft") | (true, "ArrowUp") => -16.,
				_ => return,
			};
			panels.update(|p| match pane {
				Pane::Navigation => p.left = (p.left + delta).clamp(MIN_SIDE, 480.),
				Pane::Collaboration => p.right = (p.right - delta).clamp(MIN_SIDE, 480.),
				Pane::Dock => p.bottom = (p.bottom + delta).clamp(120., 640.),
			});
		})
		.transition_colors()
		.duration(motion)
		.hover(|v| v.bg(|| rgba(settings::palette().pressed_fill())))
		.focus_visible(|v| v.bg(|| rgba(settings::accent_fill(0x48))))
		.child(
			view()
				.pointer_events(PointerEvents::None)
				.w(px(if horizontal { 32. } else { 2. }))
				.h(px(if horizontal { 3. } else { 28. }))
				.rounded_full()
				.bg(rgba(0x80889824)),
		)
		.claim_touches(TouchClaim::on_start())
		.keep_touches(true)
		.on_responder_grant(move |_: &ResponderEvent| {
			initial.replace(visible.get_untracked());
			panels.update(|p| {
				p.focused = Some(pane);
				p.dragging = Some(pane);
			});
		})
		.on_responder_move(resize)
		.on_responder_release(move |e: &ResponderEvent| {
			resize(e);
			panels.update(|p| p.dragging = None);
		})
		.on_responder_terminate(move |_: &ResponderEvent| panels.update(|p| p.dragging = None))
		.on_press(move |e: &PressEvent| {
			if e.clicks == 2 {
				let defaults = Panels::default();
				panels.update(|p| match pane {
					Pane::Navigation => p.left = defaults.left,
					Pane::Collaboration => p.right = defaults.right,
					Pane::Dock => p.bottom = defaults.bottom,
				})
			}
		});
	match pane {
		Pane::Navigation => v.top(px(8.)).bottom(px(8.)).w(px(8.)).left(move || px(visible.get())),
		Pane::Collaboration =>
			v.top(px(8.)).bottom(px(8.)).w(px(8.)).right(move || px(visible.get())),
		Pane::Dock => v.left(px(0.)).right(px(0.)).bottom(px(0.)).h(px(8.)),
	}
}

pub(super) fn extent(target: impl Fn() -> f32 + 'static) -> Signal<f32> {
	crate::motion::panel(target, || global::<Panels>().get().duration())
}

// A resize can consume more room than a closing panel can release in one frame.
pub(super) fn reserved(width: f32, left: f32, right: f32) -> (f32, f32) {
	let available = (width - MIN_CHAT).max(2. * GUTTER);
	let left = left.min(available - GUTTER);
	(left, right.min(available - left))
}

pub(super) fn dock_height(window: f32, requested: f32, composer: f32) -> f32 {
	let available = (window - 44. - GUTTER).max(0.);
	let minimum = (composer + 36. + 160.).max(240.);
	requested.clamp(120., 640.).min((available - minimum).max(38.)).min(available)
}

// Keep the reading column centered in the window until a pane reaches its inset.
// An overlay only clips the canvas and never displaces the conversation.
pub(super) fn column_inset(width: f32, left: f32, right: f32) -> f32 {
	let slack = (width - left - right - 880. - 2. * 16.).max(0.);
	(left - right).clamp(-slack, slack)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn opening_all_pending_from_chat_survives_the_surface_change_without_moving_the_dock() {
		crate::client::tests::run(|_| {
			let panels = global::<Panels>();
			panels.update(|p| {
				p.show_bottom = true;
				p.dock_expanded = true;
			});
			super::super::reveal_pending(true, 1200.);
			select_surface(true);
			let work = panels.get();
			assert!(!work.show_right && !work.show_bottom && !work.dock_expanded);
			select_surface(false);
			let chat = panels.get();
			assert!(!chat.show_right && chat.show_bottom && !chat.dock_expanded);
			select_surface(true);
			assert!(!panels.get().show_right);
			panels.update(|p| p.show_right = true);
			super::super::reveal_pending(true, 1200.);
			assert!(panels.get().show_right);
			super::super::reveal_pending(true, 460.);
			assert!(!panels.get().show_right);
			super::super::reveal_pending(false, 1200.);
			assert!(panels.get().show_right && panels.get().show_bottom);
		});
	}

	#[test]
	fn resizing_preserves_the_editor_and_the_reading_area() {
		assert_eq!(reserved(480., 256., 256.), (112., 8.));
		assert_eq!(reserved(760., 256., 256.), (256., 144.));
		assert_eq!(dock_height(1050., 320., 108.), 320.);
		assert_eq!(dock_height(600., 320., 108.), 244.);
		assert_eq!(dock_height(360., 320., 180.), 38.);
	}
	#[test]
	fn conversation_and_input_share_the_window_center_until_a_pane_intersects() {
		assert_eq!(column_inset(1280., 56., 8.), 48.);
		assert_eq!(column_inset(1280., 256., 8.), 104.);
		assert_eq!(column_inset(1280., 56., 256.), -56.);
		assert_eq!(column_inset(854., 56., 8.), 0.);
		assert_eq!(column_inset(1920., 256., 8.), 248.);
	}
	#[test]
	fn the_overview_uses_the_rail_before_covering_work_in_a_tiled_window() {
		let p = Panels { show_right: true, ..Default::default() };
		assert!(p.narrow(623., false));
		assert!(!p.narrow(624., false));
		assert!(!Panels::default().narrow(854., true));
		assert!(!p.narrow(854., false));
		assert!(p.narrow(854., true));
		assert_eq!(p.right_slot(854., false), 248.);
		assert!(p.narrow(871., true));
		assert!(!p.narrow(872., true));
		assert_eq!(p.right_slot(872., true), 248.);
		assert_eq!(p.right_slot(672., false), 248.);
		assert_eq!(p.overview_width(640.), 208.);
		assert_eq!(p.right_slot(640., false), 216.);
		assert_eq!(p.right_slot(592., false), 168.);
		assert_eq!(p.right_slot(591., false), 0.);
		assert_eq!(p.overview_width(591.), 240.);
		assert_eq!(p.overview_width(1280.), 240.);
	}

	#[test]
	fn opening_an_inspector_does_not_carry_a_sidebar_hover_onto_the_rail() {
		use crate::workspace::{NarrowPreview, bind_preview, examine_graph};
		use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};
		struct Tiled;
		impl Component for Tiled {
			type Event = NoEvent;
			type Props = ();

			fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
				let client = crate::Client::new();
				client.collapsed.set(false);
				let panels = global::<Panels>();
				let docked = computed(move || !panels.get().narrow(854., true));
				let hovering = signal(false);
				let preview = signal(false);
				bind_preview(client, preview, hovering, docked, computed(|| false));
				view()
					.label("Inspect")
					.role(AccessibilityRole::Button)
					.on_press(move |_: &PressEvent| {
						hovering.set(true);
						examine_graph();
					})
					.child(text(move || {
						if docked.get() {
							"Docked"
						} else if hovering.get()
							|| preview.get()
							|| global::<NarrowPreview>().get().0
						{
							"Overlay"
						} else {
							"Rail"
						}
					}))
			}
		}
		let mut core = Core::new(ApproxTextEngine, size(px(854.), px(680.)));
		core.mount_root(&Root::new::<Tiled>(|| ()));
		let first = core.commit().expect("docked navigation");
		let id = first
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some("Inspect") =>
					Some(*id),
				_ => None,
			})
			.expect("inspect");
		assert!(core.component_event(id, EventKind::Press, &EventPayload::None));
		let inspected = core.commit().expect("open right pane");
		assert!(
			inspected
				.items
				.iter()
				.any(|item| matches!(item, MountItem::Text { text,.. } if text.text == "Rail"))
		);
	}

	#[test]
	fn resizing_reserves_the_whole_overview_while_it_can_fit_beside_the_rail() {
		for (left, right) in [(160., 160.), (240., 240.), (480., 480.), (280., 340.)] {
			let p = Panels { show_right: true, left, right, ..Default::default() };
			for w in 480..=1440 {
				let w = w as f32;
				let expanded = !p.narrow(w, true);
				let nav = if expanded { p.left } else { RAIL };
				let slot = p.right_slot(w, expanded);
				if w >= RAIL + MIN_CHAT + MIN_SIDE + 4. * GUTTER {
					assert_eq!(slot, p.overview_width(w) + GUTTER);
				} else {
					assert_eq!(slot, 0.);
				}
				assert!(w - nav - slot - 3. * GUTTER >= MIN_CHAT);
			}
		}
	}
	#[test]
	fn pane_drags_keep_the_handle_until_release_and_use_the_release_position() {
		use nsh_core::{
			ApproxTextEngine, Core, MountItem, PointerType, ROOT_ID, TouchEvent, TouchPhase,
			TouchPoint, element::Root, prelude::*,
		};
		struct Layout;
		impl Component for Layout {
			type Event = NoEvent;
			type Props = ();

			fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
				let panels = global::<Panels>();
				panels.update(|p| p.show_right = true);
				view()
					.child(divider(Pane::Dock, signal(320.)))
					.child(when(
						move || !panels.get().narrow(900., true),
						|| divider(Pane::Navigation, signal(240.)),
					))
					.child(text(move || {
						let p = panels.get();
						format!("{} {} {:?} {}", p.bottom, p.left, p.dragging, p.narrow(900., true))
					}))
			}
		}
		let mut core = Core::new(ApproxTextEngine, size(px(900.), px(650.)));
		core.mount_root(&Root::new::<Layout>(|| ()));
		let batch = core.commit().expect("mounted dividers");
		let find = |name: &str| {
			batch
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::ViewProps { id, props, .. }
						if props.accessibility.label.as_deref() == Some(name) =>
						Some(*id),
					_ => None,
				})
				.expect("divider")
		};
		let dock = find("Resize Dock");
		let left = find("Resize sidebar");
		for (target, phase, dt, dx, dy, expected) in [
			(dock, TouchPhase::Start, 0., 0., 0., "320 240 Some(Dock) false"),
			(dock, TouchPhase::Move, 15., 0., -27., "293 240 Some(Dock) false"),
			(dock, TouchPhase::Move, 30., 0., -60., "260 240 Some(Dock) false"),
			(dock, TouchPhase::End, 45., 0., -70., "250 240 None false"),
			(left, TouchPhase::Start, 60., 0., 0., "250 240 Some(Navigation) false"),
			(left, TouchPhase::Move, 75., 35., 0., "250 275 Some(Navigation) false"),
			(left, TouchPhase::Move, 90., 70., 0., "250 310 Some(Navigation) false"),
			(left, TouchPhase::End, 105., 81., 0., "250 321 None true"),
		] {
			let touch = TouchEvent {
				phase,
				timestamp: dt,
				modifiers: Default::default(),
				activated: None,
				points: vec![TouchPoint {
					id: 1,
					target,
					path: if phase == TouchPhase::Start { vec![target] } else { vec![] },
					page: point(px(244. + dx), px(356. + dy)),
					location: point(px(4. + dx), px(4. + dy)),
					changed: true,
					pointer_type: PointerType::Mouse,
					pressure: 0.5,
					tilt_x: 0.,
					tilt_y: 0.,
					coalesced: vec![],
					eraser: false,
					barrel: false,
				}],
			};
			core.component_event(ROOT_ID, EventKind::Touch, &EventPayload::Touch(Box::new(touch)));
			let updates = core.commit().expect("drag update");
			assert!(
				updates
					.items
					.iter()
					.any(|item| matches!(item, MountItem::Text{text,..} if text.text == expected)),
				"expected {expected} at {phase:?}"
			);
		}
	}

	#[test]
	fn drag_does_not_resize_neighbors() {
		let mut p = Panels { dragging: Some(Pane::Navigation), ..Default::default() };
		p.resize(240., 56., 600.);
		assert_eq!((p.left, p.right, p.bottom), (296., 240., 320.));
		p.dragging = Some(Pane::Dock);
		p.resize(320., 500., -160.);
		assert_eq!((p.left, p.right, p.bottom), (296., 240., 160.));
		p.dragging = Some(Pane::Collaboration);
		p.resize(240., 16., 175.);
		p.resize(240., 40., 195.);
		assert_eq!((p.left, p.right, p.bottom), (296., 200., 160.));
	}
}
