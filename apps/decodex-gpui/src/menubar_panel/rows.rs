//! Move each whole account card, including its material and hit targets, in the scroll viewport.
#[path = "rows_paint.rs"] mod paint;
#[path = "rows_summary.rs"] mod summary;
use std::{
	collections::{HashMap, HashSet},
	mem,
	panic::Location,
	time::{Duration, Instant},
};

use gpui::{
	Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, MouseButton, MouseMoveEvent,
	MouseUpEvent, Style,
};

use crate::{
	shell::{
		AccountDrag,
		menubar_panel::{
			AnyElement, App, Bounds, Context, DisclosureFrame, InteractiveElement, IntoElement,
			MenuBarPanel, MenuCard, MenuColors, ParentElement, Pixels, Rc, RefCell, Role,
			ScrollHandle, SharedString, Shell, StatefulInteractiveElement, Styled, WeakEntity,
			Window, account,
			account::{QuotaDates, RowState},
			modal::Layer,
		},
	},
	ui_motion::{self, Tween},
};
use decodex_protocol::{ClientProfile, EntityId, EntityRevision};
use paint::{Duplicate, Stack};
use summary::Summaries;

const GAP: f32 = 8.;
const SETTLE: Duration = Duration::from_millis(240);

pub(super) struct ListLayout<'a> {
	pub panel: WeakEntity<MenuBarPanel>,
	pub colors: MenuColors,
	pub dates: &'a QuotaDates,
	pub scroll: &'a ScrollHandle,
	pub cards: &'a Rc<RefCell<Vec<MenuCard>>>,
	pub extent: &'a Rc<DisclosureFrame>,
	pub cache_summaries: bool,
}
#[derive(Default)]
pub(super) struct Rows {
	source: Option<ClientProfile>,
	expanded: HashSet<EntityId>,
	activations: HashMap<EntityId, Instant>,
	summaries: Summaries,
	state: Rc<RefCell<State>>,
}
impl Rows {
	pub(super) fn is_expanded(&self, id: &EntityId) -> bool {
		self.expanded.contains(id)
	}

	pub(super) fn toggle(&mut self, id: &EntityId, now: Instant) {
		self.activations.insert(id.clone(), now);

		if !self.expanded.remove(id) {
			self.expanded.insert(id.clone());
		}
	}

	pub(super) fn clear(&mut self) {
		self.expanded.clear();
		self.reset();
	}

	pub(super) fn invalidate(&mut self) {
		self.summaries.invalidate();
	}

	pub(super) fn reset(&mut self) {
		self.activations.clear();

		*self.state.borrow_mut() = State::default();
		self.summaries = Default::default();
	}

	pub(super) fn press(&self, account: AccountDrag, pointer: Pixels) {
		self.state.borrow_mut().press(account, pointer);
	}

	fn drag_events(panel: WeakEntity<MenuBarPanel>, shell: WeakEntity<Shell>) -> impl IntoElement {
		gpui::canvas(
			|_, _, _| {},
			move |_, _, w, _| {
				let moved = panel.clone();

				w.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
					if phase.capture() {
						let _ = moved.update(cx, |p, cx| {
							let mut state = p.rows.state.borrow_mut();
							let origin_y = state.origin_y;

							if let Some(d) = &mut state.drag {
								if e.pressed_button == Some(MouseButton::Left) {
									d.update(e.position.y, origin_y);

									ui_motion::begin_interaction();
								} else {
									state.drag = None;
								}

								cx.notify();
							}
						});
					}
				});

				let released = panel.clone();
				let shell = shell.clone();

				w.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
					if phase.capture() && e.button == MouseButton::Left {
						let _ = released.update(cx, |p, cx| {
							ui_motion::begin_interaction();

							let target = p.rows.state.borrow_mut().release();

							if let Some((drag, target)) = target {
								let _ =
									shell.update(cx, |s, cx| s.drop_account(&drag, &target, cx));
							}

							cx.notify();
						});
					}
				});
			},
		)
		.absolute()
		.inset_0()
	}

	fn duplicate_row(&self, layout: &ListLayout<'_>, shell: WeakEntity<Shell>) -> Duplicate {
		let expanded = self.expanded.clone();
		let panel = layout.panel.clone();
		let colors = layout.colors;
		let dates = layout.dates.clone();

		Box::new(move |id: &EntityId, cx: &mut App| {
			shell
				.update(cx, |s, sx| {
					let i = s.accounts.accounts.iter().position(|a| &a.account_id == id)?;
					let owner = sx.weak_entity();
					let row =
						RowState { index: i, grabbed: false, expanded: expanded.contains(id) };
					let summary = account::summary(
						s,
						&s.accounts.accounts[i],
						row,
						panel.clone(),
						colors,
						&dates,
						sx,
					);
					let row =
						account::row(summary, id.clone(), row.expanded, None, colors, owner, None);

					Some(Layer::underlay("menu-occluded-row", true, row).into_any_element())
				})
				.ok()
				.flatten()
				.unwrap_or_else(|| gpui::div().into_any_element())
		}) as Duplicate
	}

	pub(super) fn list(
		&mut self,
		shell: &Shell,
		layout: ListLayout<'_>,
		cx: &mut Context<Shell>,
	) -> AnyElement {
		let colors = layout.colors;
		let panel = layout.panel.clone();

		if self.source.as_ref() != shell.reset_cards.profile.as_ref() {
			self.clear();

			self.source = shell.reset_cards.profile.clone();
		}

		let accounts = &shell.accounts.accounts;
		let index: HashMap<_, _> =
			accounts.iter().enumerate().map(|(i, a)| (&a.account_id, i)).collect();
		let mut state = self.state.borrow_mut();
		let order = state.display_order(
			accounts.iter().map(|a| a.account_id.clone()).collect(),
			shell.accounts.routing.as_ref().map(|r| r.revision),
			shell.accounts.controls_busy(),
		);

		if order.len() != state.order.len() || state.order.iter().any(|id| !index.contains_key(id))
		{
			state.positions.clear();
		}
		if state.order != order {
			if !state.positions.is_empty() {
				ui_motion::begin_interaction_for(SETTLE);
			}

			state.order_generation += 1;
			state.order = order.clone();
		}

		let tracking = state.drag.is_some();
		let dragging = state.drag.as_ref().filter(|d| d.moved).map(|d| d.account.id.clone());

		if dragging.is_some() {
			state.settling = None;
		}

		let raised = dragging.clone().or_else(|| state.settling.clone());

		drop(state);

		self.summaries.prepare(&index);
		self.expanded.retain(|id| index.contains_key(id));

		let mut activations = mem::take(&mut self.activations);
		let owner = cx.weak_entity();
		let rows = order
			.into_iter()
			.map(|id| {
				let i = index[&id];
				let expanded = self.expanded.contains(&id);
				let row = RowState { index: i, grabbed: dragging.as_ref() == Some(&id), expanded };
				let summary = self.summaries.row(&id, row, &layout, cx);
				let content = account::row(
					summary,
					id.clone(),
					expanded,
					activations.remove(&id),
					colors,
					owner.clone(),
					Some(layout.extent.clone()),
				);
				let child = gpui::div()
					.id(SharedString::from(format!("menu-row-{}", id.as_str())))
					.flex_none()
					.w_full()
					.child(content)
					.into_any_element();

				(id, child)
			})
			.collect();

		self.summaries.finish();

		let duplicate = raised.as_ref().map(|_| self.duplicate_row(&layout, owner));
		let scroll = layout.scroll.clone();
		let mut list = gpui::div()
			.on_children_prepainted(move |_, w, _| reveal_focus(&scroll, w))
			.id("menu-account-list")
			.p(gpui::px(1.))
			.role(Role::List)
			.aria_label("Decodex accounts")
			.min_h_0()
			.flex()
			.flex_col()
			.overflow_y_scroll()
			.track_scroll(layout.scroll)
			.child(Stack {
				rows,
				raised,
				state: self.state.clone(),
				duplicate,
				cards: layout.cards.clone(),
			});

		if tracking {
			list = list.child(Self::drag_events(panel, cx.weak_entity()));
		}

		list.into_any_element()
	}
}

#[derive(Default)]
struct State {
	origin_y: Pixels,
	order_generation: u64,
	order: Vec<EntityId>,
	positions: HashMap<EntityId, Position>,
	drag: Option<Drag>,
	settling: Option<EntityId>,
	pending: Option<(Vec<EntityId>, Vec<EntityId>)>,
}
impl State {
	fn display_order(
		&mut self,
		base: Vec<EntityId>,
		revision: Option<EntityRevision>,
		busy: bool,
	) -> Vec<EntityId> {
		if self
			.drag
			.as_ref()
			.is_some_and(|d| d.base != base || d.account.revision != revision || busy)
		{
			self.drag = None;
		}

		if let Some(d) = &self.drag {
			return d.order();
		}
		if let Some((original, preview)) = &self.pending
			&& original == &base
			&& busy
		{
			return preview.clone();
		}

		self.pending = None;

		base
	}

	fn press(&mut self, account: AccountDrag, pointer: Pixels) {
		let Some(from) = self.order.iter().position(|id| id == &account.id) else { return };
		let Some(frames) = self
			.order
			.iter()
			.map(|id| self.positions.get(id).map(|p| p.bounds))
			.collect::<Option<Vec<_>>>()
		else {
			return;
		};
		let grab_offset = pointer - self.origin_y - self.positions[&account.id].presented_top;

		self.drag = Some(Drag {
			account,
			base: self.order.clone(),
			frames,
			moved: false,
			from,
			to: from,
			start_pointer: pointer,
			pointer,
			grab_offset,
			offset: gpui::px(0.),
		});
	}

	fn release(&mut self) -> Option<(AccountDrag, EntityId)> {
		let d = self.drag.take()?;

		if d.moved {
			self.settling = Some(d.account.id.clone());
		}
		if d.from == d.to {
			return None;
		}

		let target = d.base[d.to].clone();

		self.pending = Some((d.base.clone(), d.order()));

		Some((d.account, target))
	}
}

struct Position {
	order_generation: u64,
	presented_top: Pixels,
	bounds: Bounds<Pixels>,
	animating: bool,
	dragging: bool,
	tween: Tween,
	lift: Tween,
}
impl Position {
	fn new(order_generation: u64, bounds: Bounds<Pixels>) -> Self {
		Self {
			presented_top: bounds.top(),
			bounds,
			order_generation,
			animating: false,
			dragging: false,
			tween: Tween::panel_width(f32::from(bounds.top())).duration(SETTLE),
			lift: Tween::panel_width(0.).duration(Duration::from_millis(160)),
		}
	}

	fn translate(
		&mut self,
		generation: u64,
		bounds: Bounds<Pixels>,
		held: Option<Pixels>,
		now: Instant,
	) -> (Pixels, bool) {
		let target = f32::from(held.unwrap_or(bounds.top()));

		if held.is_some()
			|| (generation == self.order_generation && !self.dragging && !self.animating)
		{
			// Disclosure and scrolling already move the layout each frame.
			if f32::from(self.bounds.top()) != target || self.dragging || held.is_some() {
				self.tween = Tween::panel_width(target).duration(SETTLE);
			}
		} else {
			self.tween.target(target, now);
		}

		self.animating = self.tween.moving(now);
		self.dragging = held.is_some();
		self.order_generation = generation;
		self.bounds = bounds;
		self.presented_top = gpui::px(self.tween.sample(now));

		(self.presented_top - bounds.top(), self.animating)
	}
}

struct Drag {
	account: AccountDrag,
	base: Vec<EntityId>,
	frames: Vec<Bounds<Pixels>>,
	moved: bool,
	from: usize,
	to: usize,
	start_pointer: Pixels,
	pointer: Pixels,
	grab_offset: Pixels,
	offset: Pixels,
}
impl Drag {
	fn update(&mut self, pointer: Pixels, origin_y: Pixels) {
		self.pointer = pointer;

		if !self.moved && (pointer - self.start_pointer).abs() < gpui::px(8.) {
			return;
		}

		let (Some(original), Some(first), Some(last)) =
			(self.frames.get(self.from), self.frames.first(), self.frames.last())
		else {
			return;
		};

		self.moved = true;
		self.offset = (pointer - origin_y - self.grab_offset - original.top())
			.clamp(first.top() - original.top(), last.bottom() - original.bottom());

		let center = original.center().y + self.offset;

		self.to = self
			.frames
			.iter()
			.enumerate()
			.filter(|(i, _)| *i != self.from)
			.take_while(|(_, frame)| {
				if self.offset > gpui::px(0.) {
					frame.center().y <= center
				} else {
					frame.center().y < center
				}
			})
			.count();
	}

	fn order(&self) -> Vec<EntityId> {
		let mut order = self.base.clone();
		let item = order.remove(self.from);

		order.insert(self.to, item);

		order
	}
}

/// Animate a change received while this status panel is visible, even when a different app
/// has keyboard focus. The first observation is the starting value.
pub(in crate::shell) fn menu_value(
	id: &'static str,
	target: f32,
	duration: Duration,
	direct: bool,
	window: &mut Window,
	cx: &mut App,
) -> f32 {
	let state =
		window.use_keyed_state(id, cx, |_, _| (target, Tween::new(target).duration(duration)));
	let now = cx.background_executor().now();
	let (value, moving) = state.update(cx, |(previous, tween), _| {
		if direct {
			*tween = Tween::new(target).duration(duration);
		} else {
			if *previous != target {
				ui_motion::begin_interaction_for(duration);
			}

			tween.target(target, now);
		}

		*previous = target;

		(tween.sample(now), tween.moving(now))
	});

	if moving {
		ui_motion::request_frame(window, cx);
	}

	value
}

/// A tab stop can be below a tall disclosure, even in the first account.
fn reveal_focus(scroll: &ScrollHandle, w: &mut Window) {
	let Some(target) = w.take_autoscroll() else { return };
	let viewport = scroll.bounds();
	let target = target.dilate(gpui::px(6.));
	let delta =
		(viewport.bottom() - target.bottom()).min(gpui::px(0.)).max(viewport.top() - target.top());
	let mut offset = scroll.offset();
	let next = (offset.y + delta).clamp(-scroll.max_offset().y, gpui::px(0.));

	if next != offset.y {
		offset.y = next;

		scroll.set_offset(offset);
		w.request_animation_frame();
	}
}

#[cfg(test)]
mod tests {
	use crate::{
		client_lifecycle::ConnectionView,
		shell::menubar_panel::{
			SCREEN_MARGIN,
			rows::{
				Duration, EntityId, GAP, MenuBarPanel, MouseButton, Rc, RefCell, SETTLE, Shell,
				summary,
			},
		},
		ui_frame,
	};

	#[gpui::test]
	fn disclosure_moves_material_siblings_and_reverses_without_a_jump(
		cx: &mut gpui::TestAppContext,
	) {
		let (shell, _) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		let frames = Rc::new(RefCell::new(Vec::new()));
		let record = frames.clone();
		let (panel, w) = cx.add_window_view(|_, cx| {
			MenuBarPanel::new(shell.downgrade(), cx).with_layout(Rc::new(move |_, layout| {
				record.replace(layout.cards.iter().map(|c| c.bounds).collect());
			}))
		});

		shell.update(w, |s, cx| {
			s.visual_accounts_and_health();

			s.menu_accounts.visible = true;

			cx.notify();
		});

		w.update(ui_frame::draw_current_frame);
		w.executor().advance_clock(SETTLE);
		w.update(ui_frame::draw_frame);

		let collapsed = frames.borrow().clone();
		let pointer = collapsed[1].origin + gpui::point(gpui::px(35.), gpui::px(14.));

		w.simulate_click(pointer, Default::default());
		w.update(ui_frame::draw_current_frame);

		assert_eq!(*frames.borrow(), collapsed, "first frame starts at the old size");

		w.executor().advance_clock(Duration::from_millis(70));
		w.update(ui_frame::draw_frame);

		let midway = frames.borrow().clone();

		assert!(midway[1].size.height > collapsed[1].size.height);
		assert_eq!(midway[1].bottom() + gpui::px(GAP), midway[2].top());

		w.simulate_click(pointer, Default::default());
		w.update(ui_frame::draw_current_frame);

		assert_eq!(*frames.borrow(), midway, "a reversal preserves every visible frame");

		w.executor().advance_clock(Duration::from_millis(60));
		w.update(ui_frame::draw_frame);

		let closing = frames.borrow()[1].size.height;

		assert!(
			closing > collapsed[1].size.height && closing < midway[1].size.height,
			"closing={closing:?}, collapsed={:?}, midway={:?}, expanded={}",
			collapsed[1],
			midway[1],
			panel.read_with(w, |p, _| p.rows.expanded.len())
		);

		w.executor().advance_clock(SETTLE);
		w.update(ui_frame::draw_frame);

		assert_eq!(*frames.borrow(), collapsed);
	}

	#[gpui::test]
	fn menu_disclosure_owns_its_selection_across_reopen_and_leaves_the_desktop_model_idle(
		cx: &mut gpui::TestAppContext,
	) {
		let (shell, _) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		let cards = Rc::new(RefCell::new(Vec::new()));
		let capture = cards.clone();
		let (panel, w) = cx.add_window_view(|_, cx| {
			MenuBarPanel::new(shell.downgrade(), cx).with_layout(Rc::new(move |_, layout| {
				capture.replace(layout.cards.clone());
			}))
		});
		let (menu_id, desktop_id) = shell.update(w, |s, cx| {
			s.visual_accounts_and_health();

			s.menu_accounts.visible = true;

			let menu_id = s.accounts.accounts[0].account_id.clone();
			let desktop_id = s.accounts.accounts[1].account_id.clone();

			s.toggle_account_activity(desktop_id.clone(), cx);

			(menu_id, desktop_id)
		});

		w.update(ui_frame::draw_current_frame);
		w.executor().advance_clock(SETTLE);
		w.update(ui_frame::draw_frame);

		let notifications = Rc::new(std::cell::Cell::new(0));
		let count = notifications.clone();
		let _watch = w.update(|_, cx| cx.observe(&shell, move |_, _| count.update(|n| n + 1)));
		let pointer = cards.borrow()[1].bounds.origin + gpui::point(gpui::px(35.), gpui::px(14.));

		w.simulate_click(pointer, Default::default());
		w.update(ui_frame::draw_current_frame);
		w.executor().advance_clock(SETTLE);
		w.update(ui_frame::draw_frame);

		assert_eq!(notifications.get(), 0, "a menu click must not invalidate the desktop window");
		assert!(panel.read_with(w, |p, _| p.rows.expanded.contains(&menu_id)
			&& !p.rows.expanded.contains(&desktop_id)));
		assert!(shell.read_with(w, |s, _| s.expanded_accounts.contains(&desktop_id)
			&& !s.expanded_accounts.contains(&menu_id)));

		panel.update(w, |p, cx| {
			p.did_close();

			cx.notify()
		});
		w.update(ui_frame::draw_current_frame);

		assert!(panel.read_with(w, |p, _| p.rows.expanded.contains(&menu_id)));

		shell.update(w, |s, cx| {
			s.accounts.accounts.retain(|a| a.account_id != menu_id);
			cx.notify();
		});
		w.update(ui_frame::draw_current_frame);

		assert!(!panel.read_with(w, |p, _| p.rows.expanded.contains(&menu_id)));
	}

	#[gpui::test]
	fn expanding_one_account_skips_layout_for_offscreen_summaries(cx: &mut gpui::TestAppContext) {
		let offscreen = summary_builds(cx, 16, 210., 0);

		assert!(offscreen < 80, "offscreen rows must not rebuild each display frame: {offscreen}");
	}

	#[gpui::test]
	fn stationary_summaries_reuse_their_content_when_the_last_account_opens(
		cx: &mut gpui::TestAppContext,
	) {
		let built = summary_builds(cx, 6, 1_100., 5);

		assert!(built < 60, "the still-visible rows must reuse content: {built}");
	}

	fn summary_builds(
		cx: &mut gpui::TestAppContext,
		count: usize,
		height: f32,
		selected: usize,
	) -> usize {
		let (shell, _) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		let (panel, w) = cx.add_window_view(|_, cx| MenuBarPanel::new(shell.downgrade(), cx));

		shell.update(w, |s, cx| {
			s.visual_accounts_and_health();

			let sample = s.accounts.accounts[0].clone();

			for i in 3..count {
				let mut account = sample.clone();

				account.account_id = EntityId::new(format!("scroll-fixture-{i}")).unwrap();

				s.accounts.accounts.push(account);
			}

			s.seed_account_activity();

			s.menu_accounts.visible = true;

			cx.notify();
		});

		panel.update(w, |p, cx| p.set_available_height(SCREEN_MARGIN + height, cx));
		w.update(ui_frame::draw_current_frame);
		w.executor().advance_clock(SETTLE);
		w.update(ui_frame::draw_frame);

		let id = shell.read_with(w, |s, _| s.accounts.accounts[selected].account_id.clone());

		panel.update(w, |p, cx| {
			p.rows.toggle(&id, cx.background_executor().now());
			cx.notify();
		});
		w.update(ui_frame::draw_current_frame);
		summary::BUILT.set(0);

		for _ in 0..10 {
			w.executor().advance_clock(Duration::from_millis(16));
			w.update(ui_frame::draw_frame);
		}

		let built = summary::BUILT.get();

		eprintln!(
			"{count} accounts, row {selected}, {height}pt viewport, ten frames: {built} summary renders"
		);

		built
	}

	#[gpui::test]
	fn reorder_tracks_the_pointer_while_adjacent_material_cards_ease(
		cx: &mut gpui::TestAppContext,
	) {
		let (shell, _) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		let frames = Rc::new(RefCell::new(Vec::new()));
		let record = frames.clone();
		let (panel, w) = cx.add_window_view(|_, cx| {
			MenuBarPanel::new(shell.downgrade(), cx).with_layout(Rc::new(move |_, layout| {
				record.replace(layout.cards.iter().map(|c| c.bounds).collect());
			}))
		});

		shell.update(w, |s, cx| {
			s.visual_accounts_and_health();

			s.menu_accounts.visible = true;

			cx.notify();
		});

		w.update(ui_frame::draw_current_frame);
		w.executor().advance_clock(SETTLE);
		w.update(ui_frame::draw_frame);

		let initial = frames.borrow().clone();
		let handle = w.debug_bounds("menu-account-reorder-0").unwrap().center();

		w.simulate_mouse_move(handle, None, Default::default());
		w.simulate_mouse_down(handle, MouseButton::Left, Default::default());
		w.update(ui_frame::draw_current_frame);
		w.simulate_mouse_move(
			handle + gpui::point(gpui::px(0.), gpui::px(5.)),
			Some(MouseButton::Left),
			Default::default(),
		);
		w.update(ui_frame::draw_current_frame);

		assert_eq!(*frames.borrow(), initial, "a handle click doesn't lift a row");

		let dy = initial[2].center().y - initial[1].center().y + gpui::px(4.);
		let lower = handle + gpui::point(gpui::px(0.), dy);

		w.simulate_mouse_move(lower, Some(MouseButton::Left), Default::default());
		w.update(ui_frame::draw_current_frame);

		{
			let cards = frames.borrow();

			assert_eq!(
				cards.last().unwrap().top(),
				initial[1].top() + dy,
				"the lifted card stays with the pointer"
			);
			assert_eq!(
				cards[1], initial[2],
				"the displaced sibling begins at its displayed bounds"
			);
		}

		w.executor().advance_clock(Duration::from_millis(100));
		w.update(ui_frame::draw_frame);

		assert!(
			frames.borrow()[1].top() < initial[2].top()
				&& frames.borrow()[1].top() > initial[1].top(),
			"after={:?} previous={initial:?}",
			frames.borrow()
		);

		// Return to the original slot before release so the test needs no daemon command.
		w.simulate_mouse_move(handle, Some(MouseButton::Left), Default::default());
		w.update(ui_frame::draw_current_frame);
		w.simulate_mouse_up(handle, MouseButton::Left, Default::default());
		w.executor().advance_clock(SETTLE);
		w.update(ui_frame::draw_frame);

		assert!(panel.read_with(w, |p, _| p.rows.state.borrow().drag.is_none()));
		assert_eq!(*frames.borrow(), initial);
	}
}
