use super::{
	Client, Context, Inspection, Page, WorkCard, WorkMap, WorkNext, color, inspect, status, tasks,
};
use crate::{
	settings,
	work::{
		action, actions, body, collaboration, control, evidence, files, group, heading, inputs,
		keep, muted, note, open_work, owner_label, review, rows, tint,
	},
};
use decodex_protocol::work::{InputState, WorkPortfolio};
use nsh_core::prelude::{
	ComponentBuilder, Element, FluentBuilder, FontWeight, ParentElement, Styled, View, computed,
	dynamic, global, px, rgb, rgba, signal, use_context, view, when,
};

pub(super) fn row(title: &str, subtitle: &str, color: u32, press: impl Fn() + 'static) -> View {
	let label = if subtitle.is_empty() { title.into() } else { format!("{title} ({subtitle})") };
	view().min_w_0().child(
		control(label, press)
			.flex_row()
			.items_start()
			.gap(px(7.))
			.px(px(6.))
			.py(px(5.))
			.child(view().size(px(6.)).mt(px(6.)).flex_none().rounded_full().bg(rgb(color)))
			.child(
				view()
					.flex_1()
					.min_w_0()
					.gap(px(1.))
					.child(body(title).number_of_lines(2))
					.when(!subtitle.is_empty(), |v| v.child(note(subtitle).number_of_lines(2))),
			)
			.child(view().mt(px(3.)).child(crate::icon("chevron-right", 11., muted))),
	)
}

fn section(card: &WorkCard) -> &'static str {
	if card.plan.as_ref().is_some_and(|p| !p.started)
		&& matches!(card.next, WorkNext::Saved | WorkNext::Waiting)
	{
		return "Saved plans";
	}
	if card.review_due_on.is_some() {
		return "Needs you";
	}
	match card.next {
		WorkNext::Decision | WorkNext::Inputs | WorkNext::Review => "Needs you",
		WorkNext::Ready => "Ready",
		WorkNext::Assigned => "Assigned",
		WorkNext::Saved => "Saved plans",
		WorkNext::Blocked | WorkNext::Waiting => "Waiting",
		WorkNext::Paused => "Paused",
		WorkNext::Finished => "Finished",
	}
}

pub(super) fn subtitle(card: &WorkCard, map: &WorkMap) -> String {
	if let Some(question) = &card.question {
		return question.clone();
	}
	if let Some(date) = &card.review_due_on {
		return format!("Review due {date}");
	}
	let mut checks = Vec::new();
	let mut waiting = Vec::new();
	let mut downstream = Vec::new();
	let mut changed = false;
	let mut answer_in_use = false;
	for edge in &map.links {
		// An open source can supply an answer. Only a completed source can supply
		// an accepted Result. Do not mistake the answer for completed Work.
		if matches!(card.next, WorkNext::Ready | WorkNext::Assigned | WorkNext::Saved)
			&& edge.input_work_id == card.id
			&& matches!(edge.state, InputState::Checked | InputState::Review)
		{
			answer_in_use = true;
		}
		if edge.input_work_id == card.id
			&& edge.state == InputState::Waiting
			&& let Some(next) = map.page.works.iter().find(|w| w.id == edge.work_id)
		{
			downstream.push(next.title.as_str());
		}
		if edge.work_id == card.id
			&& matches!(edge.state, InputState::Review | InputState::Waiting)
			&& let Some(input) = map.page.works.iter().find(|w| w.id == edge.input_work_id)
		{
			if edge.state == InputState::Review {
				changed |= edge.changed;
				checks.push(input.title.as_str());
			} else {
				waiting.push(input.title.as_str());
			}
		}
	}
	let describe = |verb: &str, titles: &[&str]| match titles {
		[one] => format!("{verb} “{one}”"),
		[a, b] if a.chars().count() + b.chars().count() <= 30 => format!("{verb} “{a}” and “{b}”"),
		_ => format!("{verb} {} inputs", titles.len()),
	};
	if card.next == WorkNext::Inputs && !checks.is_empty() {
		return describe(if changed { "Recheck" } else { "Check" }, &checks);
	}
	if card.next == WorkNext::Waiting && !waiting.is_empty() {
		return describe("Waiting for", &waiting);
	}
	if matches!(card.next, WorkNext::Ready | WorkNext::Assigned | WorkNext::Saved)
		&& !downstream.is_empty()
	{
		return match downstream.as_slice() {
			[one] => format!("Needed by “{one}”"),
			_ => format!("{} items depend on this", downstream.len()),
		};
	}
	if answer_in_use {
		return "Answer recorded".to_owned();
	}
	card.reason
		.as_ref()
		.or(card.resume_condition.as_ref())
		.cloned()
		.unwrap_or_else(|| status(card).to_owned())
}

pub(super) fn waiting_on(card: &WorkCard, map: &WorkMap) -> String {
	match card.next {
		WorkNext::Ready => "Ready to proceed".into(),
		WorkNext::Inputs | WorkNext::Waiting | WorkNext::Decision => subtitle(card, map),
		_ => status(card).into(),
	}
}

fn verb(work: &WorkCard) -> &'static str {
	if work.review_due_on.is_some() && work.next != WorkNext::Decision {
		return "Compare outcome";
	}
	match work.next {
		WorkNext::Decision => "Answer",
		WorkNext::Review => "Review result",
		WorkNext::Inputs => "Review dependency",
		_ => "View details",
	}
}

fn request(client: Client, work: &WorkCard, map: &WorkMap) -> View {
	let id = work.id.clone();
	let action = verb(work);
	let detail = subtitle(work, map);
	let title = work.title.clone();
	let question = work.question.is_some();
	let mut caption = title.clone();
	if let Some(s) = client.snapshot.get()
		&& let Some(project) =
			work.project_id.as_ref().and_then(|id| s.projects.iter().find(|p| &p.id == id))
	{
		caption = format!("{} / {title}", project.name);
	}
	view().min_w_0().child(
		control(format!("{title} ({action})"), move || inspect(client, &id))
			.px(px(9.))
			.py(px(9.))
			.rounded(px(10.))
			.gap(px(5.))
			.bg(rgba(tint()))
			.hover(|v| v.bg(rgba(settings::accent() << 8 | 0x19)))
			.child(if question {
				note(caption).number_of_lines(2)
			} else {
				heading(caption).number_of_lines(2)
			})
			.when(detail != status(work) || question, |v| {
				v.child(if question {
					body(detail).font_weight(FontWeight::MEDIUM).number_of_lines(4)
				} else {
					note(detail).number_of_lines(3)
				})
			})
			.child(
				view()
					.flex_row()
					.items_center()
					.gap(px(4.))
					.pt(px(2.))
					.child(
						body(action)
							.text_color(|| rgb(settings::accent()))
							.font_weight(FontWeight::MEDIUM)
							.flex_1()
							.min_w_0(),
					)
					.child(crate::icon("chevron-right", 11., settings::accent)),
			),
	)
}

fn other(
	client: Client,
	map: &std::rc::Rc<WorkMap>,
	label: &'static str,
	expanded: nsh_core::prelude::Signal<bool>,
) -> Option<View> {
	let count = map.page.works.iter().filter(|w| section(w) == label).count();
	if count == 0 {
		return None;
	}
	let title = format!("{label} ({count})");
	let map = map.clone();
	let head = control(title.clone(), move || expanded.update(|open| *open = !*open))
		.flex_row()
		.items_center()
		.gap(px(5.))
		.px(px(4.))
		.py(px(3.))
		.child(heading(title).flex_1().min_w_0())
		.child(dynamic(move || {
			crate::icon(if expanded.get() { "chevron-down" } else { "chevron-right" }, 11., muted)
		}));
	Some(view().gap(px(2.)).child(head).child(when(expanded, move || {
		view().gap(px(2.)).children(map.page.works.iter().filter(|w| section(w) == label).map(
			|work| {
				let id = work.id.clone();
				let detail = subtitle(work, &map);
				let context = if detail == label {
					client
						.snapshot
						.with(|s| s.as_ref().map(|s| owner_label(s, &work.owner_agent_id)))
						.unwrap_or_default()
				} else {
					detail
				};
				row(&work.title, &context, color(work), move || inspect(client, &id))
			},
		))
	})))
}

fn save(client: Client) -> View {
	actions().child(action("Save reply as Work…", move || {
		if let Some(capture) = keep::capture(client, None, "") {
			client.work_draft.set(Some(capture));
		}
	}))
}

fn link(
	title: &'static str,
	name: &'static str,
	press: impl Fn() + 'static,
) -> impl nsh_core::prelude::IntoElement {
	control(title, press)
		.flex_row()
		.items_center()
		.gap(px(7.))
		.min_h(px(30.))
		.px(px(5.))
		.child(crate::icon(name, 14., muted))
		.child(body(title).flex_1().min_w_0().number_of_lines(1))
		.child(crate::icon("chevron-right", 11., muted))
}

fn shortcuts(client: Client, context: Context) -> View {
	let can_map = computed(move || {
		!super::map_visible(client)
			&& matches!(context.page.get(),Page::Ready(map) if !map.links.is_empty() ||map.more_links)
	});
	let exchanges = computed(move || {
		client.snapshot.with(|s| {
			s.as_ref().is_some_and(|s| {
				s.runtime_source.is_some() || !s.pending_events.is_empty() || s.work_items.len() > 1
			})
		})
	});
	view()
		.flex_none()
		.gap(px(1.))
		.px(px(12.))
		.py(px(8.))
		.border_t_1()
		.border_color(rgba(tint()))
		.child(when(can_map, move || {
			link("View work map", "graph", move || super::show_map(client))
		}))
		.child(when(
			move || {
				client.surface.get() != crate::Section::Work
					|| super::mapping()
					|| client.work_detail.get().is_some()
			},
			move || link("All work", "activity-work", move || crate::work::open_list(client)),
		))
		.child(when(exchanges, || {
			link("Agent messages", "agents", || {
				global::<Inspection>().set(Inspection::Collaboration)
			})
		}))
}

fn close(client: Client) -> View {
	super::relations::dock_button("Close sidebar", move || {
		crate::workspace::toggle_overview(client)
	})
	.child(crate::icon("close", 12., muted))
}

fn queue(client: Client, context: Context, can_save: bool) -> View {
	let Context { waiting, ready, assigned, paused, .. } = context;
	let snapshot = client.snapshot.get().filter(|_| client.surface.get() == crate::Section::Chat);
	let activity =
		snapshot.as_deref().and_then(|s| tasks::entries(client, s, &context.scope.get()));
	let mut pane = view().gap(px(12.));
	let map = match context.page.get() {
		Page::Loading => return pane.child(note("Reading Work…")),
		Page::Error(message) => return pane.child(context.error(message)).children(activity),
		Page::Ready(data) => data,
	};
	if !map.proposals.is_empty() {
		pane = pane.children(map.proposals.iter().map(|plan| super::plans::summary(client, plan)));
	}
	if activity.is_none() && map.page.works.is_empty() && map.proposals.is_empty() {
		let can = can_save;
		return pane.child(
			view()
				.gap(px(7.))
				.px(px(4.))
				.pt(px(6.))
				.child(heading(if can {
					"Keep track of this reply"
				} else {
					"Nothing needs you yet"
				}))
				.child(note(if can {
					"Save the reply to follow up on it or compare it with new evidence."
				} else {
					"Track a goal to see open questions and what’s waiting for you."
				}))
				.when(!can, |v| {
					v.child(actions().child(crate::work::primary("Track a goal…", move || {
						keep::create(client)
					})))
				}),
		);
	}
	let requests = map.page.works.iter().filter(|w| section(w) == "Needs you").collect::<Vec<_>>();
	let mut ids = std::collections::HashSet::new();
	let saved = map
		.page
		.works
		.iter()
		.filter(|w| section(w) == "Saved plans")
		.filter_map(|w| w.plan.as_ref())
		.filter(|p| ids.insert(&p.id))
		.collect::<Vec<_>>();
	if !requests.is_empty() {
		pane = pane.child(
			view().gap(px(7.)).children(requests.into_iter().map(|w| request(client, w, &map))),
		);
	} else if saved.is_empty()
		&& context.cursors.with(Vec::is_empty)
		&& map.page.next_after.is_none()
		&& map.proposals.is_empty()
		&& activity.is_none()
	{
		pane = pane.child(note("No decisions or reviews pending.").px(px(4.)));
	}
	pane.children(activity)
		.children(other(client, &map, "Assigned", assigned))
		.children(other(client, &map, "Waiting", waiting))
		.children(other(client, &map, "Ready", ready))
		.children(other(client, &map, "Paused", paused))
		.when(!saved.is_empty(), |v| {
			v.child(
				view()
					.gap(px(4.))
					.child(heading("Saved plans"))
					.children(saved.iter().map(|plan| super::plans::link(client, plan))),
			)
		})
}

pub(in crate::work) fn overview(client: Client) -> View {
	let Some(context) = use_context::<Context>() else { return collaboration(client) };
	let title = computed(move || context.title(client));
	let can_save = computed(move || keep::can_capture(client));
	let observations = use_context::<crate::islands::Observations>();
	let citations = computed(move || {
		if client.surface.get() == crate::Section::Work {
			return None;
		}
		let id = client.selected.get()?;
		let snapshot = client.snapshot.get()?;
		let item = snapshot.work_items.iter().find(|i| i.id == id)?;
		let thread = item.codex_thread_id.as_ref()?;
		let paths = observations?.0.with(|map| Some(map.get(thread)?.citations.clone()))?;
		Some(paths)
	});
	view()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.child(
			view()
				.flex_row()
				.items_center()
				.gap(px(4.))
				.px(px(13.))
				.pt(px(10.))
				.pb(px(9.))
				.flex_none()
				.child(
					view()
						.flex_1()
						.gap(px(1.))
						.min_w_0()
						.child(body("Up next").text_size(px(14.)).font_weight(FontWeight::SEMIBOLD))
						.child(dynamic(move || {
							let scope = title.get();
							(scope != "All work").then(|| note(scope).truncate())
						})),
				)
				.child(when(
					move || !matches!(context.scope.get(), super::WorkScope::Plan(_)),
					move || super::add(client),
				))
				.child(close(client)),
		)
		.child(when(move || !super::map_visible(client), move || context.pagination()))
		.child(
			view().flex_1().min_h_0().px(px(12.)).child(rows(
				view()
					.gap(px(12.))
					.child(dynamic(move || queue(client, context, can_save.get())))
					.child(when(can_save, move || save(client)))
					.child(dynamic(move || {
						let paths = citations.get()?;
						if paths.is_empty() {
							return None;
						}
						Some(
							group().child(heading("Cited files")).children(
								paths
									.iter()
									.map(|p| files::reference(client, &p.to_string_lossy(), None)),
							),
						)
					})),
			)),
		)
		.child(shortcuts(client, context))
}

pub(in crate::work) fn selected(client: Client, id: String, trail: Vec<String>) -> View {
	let target = trail.last().cloned();
	let context = use_context::<Context>();
	let title = computed(move || {
		let Some(prior) = target.as_ref() else { return "Up next".to_owned() };
		if let Some(context) = context
			&& let Page::Ready(map) = context.page.get()
			&& let Some(w) = map.page.works.iter().find(|w| w.id == *prior)
		{
			return w.title.clone();
		}
		"Back".into()
	});
	let back = control(
		move || format!("Back to {}", title.get()),
		move || global::<Inspection>().set(super::previous(trail.clone())),
	)
	.flex_row()
	.flex_1()
	.min_w_0()
	.items_center()
	.px(px(4.))
	.gap(px(5.))
	.child(crate::icon("chevron-left", 12., muted))
	.child(dynamic(move || note(title.get()).flex_1().min_w_0().truncate()));
	view()
		.flex_1()
		.min_w_0()
		.min_h_0()
		.child(
			view()
				.flex_row()
				.items_center()
				.flex_none()
				.gap(px(5.))
				.px(px(12.))
				.py(px(7.))
				.child(back)
				.child(close(client)),
		)
		.child(view().flex_1().min_h_0().px(px(16.)).child(evidence::preview(client, id)))
}

pub(in crate::work) fn preview(client: Client, data: &WorkPortfolio) -> View {
	let Some(work) = data.works.first() else {
		return view().child(note("This Work is unavailable."));
	};
	let id = work.id.clone();
	let owner = work.owner_agent_id.clone();
	let snapshot = client.snapshot.get_untracked();
	let mut page = view()
		.gap(px(8.))
		.child(
			body(&work.title).text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).selectable(true),
		)
		.when_some(data.next, |v, next| {
			v.child(
				note(crate::work::list::status(next, work.state))
					.text_color(|| rgb(settings::accent())),
			)
		})
		.when_some(snapshot, |v, s| {
			let project =
				work.project_id.as_ref().and_then(|id| s.projects.iter().find(|p| p.id == *id));
			let owner = owner_label(&s, &owner);
			let caption =
				project.map_or_else(|| owner.clone(), |p| format!("{} / {}", p.name, owner));
			v.child(
				view()
					.flex_row()
					.items_center()
					.gap(px(5.))
					.min_w_0()
					.child(crate::cloudlet::portrait(work.owner_agent_id.clone(), 19.))
					.child(note(caption).flex_1().min_w_0().number_of_lines(2)),
			)
		})
		.when_some(
			data.plan.as_ref().filter(
				|label| !matches!(super::current_scope(),super::WorkScope::Plan(id) if id==label.id),
			),
			|v, label| v.child(super::plans::link(client, label)),
		)
		.children(review::current(client, work, data))
		.when_some(work.reason.as_ref(), |v, why| v.child(body(why).selectable(true)))
		.when_some(work.resume_condition.as_ref(), |v, when| v.child(note(when).selectable(true)));
	if data.review_points.iter().any(|r| r.due) {
		page = page.children(crate::work::feedback::pending(client, work, data, true));
	} else {
		page = page.children(crate::work::assessment::preview(client, work, data));
	}
	let page = dependencies(client, work, data, page);

	page.child(
		group()
			.child(heading("What counts as done"))
			.child(body(&work.requirements.criteria).selectable(true)),
	)
	.when(work.user_hold, |v| v.child(note("Paused. Running tasks can still return results.")))
	.children(inputs::add_input(client, work, data))
	.child(
		group().child(
			actions()
				.child(action(
					if data.next == Some(WorkNext::Review) {
						"Review in Work"
					} else {
						"Open in Work"
					},
					move || {
						if client.surface.get_untracked() == crate::Section::Work {
							crate::workspace::toggle_overview(client);
						}
						open_work(client, id.clone());
					},
				))
				.child(action("Discuss with owner", move || client.open(owner.clone())))
				.when_some(
					evidence::hold_action(work)
						.filter(|_| work.user_hold || data.plan.as_ref().is_none_or(|p| p.started)),
					|v, change| {
						let label = if work.user_hold { "Resume Work" } else { "Pause Work" };
						v.child(
							action(label, move || client.action(change.clone()))
								.disabled(move || client.busy.get()),
						)
					},
				),
		),
	)
}

fn dependencies(
	client: Client,
	work: &decodex_protocol::work::Work,
	data: &WorkPortfolio,
	mut page: View,
) -> View {
	let context = use_context::<Context>();
	let checking = signal(inputs::pending(&data.links));
	for (label, downstream, reference) in [
		("Depends on", false, false),
		("Needed by", true, false),
		("References", false, true),
		("Referenced by", true, true),
	] {
		let mut links = data
			.links
			.iter()
			.filter(|l| {
				l.downstream == downstream && (l.state == InputState::Reference) == reference
			})
			.peekable();
		if links.peek().is_none() {
			continue;
		}
		page = page.child(group().child(heading(label)).children(links.map(|link| {
			let next = link.related_work_id.clone();
			let p = settings::palette();
			let color = match link.state {
				InputState::Review => p.amber,
				InputState::Waiting => p.status_warning,
				InputState::Checked => p.status_success,
				InputState::Reference => p.text_muted,
			};
			if !link.downstream && link.state == InputState::Review && !work.user_hold {
				let id = link.id.clone();
				let key = id.clone();
				let open = computed(move || checking.with(|v| v.as_ref() == Some(&key)));
				let link = link.clone();
				let work = work.clone();
				let title = link.related_title.clone();
				let toggle = control(format!("{title} ({})", inputs::status(&link)), move || {
					checking.set((!open.get_untracked()).then(|| id.clone()))
				})
				.flex_row()
				.items_center()
				.gap(px(6.))
				.child(body(title).flex_1().min_w_0().number_of_lines(2))
				.child(dynamic(move || {
					crate::icon(
						if open.get() { "chevron-down" } else { "chevron-right" },
						11.,
						muted,
					)
				}));
				return view()
					.gap(px(4.))
					.child(toggle)
					.when(link.changed_feedback_id.is_some(), |v| {
						v.child(note("Check new evidence"))
					})
					.child(when(open, move || {
						view().gap(px(6.)).children(inputs::review(client, &work, &link)).child(
							actions().child(action("View source", {
								let id = next.clone();
								move || super::follow(&id)
							})),
						)
					}));
			}
			let checked = data.input_checks.iter().find(|c| {
				c.link_id == link.id && link.state == InputState::Checked && !link.downstream
			});
			if let Some(check) = checked {
				return view()
					.gap(px(2.))
					.child(row(&link.related_title, "Checked", color, move || super::follow(&next)))
					.child(body(&check.assessment).selectable(true).pl(px(19.)));
			}
			if link.state == InputState::Waiting
				&& !link.downstream
				&& let Some(context) = context
			{
				let title = link.related_title.clone();
				let fallback = inputs::status(link);
				return view().child(dynamic(move || {
					let id = next.clone();
					let detail = match context.page.get() {
						Page::Ready(map) => map
							.page
							.works
							.iter()
							.find(|w| w.id == next)
							.map(|work| waiting_on(work, &map)),
						_ => None,
					};
					row(&title, detail.as_deref().unwrap_or(fallback), color, move || {
						super::follow(&id)
					})
				}));
			}
			row(&link.related_title, inputs::status(link), color, move || super::follow(&next))
		})));
	}
	page
}
