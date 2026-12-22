use super::{
	Client, Context, Inspection, Page, WorkCard, WorkMap, WorkNext, color, inspect, status, tasks,
};
use crate::{
	settings,
	work::{
		action, actions, body, collaboration, control, evidence, files, group, heading, inputs,
		keep, muted, note, open_work, owner_label, reference_header, reset_inspector, review, rows,
		tint,
	},
};
use decodex_protocol::work::{InputState, WorkPortfolio};
use nsh_core::prelude::{
	Element, FluentBuilder, FontWeight, ParentElement, Styled, View, computed, dynamic, global, px,
	rgb, rgba, signal, use_context, view, when,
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
	if card.review_due_on.is_some() {
		return "Needs you";
	}
	match card.next {
		WorkNext::Decision | WorkNext::Inputs | WorkNext::Review => "Needs you",
		WorkNext::Ready => "Ready",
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
	for edge in &map.links {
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
	if card.next == WorkNext::Ready && !downstream.is_empty() {
		return match downstream.as_slice() {
			[one] => format!("Needed by “{one}”"),
			_ => format!("{} items depend on this", downstream.len()),
		};
	}
	card.reason
		.as_ref()
		.or(card.resume_condition.as_ref())
		.cloned()
		.unwrap_or_else(|| status(card).to_owned())
}

fn stack(client: Client, map: &WorkMap, label: &'static str) -> Option<View> {
	let items = map.page.works.iter().filter(|w| section(w) == label).collect::<Vec<_>>();
	if items.is_empty() {
		return None;
	}
	let snapshot = client.snapshot.get();
	let same_owner = items.len() > 1
		&& items.iter().all(|w| {
			w.project_id == items[0].project_id && w.owner_agent_id == items[0].owner_agent_id
		});
	Some(view().gap(px(2.)).child(heading(label)).children(items.into_iter().map(|work| {
		let id = work.id.clone();
		let mut detail = subtitle(work, map);
		if detail == label && same_owner {
			detail.clear();
		} else if detail == label
			&& let Some(s) = &snapshot
		{
			detail = match work
				.project_id
				.as_ref()
				.and_then(|id| s.projects.iter().find(|p| p.id == *id))
			{
				Some(project) => format!("Project: {}", project.name),
				None => format!("Owner: {}", owner_label(s, &work.owner_agent_id)),
			};
		}
		row(&work.title, &detail, color(work), move || inspect(client, &id))
	})))
}

fn save(client: Client) -> View {
	actions().child(action("Save reply as Work…", move || {
		if let Some(capture) = keep::capture(client, None, "") {
			client.work_draft.set(Some(capture));
		}
	}))
}

fn shortcuts(client: Client) -> View {
	let link = |title: &'static str, name: &'static str, click: fn(Client)| {
		control(title, move || click(client))
			.flex_row()
			.items_center()
			.gap(px(8.))
			.min_h(px(30.))
			.px(px(6.))
			.child(crate::icon(name, 14., muted))
			.child(body(title).flex_1().min_w_0().number_of_lines(1))
			.child(crate::icon("chevron-right", 12., muted))
	};
	view()
		.flex_none()
		.gap(px(1.))
		.px(px(10.))
		.py(px(8.))
		.border_t_1()
		.border_color(rgba(tint()))
		.child(link("Work list", "activity-work", crate::work::open_list))
		.child(link("Collaboration", "agents", |_| {
			global::<Inspection>().set(Inspection::Collaboration)
		}))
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
		.child(dynamic(move || {
			reference_header(title.get(), None::<fn()>).child(super::add(client))
		}))
		.child(when(
			move || {
				!crate::workspace::dock_visible(client)
					|| global::<super::Dock>().get() == super::Dock::Agents
			},
			move || context.pagination(),
		))
		.child(
			view().flex_1().min_h_0().px(px(12.)).child(rows(
				view()
					.gap(px(12.))
					.child(dynamic(move || {
						let snapshot = client
							.snapshot
							.get()
							.filter(|_| client.surface.get() == crate::Section::Chat);
						let activity = snapshot
							.as_deref()
							.and_then(|s| tasks::entries(client, s, &context.scope.get()));
						let mut pane = view().gap(px(12.));
						let map = match context.page.get() {
							Page::Loading => return pane.child(note("Reading Work…")),
							Page::Error(message) =>
								return pane.child(context.error(message)).children(activity),
							Page::Ready(data) => data,
						};
						if activity.is_none() && map.page.works.is_empty() {
							if let Some(snapshot) = snapshot.as_deref()
								&& let Some(id) = client.selected.get()
								&& let Some(item) = snapshot.work_items.iter().find(|w| w.id == id)
							{
								pane = pane.child(
									heading(tasks::label(snapshot, item)).number_of_lines(3),
								);
							}
							pane = pane
								.child(note(
									"Create a goal or save a reply to track a decision or check a result later.",
								))
								.child(
									actions()
										.child(action("New Work…", move || keep::create(client))),
								);
						}
						pane.children(stack(client, &map, "Needs you")).children(activity).children(
							["Waiting", "Ready", "Paused", "Finished"]
								.into_iter()
								.filter_map(|k| stack(client, &map, k)),
						)
					}))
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
		.child(shortcuts(client))
}

pub(in crate::work) fn selected(client: Client, id: String) -> View {
	view()
		.flex_1()
		.min_w_0()
		.min_h_0()
		.child(reference_header("Work", Some(reset_inspector)).child(super::add(client)))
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
		.child(body(&work.title).font_weight(FontWeight::SEMIBOLD).selectable(true))
		.when_some(data.next, |v, next| {
			v.child(
				note(crate::work::list::status(next, work.state))
					.text_color(|| rgb(settings::accent())),
			)
		})
		.when_some(snapshot, |v, s| {
			let project =
				work.project_id.as_ref().and_then(|id| s.projects.iter().find(|p| p.id == *id));
			v.when_some(project, |v, p| v.child(note(format!("Project: {}", p.name))))
				.child(note(format!("Owner: {}", owner_label(&s, &owner))))
		})
		.children(review::current(client, work, data))
		.when_some(work.reason.as_ref(), |v, why| v.child(body(why).selectable(true)))
		.when_some(work.resume_condition.as_ref(), |v, when| v.child(note(when).selectable(true)))
		.child(
			group()
				.child(heading("Success criteria"))
				.child(body(&work.requirements.criteria).selectable(true)),
		);
	if data.review_points.iter().any(|r| r.due) {
		page = page.children(crate::work::feedback::pending(client, work, data));
	} else {
		page = page.children(crate::work::assessment::preview(client, work, data));
	}
	let checking = signal(inputs::pending(&data.links));
	for (label, downstream, reference) in [
		("Inputs", false, false),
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
								move || inspect(client, &id)
							})),
						)
					}));
			}
			let checked = data.input_checks.iter().find(|c| {
				c.link_id == link.id && link.state == InputState::Checked && !link.downstream
			});
			let subtitle = checked.map_or_else(
				|| inputs::status(link).to_owned(),
				|c| format!("Checked: {}", c.assessment),
			);
			row(&link.related_title, &subtitle, color, move || inspect(client, &next))
		})));
	}
	page.children(inputs::add_input(client, work, data)).child(
		group().child(
			actions()
				.child(action(
					if data.next == Some(WorkNext::Review) {
						"Review in Work"
					} else {
						"Open in Work"
					},
					move || open_work(client, id.clone()),
				))
				.child(action("Discuss with owner", move || client.open(owner.clone()))),
		),
	)
}
