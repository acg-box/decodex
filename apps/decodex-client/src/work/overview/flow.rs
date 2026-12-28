//! The Work map is a view of saved inputs. It never creates a dependency or runs an Agent.
pub(super) mod layout;

use super::{Client, Context, Inspection, Page, WorkCard, WorkMap, color, inspect, status};
use crate::{
	motion::scroll,
	settings,
	work::{
		body, control, disclosure_with, heading,
		list::{Group, group},
		muted, note, tint,
	},
};
use decodex_protocol::work::InputState;
use nsh_core::{
	RevealOptions, ScrollAlignment,
	prelude::{
		Bounds, ComponentBuilder, Element, FluentBuilder, FontWeight, Interactive, Memo, Painter,
		ParentElement, PointerEvents, Points, Styled, View, canvas, computed, dynamic, effect,
		element_ref, global, point, px, rgb, rgba, signal, view,
	},
};

pub(super) fn panel(client: Client, context: Context) -> View {
	let width = signal(0_f32);
	let height = signal(0_f32);
	let [completed, cancelled] = context.map_history;
	let selection = computed(move || {
		global::<Inspection>().with(|picked| match picked {
			Inspection::Outcome { id, .. } => Some(id.clone()),
			_ => None,
		})
	});
	view().flex_1().min_w_0().min_h_0().overflow_hidden().child(context.pagination()).child(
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
				let inset = || view().px(px(6.)).gap(px(5.));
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
					let action = if crate::work::keep::can_create(client) {
						super::action("New Work…", move || crate::work::keep::create(client))
					} else {
						super::action("Work list", super::list_view)
					};
					return page.child(
						inset()
							.child(heading("No saved work here"))
							.child(super::actions().child(action)),
					);
				}
				let plan = layout::plan(&data);
				let mut page = page.justify_start().when(data.more_links, |v| {
					v.child(inset().child(note(
						"Some links are outside this view. Select an item to see all its inputs.",
					)))
				});
				for levels in &plan.chains {
					page =
						page.child(chain(client, &data, levels, &plan.edges, available, selection));
				}
				let (current, past) =
					standalone(&data.page.works, plan.singles, !plan.chains.is_empty());
				let grid = move |map: &WorkMap, ids: &[usize]| {
					let fit = (available - 12.).max(1.);
					let columns = ((fit + 10.) / (settings::control_size(192.) + 10.))
						.floor()
						.clamp(1., ids.len().min(4) as f32);
					let w = ((fit + 10.) / columns - 10.).floor().min(settings::control_size(320.));
					view().flex_row().flex_wrap().items_stretch().gap(px(10.)).children(
						ids.iter().map(|&i| card(client, &map.page.works[i], w, None, selection)),
					)
				};
				if !current.is_empty() {
					page = page.child(
						inset()
							.when(!plan.chains.is_empty(), |v| v.child(note("Other work")))
							.child(grid(&data, &current)),
					);
				}
				let (done, cancelled_items) = past
					.split_at(past.partition_point(|&i| group(&data.page.works[i]) == Group::Done));
				for (kind, ids, open) in
					[(Group::Done, done, completed), (Group::Cancelled, cancelled_items, cancelled)]
				{
					if ids.is_empty() {
						continue;
					}
					let label = format!("{} ({})", kind.heading(), ids.len());
					// The inspector can navigate to a folded card. Keep the selection visible
					// when it does, without rebuilding the grid for every click.
					let hidden: Vec<_> =
						ids.iter().map(|&i| data.page.works[i].id.clone()).collect();
					effect(move || {
						if selection.with(|id| id.as_ref().is_some_and(|id| hidden.contains(id))) {
							open.set(true);
						}
					});
					let ids = ids.to_vec();
					let map = data.clone();
					page = page.child(
						inset().child(disclosure_with(label, open, move || grid(&map, &ids))),
					);
				}
				page
			})),
	)
}

// Never fold an endpoint of a dependency, a due review or an entire page of history.
fn standalone(
	rows: &[WorkCard],
	mut singles: Vec<usize>,
	linked: bool,
) -> (Vec<usize>, Vec<usize>) {
	singles.sort_by_key(|&i| group(&rows[i]));
	let split =
		singles.partition_point(|&i| !matches!(group(&rows[i]), Group::Done | Group::Cancelled));
	let past = if linked || split > 0 { singles.split_off(split) } else { vec![] };
	(singles, past)
}

fn standalone_detail(work: &WorkCard) -> Option<&str> {
	[work.question.as_deref(), work.resume_condition.as_deref(), work.reason.as_deref()]
		.into_iter()
		.flatten()
		.map(str::trim)
		.find(|text| {
			let value = text.trim_end_matches(['.', '。']);
			!value.is_empty()
				&& !value.eq_ignore_ascii_case(work.title.trim().trim_end_matches(['.', '。']))
				&& !value.eq_ignore_ascii_case(status(work))
		})
}

fn card(
	client: Client,
	work: &WorkCard,
	w: f32,
	linked_height: Option<f32>,
	selected: Memo<Option<String>>,
) -> View {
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
	let frame = view().flex_none().w(px(w)).element_ref(&target);
	let date = work.accepted_at_micros.filter(|_| w >= settings::control_size(192.));
	let project = if date.is_none()
		&& w >= settings::control_size(208.)
		&& work.project_id.is_some()
		&& matches!(super::current_scope(), super::WorkScope::All)
	{
		client.snapshot.with_untracked(|s| crate::work::list::context(s.as_ref()?, work))
	} else {
		None
	};
	let button = control(format!("{} ({label})", work.title), move || inspect(client, &id));
	// Linked cards have fixed connector positions. In a standalone row, let NSH
	// size all cards to the tallest title and excerpt without measuring text twice.
	let (frame, button, detail) = if let Some(h) = linked_height {
		(frame.h(px(h)), button.flex_1().py(px(4.)), None)
	} else {
		(
			frame.min_h(px(settings::control_size(68.))),
			button.flex_auto().py(px(8.)).justify_between(),
			standalone_detail(work),
		)
	};
	frame.child(
		button
			.when_some(detail, |b, text| b.accessibility_description(text.to_owned()))
			.min_w_0()
			.gap(px(3.))
			.px(px(9.))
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
			.when_some(detail, |b, text| {
				b.child(note(text.replace(['\n', '\r'], " ")).number_of_lines(2))
			})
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
					)
					.when_some(date, |v, at| {
						v.child(note(crate::catalog::day(at)).number_of_lines(1))
					})
					.when_some(project, |v, label| {
						v.child(note(label).max_w(px(w * 0.4)).truncate())
					}),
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
				card(client, &map.page.works[spot.i], w, Some(h), selected)
					.absolute()
					.left(px(spot.x))
					.top(px(spot.y))
			}),
		),
	)
}

#[cfg(test)]
mod tests {
	use super::{
		super::{WorkNext, tests::card},
		WorkMap, layout, standalone, standalone_detail,
	};
	use decodex_protocol::work::{InputState, WorkDependency, WorkState};

	#[test]
	fn standalone_cards_prefer_the_resume_condition_without_repeating_the_title_or_status() {
		let mut item = card("Confirm lodging", WorkNext::Blocked);
		item.reason = Some("The hotel is fully booked.".into());
		item.resume_condition = Some(" Choose a different date. ".into());
		assert_eq!(standalone_detail(&item), Some("Choose a different date."));
		for duplicate in ["  ", "Confirm lodging", "blocked.", "Blocked"] {
			item.resume_condition = Some(duplicate.into());
			assert_eq!(standalone_detail(&item), Some("The hotel is fully booked."));
		}
		item.reason = None;
		assert_eq!(standalone_detail(&item), None);
		item.next = WorkNext::Decision;
		item.question = Some("Which date works for you?".into());
		assert_eq!(standalone_detail(&item), Some("Which date works for you?"));
	}

	#[test]
	fn the_map_only_folds_past_work_outside_the_chain() {
		let mut map = WorkMap::default();
		let completed = |title: &str| {
			let mut work = card(title, WorkNext::Finished);
			work.state = WorkState::Completed;
			work
		};
		map.page.works = vec![
			completed("Last trip"),
			completed("Tickets"),
			card("Itinerary", WorkNext::Ready),
			card("Accommodation", WorkNext::Blocked),
			completed("Check transport prices"),
			card("Flights", WorkNext::Decision),
		];
		map.page.works[4].review_due_on = Some("2026-10-01".into());
		map.links.push(WorkDependency {
			input_work_id: "Tickets".into(),
			work_id: "Itinerary".into(),
			state: InputState::Checked,
			changed: false,
		});
		let plan = layout::plan(&map);
		assert_eq!(plan.chains, [vec![vec![1], vec![2]]]);
		assert_eq!(standalone(&map.page.works, plan.singles, true), (vec![4, 5, 3], vec![0]));
	}

	#[test]
	fn a_page_without_links_shows_blockers_before_the_finished_items() {
		let rows = (0..25)
			.map(|i| {
				let mut item = card(&format!("Travel option {i}"), WorkNext::Finished);
				item.state = WorkState::Completed;
				if matches!(i, 2 | 8 | 23) {
					item.state = WorkState::Blocked;
					item.next = WorkNext::Blocked;
				}
				item
			})
			.collect::<Vec<_>>();
		let (current, past) = standalone(&rows, (0..rows.len()).collect(), false);
		assert_eq!(current, [2, 8, 23]);
		assert_eq!(past.len(), 22);
		assert!(past.iter().all(|&i| rows[i].state == WorkState::Completed));
	}

	#[test]
	fn a_history_only_page_has_visible_cards_even_without_dependencies() {
		let mut done = card("Bookings", WorkNext::Finished);
		done.state = WorkState::Completed;
		let mut cancelled = card("Tour", WorkNext::Finished);
		cancelled.state = WorkState::Cancelled;
		assert_eq!(standalone(&[cancelled, done], vec![0, 1], false), (vec![1, 0], vec![]));
	}
}
