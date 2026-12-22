//! The account summary has its own view identity and an intrinsic height independent of disclosure.
use std::cell::Cell;

use gpui::{
	AppContext as _, Entity, FocusHandle, InteractiveElement as _, Render, RenderOnce,
	StyleRefinement,
};

use crate::{
	shell::menubar_panel::{
		account::{self, QuotaDates, RowState},
		rows::{
			App, Context, EntityId, HashMap, IntoElement, ListLayout, MenuBarPanel, MenuColors,
			ParentElement, Pixels, Rc, Shell, Styled, WeakEntity, Window,
		},
	},
	ui_layout,
};

#[cfg(test)]
thread_local! { pub(super) static BUILT: Cell<usize> = const {Cell::new(0)}; }

#[derive(Default)]
pub(super) struct Summaries {
	rows: HashMap<EntityId, Entity<Summary>>,
	dates: Option<Rc<QuotaDates>>,
	dirty: bool,
}
impl Summaries {
	pub(super) fn invalidate(&mut self) {
		self.dirty = true;
	}

	pub(super) fn prepare(&mut self, indices: &HashMap<&EntityId, usize>) {
		self.rows.retain(|id, _| indices.contains_key(id));

		if self.dirty {
			self.dates = None;
		}
	}

	pub(super) fn finish(&mut self) {
		self.dirty = false;
	}

	pub(super) fn row(
		&mut self,
		id: &EntityId,
		row: RowState,
		layout: &ListLayout<'_>,
		cx: &mut Context<Shell>,
	) -> impl IntoElement {
		let dates = self.dates.get_or_insert_with(|| Rc::new(layout.dates.clone())).clone();
		let owner = cx.weak_entity();
		let view = self.rows.entry(id.clone()).or_insert_with(|| {
			cx.new(|cx| Summary {
				id: id.clone(),
				owner,
				panel: layout.panel.clone(),
				row,
				colors: layout.colors,
				dates: dates.clone(),
				height: Rc::default(),
				focus: cx.focus_handle().tab_stop(false),
			})
		});

		if self.dirty || view.read(cx).row != row {
			view.update(cx, |view, cx| {
				view.dates = dates;
				view.colors = layout.colors;
				view.row = row;

				if self.dirty {
					view.height.set(None);
				}

				cx.notify();
			});
		}

		SummarySlot(view.clone(), layout.cache_summaries)
	}
}

struct Summary {
	id: EntityId,
	owner: WeakEntity<Shell>,
	panel: WeakEntity<MenuBarPanel>,
	dates: Rc<QuotaDates>,
	colors: MenuColors,
	row: RowState,
	height: Rc<Cell<Option<Pixels>>>,
	focus: FocusHandle,
}
impl Render for Summary {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		#[cfg(test)]
		BUILT.update(|n| n + 1);

		let content = self
			.owner
			.update(cx, |s, sx| {
				let Some(account) =
					s.accounts.accounts.get(self.row.index).filter(|a| a.account_id == self.id)
				else {
					return gpui::div().into_any_element();
				};

				account::summary(
					s,
					account,
					self.row,
					self.panel.clone(),
					self.colors,
					&self.dates,
					sx,
				)
				.into_any_element()
			})
			.unwrap_or_else(|_| gpui::div().into_any_element());
		let height = self.height.clone();
		let focus = self.focus.clone();

		gpui::div()
			.track_focus(&self.focus)
			.flex_none()
			.w_full()
			.flex()
			.flex_col()
			.child(content)
			.on_children_prepainted(move |children, w, cx| {
				if let Some(bounds) = children.first() {
					height.set(Some(bounds.size.height));

					if w.last_input_was_keyboard() && focus.contains_focused(w, cx) {
						w.request_autoscroll(*bounds);
					}
				}
			})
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
			let slot = gpui::div().flex_none().w_full().h(height).overflow_hidden().child(view);

			return ui_layout::visible(slot, |_, _| false).into_any_element();
		}

		self.0.into_any_element()
	}
}
