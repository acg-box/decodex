//! The account summary has its own view identity and an intrinsic height independent of disclosure.
use super::*;
use gpui::{Entity, RenderOnce, StyleRefinement};
use std::cell::Cell;

#[cfg(test)]
thread_local! { pub(super) static BUILT: Cell<usize> = const {Cell::new(0)}; }

#[derive(Default)]
pub(super) struct Summaries {
	rows: HashMap<EntityId, Entity<Summary>>,
	dates: Option<Rc<account::QuotaDates>>,
	dirty: bool,
}

impl Summaries {
	pub(super) fn invalidate(&mut self) {
		self.dirty = true;
	}

	pub(super) fn prepare(
		&mut self,
		indices: &HashMap<&EntityId, usize>,
		dates: &account::QuotaDates,
	) {
		self.rows.retain(|id, _| indices.contains_key(id));
		if self.dirty || self.dates.is_none() {
			self.dates = Some(Rc::new(dates.clone()));
		}
	}

	pub(super) fn finish(&mut self) {
		self.dirty = false;
	}

	pub(super) fn row(
		&mut self,
		id: &EntityId,
		index: usize,
		panel: WeakEntity<MenuBarPanel>,
		colors: MenuColors,
		grabbed: bool,
		expanded: bool,
		cache: bool,
		cx: &mut Context<Shell>,
	) -> impl IntoElement {
		let dates = self.dates.as_ref().unwrap().clone();
		let owner = cx.weak_entity();
		let view = self.rows.entry(id.clone()).or_insert_with(|| {
			cx.new(|_| Summary {
				id: id.clone(),
				owner,
				panel,
				index,
				colors,
				dates: dates.clone(),
				grabbed,
				expanded,
				height: Rc::default(),
			})
		});
		let previous = view.read(cx);
		if self.dirty
			|| previous.index != index
			|| previous.grabbed != grabbed
			|| previous.expanded != expanded
		{
			view.update(cx, |view, cx| {
				view.dates = dates;
				view.colors = colors;
				view.index = index;
				view.grabbed = grabbed;
				view.expanded = expanded;
				if self.dirty {
					view.height.set(None);
				}
				cx.notify();
			});
		}
		SummarySlot(view.clone(), cache)
	}
}

struct Summary {
	id: EntityId,
	owner: WeakEntity<Shell>,
	panel: WeakEntity<MenuBarPanel>,
	dates: Rc<account::QuotaDates>,
	colors: MenuColors,
	index: usize,
	grabbed: bool,
	expanded: bool,
	height: Rc<Cell<Option<Pixels>>>,
}

impl Render for Summary {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		#[cfg(test)]
		BUILT.update(|n| n + 1);
		let content = self
			.owner
			.update(cx, |s, sx| {
				let Some(account) =
					s.accounts.accounts.get(self.index).filter(|a| a.account_id == self.id)
				else {
					return div().into_any_element();
				};
				account::summary(
					s,
					account,
					self.index,
					self.panel.clone(),
					self.colors,
					&self.dates,
					self.grabbed,
					self.expanded,
					sx,
				)
				.into_any_element()
			})
			.unwrap_or_else(|_| div().into_any_element());
		let height = self.height.clone();
		div().flex_none().w_full().flex().flex_col().child(content).on_children_prepainted(
			move |children, _, _| {
				if let Some(bounds) = children.first() {
					height.set(Some(bounds.size.height));
				}
			},
		)
	}
}

#[derive(IntoElement)]
struct SummarySlot(Entity<Summary>, bool);

impl RenderOnce for SummarySlot {
	fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
		// GPUI's scene cache does not replay accessibility nodes. A fresh tree
		// also keeps all keyboard targets available beyond the scroll viewport.
		if self.1
			&& !w.is_a11y_active()
			&& !w.last_input_was_keyboard()
			&& let Some(height) = self.0.read(cx).height.get()
		{
			let view = self.0.cached(StyleRefinement::default().flex_none().w_full().h(height));
			// A changing list height must not invalidate stationary summaries. Keeping the
			// mask at the card's measured bounds also preserves viewport clipping on scroll.
			let slot = div().flex_none().w_full().h(height).overflow_hidden().child(view);
			return crate::ui_layout::visible(slot, |_, _| false).into_any_element();
		}
		self.0.into_any_element()
	}
}
