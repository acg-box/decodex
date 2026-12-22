//! The Work map is a view of saved inputs. It never creates a dependency or runs an Agent.
pub(super) mod layout;

use super::{
	Client, Context, Inspection, Page, WorkCard, WorkMap, color, inspect, relations, status, tabs,
};
use crate::{
	motion::scroll,
	settings,
	work::{body, control, heading, muted, note, tint},
};
use decodex_protocol::work::InputState;
use nsh_core::{
	RevealOptions, ScrollAlignment,
	prelude::{
		Bounds, Element, FluentBuilder, FontWeight, Interactive, Memo, Painter, ParentElement,
		PointerEvents, Points, Styled, View, canvas, computed, dynamic, effect, element_ref,
		global, point, px, rgb, rgba, signal, view,
	},
};

fn toolbar(client: Client, context: Context) -> View {
	let title = computed(move || context.title(client));
	view()
		.flex_row()
		.items_center()
		.flex_none()
		.h(px(38.))
		.px(px(8.))
		.gap(px(12.))
		.child(tabs(false))
		.child(view().flex_1().min_w_0().child(dynamic(move || note(title.get()).truncate())))
		.child(super::add(client))
		.child(relations::dock_actions(client))
}

pub(super) fn panel(client: Client, context: Context) -> View {
	let width = signal(0_f32);
	let height = signal(0_f32);
	let selection = computed(move || {
		if client.surface.get() == crate::Section::Work {
			return client.work_detail.get();
		}
		global::<Inspection>().with(|picked| match picked {
			Inspection::Outcome(id) => Some(id.clone()),
			_ => None,
		})
	});
	view()
		.flex_1()
		.min_w_0()
		.min_h_0()
		.overflow_hidden()
		.child(toolbar(client, context))
		.child(context.pagination())
		.child(
			scroll()
				.flex_1()
				.min_w_0()
				.min_h_0()
				.on_layout(move |b: &Bounds<Points>| {
					width.set(b.size.width.0.round());
					height.set(b.size.height.0.floor());
				})
				.child(dynamic(move || {
					let page = view()
						.w_full()
						.min_w_0()
						.min_h(move || px(height.get()))
						.justify_center()
						.gap(px(6.))
						.pb(px(6.));
					let inset = || view().px(px(16.)).gap(px(5.));
					let data = match context.page.get() {
						Page::Error(message) =>
							return page.child(inset().child(context.error(message))),
						Page::Loading => return page.child(inset().child(note("Reading Work…"))),
						Page::Ready(data) => data,
					};
					let available = width.get();
					if available < 1. {
						return page;
					}
					if data.page.works.is_empty() {
						return page.child(
							inset()
								.child(heading("No saved work here"))
								.child(note(
									"Create a goal or save a reply to track a result. Agent tasks appear in Agents.",
								))
								.child(
									super::actions()
										.child(super::action("New Work…", move || {
											crate::work::keep::create(client)
										})),
								),
						);
					}
					let plan = layout::plan(&data);
					let rows = &data.page.works;
					let mut page = page.when(data.more_links, |v| {
						v.child(inset().child(note(
							"Some links are outside this view. Select a Work to see all its inputs.",
						)))
					});
					for levels in &plan.chains {
						page = page.child(chain(
							client,
							&data,
							levels,
							&plan.edges,
							available,
							selection,
						));
					}
					if !plan.singles.is_empty() {
						let fit = (available - 32.).max(100.);
						let count = ((fit + 10.) / (settings::control_size(154.) + 10.))
							.floor()
							.clamp(1., 6.);
						let w =
							((fit + 10.) / count - 10.).floor().min(settings::control_size(260.));
						page = page.child(
							inset()
								.when(!plan.chains.is_empty(), |v| v.child(note("Other work")))
								.child(view().flex_row().flex_wrap().gap(px(10.)).children(
									plan.singles.iter().map(|&i| {
										card(
											client,
											&rows[i],
											w,
											settings::control_size(68.),
											selection,
										)
									}),
								)),
						);
					}
					page
				})),
		)
}

fn card(client: Client, work: &WorkCard, w: f32, h: f32, selected: Memo<Option<String>>) -> View {
	let id = work.id.clone();
	let key = id.clone();
	let active = computed(move || selected.with(|s| s.as_ref() == Some(&key)));
	let label = status(work);
	let hue = color(work);
	let target = element_ref();
	effect(move || {
		if active.get() {
			target.reveal(RevealOptions::default().horizontal(ScrollAlignment::Nearest));
		}
	});
	view().flex_none().w(px(w)).h(px(h)).element_ref(&target).child(
		control(format!("{} ({label})", work.title), move || inspect(client, &id))
			.flex_1()
			.min_w_0()
			.gap(px(3.))
			.px(px(9.))
			.py(px(4.))
			.transition_colors()
			.duration(|| if settings::reduced_motion() { 0. } else { 125_f32 })
			.ease_out()
			.rounded(px(11.))
			.border_1()
			.border_color(move || {
				if active.get() { rgb(settings::accent()) } else { rgba(muted() << 8 | 0x40) }
			})
			.bg(
				move || {
					if active.get() { rgba(settings::accent() << 8 | 0x18) } else { rgba(tint()) }
				},
			)
			.child(
				body(&work.title)
					.line_height(px(17.))
					.font_weight(FontWeight::MEDIUM)
					.number_of_lines(2),
			)
			.child(
				view()
					.flex_row()
					.items_center()
					.gap(px(6.))
					.child(view().size(px(6.)).rounded_full().flex_none().bg(rgb(hue)))
					.child(
						note(match (w < settings::control_size(165.), work.next) {
							(true, super::WorkNext::Decision) => "Needs you",
							(true, super::WorkNext::Review) => "To assess",
							_ => label,
						})
						.flex_1()
						.min_w_0()
						.truncate(),
					),
			),
	)
}

#[derive(Clone, Copy)]
struct Spot {
	i: usize,
	rank: usize,
	x: f32,
	y: f32,
}

fn chain(
	client: Client,
	map: &WorkMap,
	levels: &[Vec<usize>],
	edges: &[(usize, usize)],
	available: f32,
	selected: Memo<Option<String>>,
) -> impl nsh_core::prelude::IntoElement {
	let ranks = levels.len() as f32;
	let lanes = levels.iter().map(Vec::len).max().unwrap_or(1) as f32;
	let min_card = settings::control_size(120.);
	let horizontal = available >= (min_card + 18.) * ranks.min(3.) + 14.;
	let (columns, rows, dx, dy) = if horizontal {
		let space = (available - 32. - min_card * ranks) / (ranks - 1.).max(1.);
		(ranks, lanes, space.floor().clamp(16., 36.), 12.)
	} else {
		(lanes, ranks, 12., 26.)
	};
	let w = ((available - 32. + dx) / columns - dx)
		.clamp(min_card, settings::control_size(204.))
		.floor();
	let h = settings::control_size(68.);
	let width = (columns * (w + dx) - dx + 32.).max(available);
	let height = rows * (h + dy) - dy + 24.;
	let mut points = vec![];
	for (rank, members) in levels.iter().enumerate() {
		for (lane, &i) in members.iter().enumerate() {
			let minor = (lanes - members.len() as f32) * 0.5 + lane as f32;
			let (col, row) = if horizontal { (rank as f32, minor) } else { (minor, rank as f32) };
			points.push(Spot {
				i,
				rank,
				x: ((width - columns * (w + dx) + dx) * 0.5 + col * (w + dx)).round(),
				y: (12. + row * (h + dy)).round(),
			});
		}
	}
	let paths = edges
		.iter()
		.filter_map(|&(a, b)| {
			let start = *points.iter().find(|p| p.i == a)?;
			let end = *points.iter().find(|p| p.i == b)?;
			Some((start, end, map.page.works[a].id.clone(), map.page.works[b].id.clone()))
		})
		.collect::<Vec<_>>();
	let paths = canvas(move || {
		let mut p = Painter::new();
		let picked = selected.get();
		for (a, b, from, to) in &paths {
			let hot = picked.as_ref().is_some_and(|id| id == from || id == to);
			p = p
				.stroke_color(if hot { rgb(settings::accent()) } else { rgba(muted() << 8 | 0xa5) })
				.line_width(if hot { 1.8 } else { 1.25 });
			let (x, y, u, v) = if horizontal {
				(a.x + w, a.y + h * 0.5, b.x - 3., b.y + h * 0.5)
			} else {
				(a.y + h, a.x + w * 0.5, b.y - 3., b.x + w * 0.5)
			};
			let xy = |x, y| if horizontal { (x, y) } else { (y, x) };
			let pt = |x, y| {
				let (x, y) = xy(x, y);
				point(px(x), px(y))
			};
			let (sx, sy) = xy(x, y);
			p = p.begin_path().move_to(sx, sy);
			if b.rank > a.rank + 1 {
				// Follow an outside lane around any intervening cards.
				let (c, d) = xy(u - 10., 5.);
				p = p
					.bezier_curve_to(pt(x + 10., y), pt(x + 10., 5.), pt(x + 10., 5.))
					.line_to(c, d)
					.bezier_curve_to(pt(u - 10., 5.), pt(u - 10., v), pt(u, v));
			} else {
				let mid = (x + u) * 0.5;
				p = p.bezier_curve_to(pt(mid, y), pt(mid, v), pt(u, v));
			}
			let (x1, y1) = xy(u - 4., v - 3.);
			let (x2, y2) = xy(u, v);
			let (x3, y3) = xy(u - 4., v + 3.);
			p = p.move_to(x1, y1).line_to(x2, y2).line_to(x3, y3).stroke();
		}
		p
	})
	.absolute()
	.inset_0()
	.pointer_events(PointerEvents::None);
	scroll().horizontal().w_full().min_w_0().flex_none().h(px(height)).child(
		view().relative().flex_none().w(px(width)).h(px(height)).child(paths).children(
			points.into_iter().map(|spot| {
				card(client, &map.page.works[spot.i], w, h, selected)
					.absolute()
					.left(px(spot.x))
					.top(px(spot.y))
			}),
		),
	)
}
