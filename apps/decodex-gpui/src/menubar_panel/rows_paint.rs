//! Clip each neighbor's foreground against the lifted material. Native glass stays visible.
use gpui::{BoxShadow, ContentMask, Display, FlexDirection, Length, Point};

use crate::shell::menubar_panel::rows::{
	AnyElement, App, Bounds, Element, ElementId, EntityId, GAP, GlobalElementId,
	InspectorElementId, LayoutId, Location, MenuCard, Pixels, Position, Rc, RefCell, State, Style,
	Window, ui_motion,
};

pub(super) type Duplicate = Box<dyn Fn(&EntityId, &mut App) -> AnyElement>;
pub(super) struct Stack {
	pub(super) rows: Vec<(EntityId, AnyElement)>,
	pub(super) raised: Option<EntityId>,
	pub(super) duplicate: Option<Duplicate>,
	pub(super) cards: Rc<RefCell<Vec<MenuCard>>>,
	pub(super) state: Rc<RefCell<State>>,
}
impl Stack {
	fn prepaint_raised_row(
		&mut self,
		w: &mut Window,
		cx: &mut App,
		mut placements: Vec<Placement>,
		raised: Option<(usize, Bounds<Pixels>)>,
	) -> Vec<Placement> {
		if let Some((index, _)) = raised {
			let top = placements.remove(index);

			placements.push(top);
		}

		let viewport = w.content_mask().bounds;

		for row in &mut placements {
			self.cards.borrow_mut().push(MenuCard {
				bounds: row.surface,
				clip: viewport,
				radius: 16.,
				modal: false,
				opacity: 1.,
			});

			let (id, child) = &mut self.rows[row.index];

			if let Some((top, cover)) = raised
				&& top != row.index
			{
				let (first, second) = visible_segments(row.frame, cover);

				row.clip = first;

				if let Some(lower) = second
					&& !lower.intersect(&viewport).is_empty()
					&& let Some(build) = &self.duplicate
				{
					// Only a taller row with visible content on *both* sides needs another
					// paint pass. Its second strip has no separate accessibility semantics.
					let mut copy = build(id, cx);

					copy.layout_as_root(row.frame.size.into(), w, cx);
					w.with_content_mask(Some(ContentMask { bounds: lower }), |w| {
						copy.prepaint_at(row.frame.origin, w, cx)
					});

					row.lower = Some((lower, copy));
				}
			}

			w.with_content_mask(row.clip.map(|bounds| ContentMask { bounds }), |w| {
				w.with_element_offset(row.offset, |w| child.prepaint(w, cx))
			});
		}

		placements
	}
}

impl Element for Stack {
	type PrepaintState = Vec<Placement>;
	type RequestLayoutState = Vec<LayoutId>;

	fn id(&self) -> Option<ElementId> {
		Some("menu-order".into())
	}

	fn source_location(&self) -> Option<&'static Location<'static>> {
		None
	}

	fn request_layout(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		w: &mut Window,
		cx: &mut App,
	) -> (LayoutId, Vec<LayoutId>) {
		let children =
			self.rows.iter_mut().map(|(_, child)| child.request_layout(w, cx)).collect::<Vec<_>>();
		let style = Style {
			display: Display::Flex,
			flex_direction: FlexDirection::Column,
			flex_shrink: 0.,
			size: gpui::size(gpui::relative(1.).into(), Length::Auto),
			gap: gpui::size(gpui::px(0.).into(), gpui::px(GAP).into()),
			..Default::default()
		};

		(w.request_layout(style, children.iter().copied(), cx), children)
	}

	fn prepaint(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		bounds: Bounds<Pixels>,
		layouts: &mut Vec<LayoutId>,
		w: &mut Window,
		cx: &mut App,
	) -> Vec<Placement> {
		let now = cx.background_executor().now();
		let mut state = self.state.borrow_mut();

		state.origin_y = bounds.top();

		if let Some(d) = &mut state.drag
			&& d.moved
		{
			let previous = d.to;

			d.update(d.pointer, bounds.top());

			if d.to != previous {
				ui_motion::request_frame(w, cx);
			}
		}

		let mut placements = Vec::with_capacity(self.rows.len());
		let mut raised = None;
		let generation = state.order_generation;
		let mut moving = false;

		for (index, (id, _)) in self.rows.iter().enumerate() {
			let origin = w.layout_bounds(layouts[index]);
			let mut local = origin;

			local.origin -= bounds.origin;

			let held = state
				.drag
				.as_ref()
				.filter(|d| d.moved && &d.account.id == id)
				.map(|d| d.frames[d.from].top() + d.offset);
			let position = state
				.positions
				.entry(id.clone())
				.or_insert_with(|| Position::new(generation, local));
			let (dy, sliding) = position.translate(generation, local, held, now);

			position.lift.target(f32::from(held.is_some()), now);

			let lift = position.lift.sample(now);

			moving |= sliding || position.lift.moving(now);

			let offset = gpui::point(gpui::px(0.), dy);
			let frame = Bounds::new(origin.origin + offset, origin.size);
			// Keep the native material elevated until the released card and its shadow settle.
			let elevated =
				self.raised.as_ref() == Some(id) && (held.is_some() || sliding || lift > 0.);
			let scale = if elevated && !ui_motion::reduced() { 1. + 0.012 * lift } else { 1. };
			let surface = Bounds::centered_at(
				frame.center(),
				gpui::size(frame.size.width * scale, frame.size.height * scale),
			);

			if elevated {
				raised = Some((index, surface));
			}

			placements.push(Placement {
				index,
				frame,
				offset,
				surface,
				lift,
				clip: None,
				lower: None,
			});
		}

		if raised.is_none() {
			state.settling = None;
		}

		drop(state);

		if moving {
			ui_motion::request_frame(w, cx);
		}

		self.prepaint_raised_row(w, cx, placements, raised)
	}

	fn paint(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		_: Bounds<Pixels>,
		_: &mut Vec<LayoutId>,
		rows: &mut Vec<Placement>,
		w: &mut Window,
		cx: &mut App,
	) {
		for row in rows {
			if row.lift > 0. {
				let shadow = BoxShadow::new(
					gpui::px(0.),
					gpui::px(3.),
					gpui::black().opacity(0.16 * row.lift),
				)
				.blur_radius(gpui::px(8.));

				w.paint_drop_shadows(row.surface, gpui::px(16.).into(), &[shadow]);
			}

			w.with_content_mask(row.clip.map(|bounds| ContentMask { bounds }), |w| {
				self.rows[row.index].1.paint(w, cx)
			});

			if let Some((bounds, copy)) = &mut row.lower {
				w.with_content_mask(Some(ContentMask { bounds: *bounds }), |w| copy.paint(w, cx));
			}
		}
	}
}

pub(super) struct Placement {
	index: usize,
	frame: Bounds<Pixels>,
	surface: Bounds<Pixels>,
	offset: Point<Pixels>,
	lift: f32,
	clip: Option<Bounds<Pixels>>,
	lower: Option<(Bounds<Pixels>, AnyElement)>,
}

/// Cards fill the same horizontal span. Subtract the raised card's vertical overlap.
fn visible_segments(
	frame: Bounds<Pixels>,
	cover: Bounds<Pixels>,
) -> (Option<Bounds<Pixels>>, Option<Bounds<Pixels>>) {
	let overlap = frame.intersect(&cover);

	if overlap.is_empty() {
		return (None, None);
	}

	let upper = Bounds::from_corners(frame.origin, gpui::point(frame.right(), overlap.top()));
	let lower =
		Bounds::from_corners(gpui::point(frame.left(), overlap.bottom()), frame.bottom_right());

	if upper.is_empty() {
		(Some(lower), None)
	} else {
		(Some(upper), (!lower.is_empty()).then_some(lower))
	}
}

#[cfg(test)]
mod tests {
	use gpui::{Context, IntoElement, ParentElement, Render, Styled};

	use crate::{
		shell::menubar_panel::rows::{
			AccountDrag,
			paint::{
				AnyElement, Bounds, EntityId, MenuCard, Pixels, Rc, RefCell, Stack, State, Window,
			},
		},
		ui_frame,
	};

	type Masks = Rc<RefCell<Vec<(&'static str, Bounds<Pixels>)>>>;

	fn ink(name: &'static str, height: f32, masks: Masks) -> AnyElement {
		gpui::canvas(
			|_, _, _| {},
			move |bounds, _, w, _| {
				masks.borrow_mut().push((name, w.content_mask().bounds.intersect(&bounds)));
			},
		)
		.w_full()
		.h(gpui::px(height))
		.into_any_element()
	}

	#[gpui::test]
	fn a_short_dragged_card_excludes_only_its_intersection_with_an_expanded_neighbor(
		cx: &mut gpui::TestAppContext,
	) {
		struct Scene {
			state: Rc<RefCell<State>>,
			masks: Masks,
			cards: Rc<RefCell<Vec<MenuCard>>>,
		}

		impl Render for Scene {
			fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
				let state = self.state.borrow();
				let rows = vec![
					(state.order[0].clone(), ink("upper", 180., self.masks.clone())),
					(state.order[1].clone(), ink("moving", 40., self.masks.clone())),
				];
				let raised = state.drag.as_ref().filter(|d| d.moved).map(|d| d.account.id.clone());
				let masks = self.masks.clone();

				self.cards.borrow_mut().clear();
				self.masks.borrow_mut().clear();

				gpui::div().w(gpui::px(274.)).child(Stack {
					rows,
					state: self.state.clone(),
					raised,
					cards: self.cards.clone(),
					duplicate: Some(Box::new(move |_, _| ink("lower", 180., masks.clone()))),
				})
			}
		}

		let lifted = EntityId::new("short").unwrap();
		let state = Rc::new(RefCell::new(State {
			order: vec![EntityId::new("expanded").unwrap(), lifted.clone()],
			..Default::default()
		}));
		let masks = Masks::default();
		let cards: Rc<RefCell<Vec<MenuCard>>> = Rc::default();
		let (scene, w) = cx.add_window_view(|_, _| Scene {
			state: state.clone(),
			masks: masks.clone(),
			cards: cards.clone(),
		});

		w.update(ui_frame::draw_current_frame);

		let pointer = cards.borrow()[1].bounds.center().y;

		scene.update(w, |s, cx| {
			let mut state = s.state.borrow_mut();

			state.press(AccountDrag { id: lifted, revision: None, label: "Short".into() }, pointer);

			let origin = state.origin_y;

			state.drag.as_mut().unwrap().update(pointer - gpui::px(100.), origin);
			cx.notify();
		});

		w.update(ui_frame::draw_current_frame);

		let frames = cards.borrow();
		let stationary = frames[0].bounds;
		let held = frames[1].bounds;
		let painted = masks.borrow();
		let segment = |id| painted.iter().find(|(name, _)| *name == id).unwrap().1;

		assert_eq!(segment("upper").top(), stationary.top());
		assert_eq!(segment("upper").bottom(), held.top());
		assert_eq!(segment("lower").top(), held.bottom());
		assert_eq!(segment("lower").bottom(), stationary.bottom());
		assert_eq!(segment("moving"), held);
	}
}
