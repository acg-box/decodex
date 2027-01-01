//! The Work map is a view of saved inputs. It never creates a dependency or runs an Agent.
pub(super) mod layout;

use nsh_core::{
	RevealOptions, ScrollAlignment,
	prelude::{
		self, Bounds, ComponentBuilder, Element, FluentBuilder, FontWeight, Interactive,
		IntoElement, Memo, Painter, ParentElement, PointerEvents, Points, Signal, Styled, View,
	},
};

use crate::{
	catalog, motion, settings,
	work::{
		self, list,
		list::Group,
		overview,
		overview::{Client, Context, Inspection, Page, WorkCard, WorkMap, WorkNext},
	},
};
use decodex_protocol::work::InputState;

#[derive(Clone, Copy)]
struct Spot {
	i: usize,
	rank: usize,
	x: f32,
	y: f32,
}

pub(super) fn panel(client: Client, context: Context) -> View {
	let width = prelude::signal(0_f32);
	let height = prelude::signal(0_f32);
	let [completed, cancelled] = context.map_history;
	let selection = prelude::computed(move || {
		prelude::global::<Inspection>().with(|picked| match picked {
			Inspection::Outcome { id, .. } => Some(id.clone()),
			_ => None,
		})
	});

	prelude::view()
		.flex_1()
		.min_w_0()
		.min_h_0()
		.overflow_hidden()
		.child(context.pagination())
		.child(
			motion::scroll()
				.flex_1()
				.min_w_0()
				.min_h_0()
				.on_layout(move |b: &Bounds<Points>| {
					width.set(b.size.width.0.round());
					height.set(b.size.height.0.floor());
				})
				.child(prelude::dynamic(move || {
					let page = prelude::view()
						.w_full()
						.min_w_0()
						.min_h(move || prelude::px(height.get()))
						.justify_center()
						.gap(prelude::px(6.))
						.pb(prelude::px(6.));
					let inset = || prelude::view().px(prelude::px(6.)).gap(prelude::px(5.));
					let data = match context.page.get() {
						Page::Error(message) =>
							return page.child(inset().child(context.error(message))),
						Page::Loading =>
							return page.child(inset().child(work::note("Loading tasks…"))),
						Page::Ready(data) => data,
					};
					let available = width.get();

					if available < 1. {
						return page;
					}
					if data.page.works.is_empty() {
						return page.child(inset().child(work::heading("No tasks to map")));
					}

					let plan = layout::plan(&data);
					let mut page = page.justify_start();

					if let Some(note) = link_note(&data) {
						page = page.child(inset().child(work::note(note)));
					}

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

					let (current, past) =
						standalone(&data.page.works, plan.singles, !plan.chains.is_empty());
					let grid = move |map: &WorkMap, ids: &[usize]| {
						task_grid(client, map, ids, available, selection)
					};

					if !current.is_empty() {
						page = page.child(
							inset()
								.when(!plan.chains.is_empty(), |v| {
									v.child(work::note("Other tasks"))
								})
								.child(grid(&data, &current)),
						);
					}

					let (done, cancelled_items) = past.split_at(
						past.partition_point(|&i| list::group(&data.page.works[i]) == Group::Done),
					);

					for (kind, ids, open) in [
						(Group::Done, done, completed),
						(Group::Cancelled, cancelled_items, cancelled),
					] {
						if ids.is_empty() {
							continue;
						}

						let label = format!("{} ({})", kind.heading(), ids.len());

						reveal_selection(&data, ids, selection, open);

						let ids = ids.to_vec();
						let map = data.clone();

						page = page.child(inset().child(work::disclosure_with(
							label,
							open,
							move || grid(&map, &ids),
						)));
					}

					page
				})),
		)
}

fn link_note(data: &WorkMap) -> Option<&'static str> {
	if data.more_links {
		Some("Some links are outside this view. Select a task to see all its inputs.")
	} else if data.links.is_empty() && data.page.works.len() > 1 {
		Some("No dependencies between these tasks.")
	} else {
		None
	}
}

fn reveal_selection(
	data: &WorkMap,
	ids: &[usize],
	selection: Memo<Option<String>>,
	open: Signal<bool>,
) {
	// The inspector can navigate to a folded card. Keep the selection visible
	// when it does, without rebuilding the grid for every click.
	let hidden: Vec<_> = ids.iter().map(|&i| data.page.works[i].id.clone()).collect();

	prelude::effect(move || {
		if selection.with(|id| id.as_ref().is_some_and(|id| hidden.contains(id))) {
			open.set(true);
		}
	});
}

fn task_grid(
	client: Client,
	map: &WorkMap,
	ids: &[usize],
	available: f32,
	selection: Memo<Option<String>>,
) -> View {
	let fit = (available - 12.).max(1.);
	let columns = ((fit + 10.) / (settings::control_size(192.) + 10.))
		.floor()
		.clamp(1., ids.len().min(4) as f32);
	let w = ((fit + 10.) / columns - 10.).floor().min(settings::control_size(320.));

	prelude::view()
		.flex_row()
		.flex_wrap()
		.items_stretch()
		.gap(prelude::px(10.))
		.children(ids.iter().map(|&i| card(client, &map.page.works[i], w, None, selection)))
}

// Never fold an endpoint of a dependency, a due review or an entire page of history.
fn standalone(
	rows: &[WorkCard],
	mut singles: Vec<usize>,
	linked: bool,
) -> (Vec<usize>, Vec<usize>) {
	singles.sort_by_key(|&i| list::group(&rows[i]));

	let split = singles
		.partition_point(|&i| !matches!(list::group(&rows[i]), Group::Done | Group::Cancelled));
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
				&& !value.eq_ignore_ascii_case(overview::status(work))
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
	let active = prelude::computed(move || selected.with(|s| s.as_ref() == Some(&key)));
	let label = overview::status(work);
	let hue = overview::color(work);
	let target = prelude::element_ref();

	prelude::effect(move || {
		if active.get() {
			target.reveal(RevealOptions::default().horizontal(ScrollAlignment::Nearest));
		}
	});

	let frame = prelude::view().flex_none().w(prelude::px(w)).element_ref(&target);
	let project = if w >= settings::control_size(192.)
		&& work.project_id.is_some()
		&& matches!(super::current_scope(), super::WorkScope::All)
	{
		client.snapshot.with_untracked(|s| list::context(s.as_ref()?, work))
	} else {
		None
	};
	let date =
		work.accepted_at_micros.filter(|_| project.is_none() && w >= settings::control_size(192.));
	let caption = project
		.as_ref()
		.map_or_else(|| work.title.clone(), |name| format!("{name} / {}", work.title));
	let button =
		work::control(format!("{caption} ({label})"), move || overview::inspect(client, &id));
	// Linked cards have fixed connector positions. In a standalone row, let NSH
	// size all cards to the tallest title and excerpt without measuring text twice.
	let (frame, button, detail) = if let Some(h) = linked_height {
		(frame.h(prelude::px(h)), button.flex_1().py(prelude::px(4.)), None)
	} else {
		(
			frame.min_h(prelude::px(settings::control_size(68.))),
			button.flex_auto().py(prelude::px(8.)).justify_between(),
			standalone_detail(work),
		)
	};

	frame.child(
		button
			.when_some(detail, |b, text| b.accessibility_description(text.to_owned()))
			.min_w_0()
			.gap(prelude::px(3.))
			.px(prelude::px(9.))
			.transition_colors()
			.duration(|| if settings::reduced_motion() { 0. } else { 125_f32 })
			.ease_out()
			.rounded(prelude::px(11.))
			.border_1()
			.border_color(move || {
				if active.get() {
					prelude::rgb(settings::accent())
				} else {
					prelude::rgba(work::muted() << 8 | 0x40)
				}
			})
			.bg(move || {
				if active.get() {
					prelude::rgba(settings::accent() << 8 | 0x18)
				} else {
					prelude::rgba(work::tint())
				}
			})
			.child(
				work::body(&work.title)
					.line_height(prelude::px(17.))
					.font_weight(FontWeight::MEDIUM)
					.number_of_lines(2),
			)
			.when_some(detail, |b, text| {
				b.child(work::note(text.replace(['\n', '\r'], " ")).number_of_lines(2))
			})
			.child(
				prelude::view()
					.flex_row()
					.items_center()
					.gap(prelude::px(6.))
					.child(
						prelude::view()
							.size(prelude::px(6.))
							.rounded_full()
							.flex_none()
							.bg(prelude::rgb(hue)),
					)
					.child(
						work::note(match (w < settings::control_size(165.), work.next) {
							(true, WorkNext::Decision) => "Needs you",
							(true, WorkNext::Review) => "To assess",
							_ => label,
						})
						.flex_1()
						.min_w_0()
						.truncate(),
					)
					.when_some(date, |v, at| {
						v.child(work::note(catalog::day(at)).number_of_lines(1))
					})
					.when_some(project, |v, label| {
						v.child(work::note(label).max_w(prelude::px(w * 0.4)).truncate())
					}),
			),
	)
}

fn chain(
	client: Client,
	map: &WorkMap,
	levels: &[Vec<usize>],
	edges: &[(usize, usize)],
	available: f32,
	selected: Memo<Option<String>>,
) -> impl IntoElement {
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
	let paths = prelude::canvas(move || {
		let mut p = Painter::new();
		let picked = selected.get();

		for (a, b, from, to) in &paths {
			let hot = picked.as_ref().is_some_and(|id| id == from || id == to);

			p = p
				.stroke_color(if hot {
					prelude::rgb(settings::accent())
				} else {
					prelude::rgba(work::muted() << 8 | 0xa5)
				})
				.line_width(if hot { 1.8 } else { 1.25 });

			let (x, y, u, v) = if horizontal {
				(a.x + w, a.y + h * 0.5, b.x - 3., b.y + h * 0.5)
			} else {
				(a.y + h, a.x + w * 0.5, b.y - 3., b.x + w * 0.5)
			};
			let xy = |x, y| if horizontal { (x, y) } else { (y, x) };
			let pt = |x, y| {
				let (x, y) = xy(x, y);

				prelude::point(prelude::px(x), prelude::px(y))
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

	motion::scroll().horizontal().w_full().min_w_0().flex_none().h(prelude::px(height)).child(
		prelude::view()
			.relative()
			.flex_none()
			.w(prelude::px(width))
			.h(prelude::px(height))
			.child(paths)
			.children(points.into_iter().map(|spot| {
				card(client, &map.page.works[spot.i], w, Some(h), selected)
					.absolute()
					.left(prelude::px(spot.x))
					.top(prelude::px(spot.y))
			})),
	)
}

#[cfg(test)]
mod tests {
	use crate::work::overview::{
		WorkNext,
		flow::{self, WorkMap, layout},
		tests,
	};
	use decodex_protocol::work::{InputState, WorkDependency, WorkState};

	#[test]
	fn standalone_cards_prefer_the_resume_condition_without_repeating_the_title_or_status() {
		let mut item = tests::card("Confirm lodging", WorkNext::Blocked);

		item.reason = Some("The hotel is fully booked.".into());
		item.resume_condition = Some(" Choose a different date. ".into());

		assert_eq!(flow::standalone_detail(&item), Some("Choose a different date."));

		for duplicate in ["  ", "Confirm lodging", "blocked.", "Blocked"] {
			item.resume_condition = Some(duplicate.into());

			assert_eq!(flow::standalone_detail(&item), Some("The hotel is fully booked."));
		}

		item.reason = None;

		assert_eq!(flow::standalone_detail(&item), None);

		item.next = WorkNext::Decision;
		item.question = Some("Which date works for you?".into());

		assert_eq!(flow::standalone_detail(&item), Some("Which date works for you?"));
	}

	#[test]
	fn the_map_only_folds_past_work_outside_the_chain() {
		let mut map = WorkMap::default();
		let completed = |title: &str| {
			let mut work = tests::card(title, WorkNext::Finished);

			work.state = WorkState::Completed;

			work
		};

		map.page.works = vec![
			completed("Last trip"),
			completed("Tickets"),
			tests::card("Itinerary", WorkNext::Ready),
			tests::card("Accommodation", WorkNext::Blocked),
			completed("Check transport prices"),
			tests::card("Flights", WorkNext::Decision),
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
		assert_eq!(flow::standalone(&map.page.works, plan.singles, true), (vec![4, 5, 3], vec![0]));
	}

	#[test]
	fn a_page_without_links_shows_blockers_before_the_finished_items() {
		let rows = (0..25)
			.map(|i| {
				let mut item = tests::card(&format!("Travel option {i}"), WorkNext::Finished);

				item.state = WorkState::Completed;

				if matches!(i, 2 | 8 | 23) {
					item.state = WorkState::Blocked;
					item.next = WorkNext::Blocked;
				}

				item
			})
			.collect::<Vec<_>>();
		let (current, past) = flow::standalone(&rows, (0..rows.len()).collect(), false);

		assert_eq!(current, [2, 8, 23]);
		assert_eq!(past.len(), 22);
		assert!(past.iter().all(|&i| rows[i].state == WorkState::Completed));
	}

	#[test]
	fn a_history_only_page_has_visible_cards_even_without_dependencies() {
		let mut done = tests::card("Bookings", WorkNext::Finished);

		done.state = WorkState::Completed;

		let mut cancelled = tests::card("Tour", WorkNext::Finished);

		cancelled.state = WorkState::Cancelled;

		assert_eq!(flow::standalone(&[cancelled, done], vec![0, 1], false), (vec![1, 0], vec![]));
	}
}
