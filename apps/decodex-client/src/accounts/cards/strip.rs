//! One native scrolling row in Menu Bar. Settings can wrap the same date buttons.
use std::time::Instant;

use nsh_core::{
	Point, element, geometry,
	prelude::{
		self, AccessibilityRole, Accessible as _, Bounds, Element as _, ElementRef,
		FluentBuilder as _, Interactive as _, ParentElement as _, Points, ReadSignal,
		RevealOptions, ScrollAlignment, ScrollEvent, Scrollable as _, Signal, Styled as _, View,
	},
};

use crate::{
	accounts::{
		self,
		cards::{self, Controller, Phase, ResetCardDescriptorDto, Surface},
		login, notice,
	},
	motion, overlay, settings,
};
use decodex_protocol::AccountDto;

const GAP: f32 = 4.;
const ARROW: f32 = 16.;

#[derive(Clone, Copy)]
struct Pager {
	list: ElementRef,
	width: Signal<f32>,
	offset: Signal<f32>,
	requested: Signal<Option<usize>>,
	count: usize,
}
impl Pager {
	fn go(self, index: usize) -> bool {
		let width = self.width.get_untracked();
		let target = index as f32 * width;

		if width <= 0. || (self.offset.get_untracked() - target).abs() <= 0.5 {
			return false;
		}

		self.requested.set(Some(index));
		self.list.scroll_to(
			prelude::point(prelude::px(target), prelude::px(0.)),
			!settings::reduced_motion(),
		);

		true
	}

	fn step(self, next: bool) -> usize {
		let current = self
			.requested
			.get()
			.unwrap_or_else(|| (self.offset.get() / self.width.get().max(1.)).round() as usize);

		if next { (current + 1).min(self.count - 1) } else { current.saturating_sub(1) }
	}

	fn arrow(self, next: bool) -> View {
		let end = move || {
			if next {
				self.offset.get() + 0.5 >= self.width.get() * (self.count - 1) as f32
			} else {
				self.offset.get() <= 0.5
			}
		};
		let title = if next { "Next reset card" } else { "Previous reset card" };

		prelude::view()
			.w(prelude::px(ARROW))
			.h(prelude::px(22.))
			.flex_none()
			.items_center()
			.justify_center()
			.role(AccessibilityRole::Button)
			.label(title)
			.tooltip(overlay::hint(title))
			.focusable(true)
			.disabled(end)
			.opacity(move || if end() { 0.3_f32 } else { 1. })
			.cursor_pointer()
			.on_press(move || {
				self.go(self.step(next));
			})
			.child(crate::icon(
				if next { "chevron-right" } else { "chevron-left" },
				11.,
				super::muted,
			))
	}
}

pub(in crate::accounts) fn strip(
	c: Controller,
	row: ReadSignal<AccountDto>,
	compact: bool,
) -> View {
	let dates = prelude::computed(move || {
		row.with(|r| c.state.with(|s| s.details.get(&r.account_id)?.dates(r)))
	});
	let notice = prelude::computed(move || {
		row.with(|r| {
			c.state.with(|s| {
				let detail = s.details.get(&r.account_id)?;

				detail.notice(compact && s.opening_menu, Instant::now())
			})
		})
	});
	let loading = prelude::computed(move || {
		row.with(|r| {
			c.state.with(|s| {
				!login::account_needs_login(r)
					&& s.details.get(&r.account_id).is_some_and(|d| d.loading(Instant::now()))
			})
		})
	});

	prelude::view()
		.gap(prelude::px(4.))
		.child(prelude::dynamic(move || {
			let cards = dates.get();

			if cards.is_none() && !loading.get() {
				return None;
			}

			let label = if compact { "Reset" } else { "Reset cards" };
			let title = prelude::view()
				.flex_none()
				.flex_row()
				.items_center()
				.gap(prelude::px(4.))
				.child(crate::icon("reset-cards", 12., super::muted))
				.child(accounts::note(label))
				.tooltip(overlay::hint(
					"Choose a card by its expiry to reset this account’s limits.",
				));
			let body = prelude::view()
				.w_full()
				.pt(prelude::px(if compact { 6. } else { 8. }))
				.min_w_0()
				.flex_row()
				.when(!compact, |v| v.flex_wrap())
				.gap(prelude::px(if compact { 4. } else { 8. }))
				.items_center()
				.child(title);

			Some(match cards {
				Some(cards) if !cards.is_empty() => body.child(dates_view(c, row, compact, cards)),
				Some(_) =>
					body.child(accounts::note("No reset cards available").flex_1().min_w_0()),
				None => body.child(accounts::note("Checking reset cards…").flex_1()),
			})
		}))
		.child(prelude::dynamic(move || {
			let message = notice.get()?;
			let target = prelude::element_ref();

			element::after_render(move || reveal(target));

			Some(notice::inline(message).element_ref(&target))
		}))
}

fn reveal(target: ElementRef) {
	target.reveal(
		RevealOptions::default()
			.vertical(ScrollAlignment::Nearest)
			.animated(!settings::reduced_motion()),
	);
}

fn overflow(available: f32, sizes: &[f32]) -> bool {
	sizes.len() > 1
		&& available > 0.
		&& sizes.iter().all(|w| *w > 0.)
		&& sizes.iter().sum::<f32>() + GAP * (sizes.len() - 1) as f32 > available
}

fn dates_view(
	c: Controller,
	row: ReadSignal<AccountDto>,
	compact: bool,
	dates: Vec<ResetCardDescriptorDto>,
) -> View {
	let count = dates.len();
	let room = prelude::signal(0_f32);
	let sizes = prelude::signal(vec![0_f32; count]);
	let paged = prelude::computed(move || compact && sizes.with(|w| overflow(room.get(), w)));
	let pager = Pager {
		list: prelude::element_ref(),
		width: prelude::signal(0.),
		offset: prelude::signal(0.),
		requested: prelude::signal(None),
		count,
	};
	let surface = if compact { Surface::Menu } else { Surface::Settings };
	let strip = prelude::view()
		.flex_row()
		.items_center()
		.gap(move || {
			prelude::px(if paged.get() {
				0.
			} else if compact {
				GAP
			} else {
				8.
			})
		})
		.children(dates.into_iter().enumerate().map(move |(index, card)| {
			let phase = prelude::computed(move || {
				row.with(|r| {
					c.state.with(|s| {
						s.details
							.get(&r.account_id)
							.and_then(|d| d.card_phase(card))
							.unwrap_or_else(|| {
								if cards::available(s, r, card, cards::now()) {
									Phase::Available
								} else {
									Phase::Unavailable
								}
							})
					})
				})
			});
			let place = prelude::element_ref();
			let bring_into_view = move || paged.get_untracked() && pager.go(index);
			let target = prelude::computed(move || {
				matches!(phase.get(), Phase::Using | Phase::Waiting | Phase::Used)
			});

			prelude::effect(move || {
				if target.get() && (!paged.get() || pager.width.get() > 0.) {
					element::after_render(move || {
						reveal(place);
						bring_into_view();
					});
				}
			});

			prelude::view()
				.flex_none()
				.element_ref(&place)
				.items_center()
				.justify_center()
				.w(move || {
					if paged.get() {
						prelude::px(pager.width.get()).into()
					} else {
						geometry::auto()
					}
				})
				.child(
					prelude::view()
						.flex_none()
						.on_layout(move |b: &Bounds<Points>| {
							sizes.update(|widths| widths[index] = b.size.width.0);
						})
						.child(prelude::dynamic(move || {
							cards::chip(
								c,
								&row.get_untracked(),
								card,
								surface,
								phase.get(),
								bring_into_view,
							)
						})),
				)
		}));

	if !compact {
		return strip.flex_wrap().min_w_0().flex_shrink(1.);
	}

	prelude::view()
		.flex_row()
		.flex_1()
		.min_w_0()
		.items_center()
		.h(|| prelude::px(settings::control_size(22.)))
		.on_layout(move |b: &Bounds<Points>| room.set(b.size.width.0))
		.child(prelude::when(paged, move || pager.arrow(false)))
		.child(
			motion::scroll()
				.horizontal()
				.scrollbar(false)
				.flex_1()
				.min_w_0()
				.element_ref(&pager.list)
				.paging(paged)
				.on_layout(move |b: &Bounds<Points>| pager.width.set(b.size.width.0))
				.on_scroll(move |e: &ScrollEvent| pager.offset.set(e.offset.x.0))
				.on_scroll_drag_start(move |_: &Point<Points>| pager.requested.set(None))
				.on_scroll_end(move |_: &Point<Points>| pager.requested.set(None))
				.child(strip),
		)
		.child(prelude::when(paged, move || pager.arrow(true)))
}
