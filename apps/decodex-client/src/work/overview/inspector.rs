use std::{cell::Cell, collections::HashSet, rc::Rc};

use nsh_base::MenuButtonItem;
use nsh_core::{
	RevealOptions, ScrollAlignment, element,
	prelude::{
		self, AccessibilityRole, AccessibilityState, Accessible as _, Bounds,
		ComponentBuilder as _, Element as _, FluentBuilder as _, FontWeight, Interactive as _,
		IntoElement, Memo, ParentElement as _, Points, SharedString, Signal, Styled as _, View,
		view,
	},
};

use crate::{
	Section,
	attention::{self, Prompt},
	catalog, cloudlet, composer,
	islands::Observations,
	overlay, settings,
	timeline::Outline,
	work::{
		self, assessment, evidence, feedback, files, inputs, list,
		list::Group,
		muted,
		overview::{
			Client, Context, Inspection, Page, WorkCard, WorkMap, WorkNext, WorkScope, plans,
			relations, tasks,
		},
		reply, review, saved,
	},
	workspace,
};
use decodex_protocol::work::{InputState, Work, WorkPortfolio};

pub(super) fn row(title: &str, subtitle: &str, color: u32, press: impl Fn() + 'static) -> View {
	let label = if subtitle.is_empty() { title.into() } else { format!("{title} ({subtitle})") };

	view().min_w_0().child(
		work::control(label, press)
			.flex_row()
			.items_start()
			.gap(prelude::px(7.))
			.px(prelude::px(6.))
			.py(prelude::px(5.))
			.child(
				view()
					.size(prelude::px(6.))
					.mt(prelude::px(6.))
					.flex_none()
					.rounded_full()
					.bg(prelude::rgb(color)),
			)
			.child(
				view()
					.flex_1()
					.min_w_0()
					.gap(prelude::px(1.))
					.child(work::body(title).number_of_lines(2))
					.when(!subtitle.is_empty(), |v| {
						v.child(work::note(subtitle).number_of_lines(2))
					}),
			)
			.child(view().mt(prelude::px(3.)).child(crate::icon("chevron-right", 11., muted))),
	)
}

pub(super) fn decision(work: &WorkCard) -> Option<&str> {
	work.question.as_deref().filter(|q| work.next == WorkNext::Decision && !q.trim().is_empty())
}

pub(super) fn subtitle(card: &WorkCard, map: &WorkMap) -> String {
	if let Some(question) = card.question.as_deref().filter(|q| !q.trim().is_empty()) {
		return question.to_owned();
	}
	if let Some(date) = &card.review_due_on
		&& card.next != WorkNext::Inputs
	{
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

	card.resume_condition
		.as_ref()
		.or(card.reason.as_ref())
		.cloned()
		.unwrap_or_else(|| work::overview::status(card).to_owned())
}

pub(super) fn waiting_on(card: &WorkCard, map: &WorkMap) -> String {
	match card.next {
		WorkNext::Ready => "Ready to proceed".into(),
		WorkNext::Inputs | WorkNext::Waiting | WorkNext::Decision => subtitle(card, map),
		_ => work::overview::status(card).into(),
	}
}

pub(crate) fn pending_row(
	caption: String,
	detail: Option<String>,
	question: bool,
	action: &str,
	press: impl Fn() + 'static,
) -> View {
	let label = match detail.as_ref() {
		Some(text) => format!("{caption} — {text} ({action})"),
		None => format!("{caption} ({action})"),
	};
	let mut lines = view()
		.flex_1()
		.min_w_0()
		.gap(prelude::px(2.))
		.child(work::note(caption).number_of_lines(2));

	if let (true, Some(question)) = (question, detail.as_deref()) {
		lines =
			lines.child(work::body(question).font_weight(FontWeight::MEDIUM).number_of_lines(4));
	} else {
		lines = lines
			.child(
				work::body(action)
					.text_color(|| prelude::rgb(settings::accent()))
					.font_weight(FontWeight::MEDIUM),
			)
			.when_some(detail, |v, detail| v.child(work::note(detail).number_of_lines(3)));
	}

	view().min_w_0().child(
		work::control(label, press)
			.flex_row()
			.items_center()
			.gap(prelude::px(6.))
			.px(prelude::px(6.))
			.py(prelude::px(5.))
			.child(lines)
			.child(crate::icon("chevron-right", 11., muted)),
	)
}

pub(in crate::work) fn overview(client: Client) -> View {
	let Some(context) = prelude::use_context::<Context>() else {
		return work::collaboration(client);
	};
	let title = prelude::computed(move || context.title(client));
	let pending = context.pending;
	let has_requests = prelude::computed(move || {
		pending.with(|rows| !rows.prompts.is_empty())
			|| matches!(context.page.get(), Page::Ready(map) if !map.proposals.is_empty()
				|| map.page.works.iter().any(|w| list::group(w) == Group::Attention))
	});
	let follow_up = prelude::computed(move || saved::Target::focused(client));
	let room = prelude::signal(0_f32);
	let limit = prelude::computed(move || outline_page(room.get(), settings::control_size(40.)));
	let index = prelude::use_context::<Outline>();
	let observations = prelude::use_context::<Observations>();
	let citations = prelude::computed(move || {
		if client.surface.get() == Section::Work || client.browser.reading() {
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
				.gap(prelude::px(4.))
				.pl(prelude::px(8.))
				.pr(prelude::px(13.))
				.pt(prelude::px(10.))
				.pb(prelude::px(9.))
				.flex_none()
				.child(
					view()
						.flex_1()
						.gap(prelude::px(1.))
						.min_w_0()
						.child(overview_menu(client, context))
						.child(prelude::dynamic(move || {
							title
								.get()
								.map(|scope| work::note(scope).pl(prelude::px(5.)).truncate())
						})),
				)
				.child(close(client)),
		)
		.child(prelude::when(move || !super::map_visible(client), move || context.pagination()))
		.child(
			view()
				.flex_1()
				.min_h_0()
				.px(prelude::px(12.))
				.on_layout(move |bounds: &Bounds<Points>| room.set(bounds.size.height.0))
				.child(work::rows(
					view()
						.gap(prelude::px(12.))
						.child(prelude::dynamic(move || {
							queue(client, context, pending.get(), has_requests.get())
						}))
						.child(saved::panel(client))
						.child(prelude::dynamic(move || {
							let paths = citations.get()?;

							(!paths.is_empty()).then(|| files::citations(client, &paths))
						}))
						.child(prelude::dynamic(move || {
							outline(index?, client, follow_up, has_requests, limit.get())
						}))
						.child(prelude::dynamic(move || {
							let Page::Ready(page) = context.page.get() else { return None };

							if has_requests.get()
								|| !page.page.works.is_empty()
								|| client.selected.get().is_some()
									&& client.surface.get() == Section::Chat
							{
								return None;
							}

							Some(view().child(work::note("No tasks yet.")))
						})),
				)),
		)
}

pub(in crate::work) fn selected(client: Client, id: String, trail: Vec<String>) -> View {
	let target = trail.last().cloned();
	let context = prelude::use_context::<Context>();
	let title = prelude::computed(move || {
		let Some(prior) = target.as_ref() else { return overview_title(client).to_owned() };

		if let Some(context) = context
			&& let Page::Ready(map) = context.page.get()
			&& let Some(w) = map.page.works.iter().find(|w| w.id == *prior)
		{
			return w.title.clone();
		}
		"Back".into()
	});
	let back = work::control(
		move || {
			if title.get() == "Back" { "Back".into() } else { format!("Back to {}", title.get()) }
		},
		move || prelude::global::<Inspection>().set(super::previous(trail.clone())),
	)
	.flex_row()
	.flex_1()
	.min_w_0()
	.items_center()
	.px(prelude::px(4.))
	.gap(prelude::px(5.))
	.child(crate::icon("chevron-left", 12., muted))
	.child(prelude::dynamic(move || work::note(title.get()).flex_1().min_w_0().truncate()));

	view()
		.flex_1()
		.min_w_0()
		.min_h_0()
		.child(
			view()
				.flex_row()
				.items_center()
				.flex_none()
				.gap(prelude::px(5.))
				.px(prelude::px(12.))
				.py(prelude::px(7.))
				.child(back)
				.child(close(client)),
		)
		.child(view().flex_1().min_h_0().px(prelude::px(16.)).child(evidence::preview(client, id)))
}

pub(in crate::work) fn preview(client: Client, data: &WorkPortfolio) -> View {
	let Some(work) = data.works.first() else {
		return view().child(work::note("This task is unavailable."));
	};
	let id = work.id.clone();
	let owner = work.owner_agent_id.clone();
	let snapshot = client.snapshot.get_untracked();
	let mut page = view()
		.gap(prelude::px(8.))
		.child(
			work::body(&work.title)
				.text_size(prelude::px(14.))
				.font_weight(FontWeight::SEMIBOLD)
				.selectable(true),
		)
		.when_some(data.next, |v, next| {
			let label = if evidence::independent_delivery(work, data) {
				"Completed (no dependencies)"
			} else {
				work::list::status(next, work.state)
			};

			v.child(work::note(label).text_color(|| prelude::rgb(settings::accent())))
		})
		.when_some(snapshot, |v, s| {
			let project =
				work.project_id.as_ref().and_then(|id| s.projects.iter().find(|p| p.id == *id));
			let owner = if Client::chat_available(&s, &owner) {
				work::owner_label(&s, &owner)
			} else if s.archived_work_ids.contains(&owner) {
				"Archived chat".into()
			} else {
				return v.when_some(project, |v, p| v.child(work::note(&p.name)));
			};
			let caption = project
				.filter(|p| p.name != owner)
				.map_or_else(|| owner.clone(), |p| format!("{} / {}", p.name, owner));

			v.child(
				view()
					.flex_row()
					.items_center()
					.gap(prelude::px(5.))
					.min_w_0()
					.child(cloudlet::portrait(work.owner_agent_id.clone(), 19.))
					.child(work::note(caption).flex_1().min_w_0().number_of_lines(2)),
			)
		})
		.when_some(
			data.plan.as_ref().filter(
				|label| !matches!(super::current_scope(),super::WorkScope::Plan(id) if id==label.id),
			),
			|v, label| v.child(plans::link(client, label)),
		)
		.children(evidence::draft_flow(client, data, true))
		.children(review::questions(client, work, data))
		.children(evidence::reason(work))
		.children(evidence::next_action(client, work, data));
	let review_files = data.next == Some(WorkNext::Review)
		&& !data.has_more
		&& data
			.file_drafts
			.iter()
			.any(|d| !d.result_ids.is_empty() && (data.file_drafts.len() > 1 || d.files.len() > 1));

	if data.review_points.iter().any(|r| r.due) {
		page = page.children(feedback::pending(client, work, data, true));
	} else if review_files {
		// The combined version and its source files are already visible here.
		page = page.children(assessment::review(client, work, data));
	} else {
		page = page.children(assessment::preview(client, work, data));
	}

	let page = dependencies(client, work, data, page);
	let label = if review_files {
		"Full details"
	} else if data.next == Some(WorkNext::Review) {
		"Review task"
	} else if client.surface.get() == Section::Work {
		"Full details"
	} else {
		"Open task"
	};

	page.when(work.user_hold, |v| {
		v.child(work::note(
			"New assignments and completion are on hold. Running tasks can still return results.",
		))
	})
	.child(
		work::group().child(
			work::actions().child(
				work::control(label, move || {
					if client.surface.get_untracked() == Section::Work {
						workspace::toggle_overview(client);
					}

					work::open_work(client, id.clone());
				})
				.px(prelude::px(2.))
				.flex_row()
				.items_center()
				.gap(prelude::px(4.))
				.child(work::body(label).text_color(|| prelude::rgb(settings::accent())))
				.child(crate::icon("chevron-right", 10., muted)),
			),
		),
	)
}

fn verb(work: &WorkCard) -> &'static str {
	if work.review_due_on.is_some() && !matches!(work.next, WorkNext::Decision | WorkNext::Inputs) {
		return "Compare outcome";
	}

	match work.next {
		WorkNext::Decision if decision(work).is_some() => "Answer",
		WorkNext::Inputs => "Check inputs",
		_ => "View details",
	}
}

fn request(client: Client, work: &WorkCard, map: &WorkMap) -> View {
	let id = work.id.clone();
	let selected = work.id.clone();
	let action = verb(work);
	let detail = subtitle(work, map);
	let question = decision(work).is_some();
	let caption = super::scoped_caption(client, work.project_id.as_deref(), &work.title);
	let detail = (detail != work::overview::status(work) || question).then_some(detail);

	pending_row(caption, detail, question, action, move || {
		if question && client.surface.get_untracked() == Section::Chat {
			reply::open(client, &id);
		} else {
			work::overview::inspect(client, &id);
		}
	})
	.rounded(prelude::px(8.))
	.bg(move || {
		prelude::rgba(
			if question
				&& client.task_reply.with(|r| r.as_ref().is_some_and(|t| t.matches(&selected)))
			{
				settings::accent_fill(0x1e)
			} else {
				0
			},
		)
	})
}

fn prompt_card(client: Client, context: Context, prompt: Prompt) -> View {
	let question = context.titles.with(|names| names.get(&prompt.key).cloned());
	let verb = if question.is_some() { "Answer" } else { prompt.kind.verb() };
	let has_question = question.is_some();
	let global = context.scope.get().project_id().is_none();

	pending_row(prompt.caption(global), question, has_question, verb, move || prompt.open(client))
}

fn other(client: Client, map: &Rc<WorkMap>, kind: Group, expanded: Signal<bool>) -> Option<View> {
	let count = map.page.works.iter().filter(|w| list::group(w) == kind).count();

	if count == 0 {
		return None;
	}

	let label = kind.heading();
	let title = format!("{label} ({count})");
	let map = map.clone();

	Some(work::disclosure_with(title, expanded, move || {
		view().gap(prelude::px(2.)).children(
			map.page.works.iter().filter(|w| list::group(w) == kind).map(|work| {
				let id = work.id.clone();
				let detail = subtitle(work, &map);
				let context = if detail == label {
					client
						.snapshot
						.with(|s| s.as_ref().and_then(|s| work::list::context(s, work)))
						.unwrap_or_default()
				} else {
					detail
				};

				row(&work.title, &context, work::overview::color(work), move || {
					work::overview::inspect(client, &id)
				})
			}),
		)
	}))
}

fn outline_page(height: f32, row_height: f32) -> usize {
	// Leave room for the heading and the reply action to wrap on narrow panels.
	((height - 56.) / row_height).floor().clamp(2., 8.) as usize
}

fn outline(
	index: Outline,
	client: Client,
	follow_up: Memo<Option<saved::Target>>,
	has_requests: Memo<bool>,
	limit: usize,
) -> Option<View> {
	let questions = index.entries.get()?;
	let count = questions.marks.len();
	let last = count.checked_sub(1)?;
	// A long transcript can have hundreds of questions. Follow the reader's
	// page, but allow independent browsing while the conversation stays put.
	let active_page = prelude::computed(move || {
		(last.saturating_sub(index.current.get().unwrap_or(last))) / limit
	});
	let page = prelude::signal(active_page.get_untracked());
	let navigation = outline_navigation(page, count, limit);
	let section = element::element_ref();
	let previous = Cell::new(None);

	// Open at the top so requests and live work stay visible. Follow subsequent questions.
	prelude::effect(move || {
		let current = index.current.get();

		page.set(active_page.get());

		// Moving through a transcript should not scroll its pending decisions out of view.
		if previous.replace(current).is_some() && current.is_some() && !has_requests.get_untracked()
		{
			element::after_render(move || {
				section.reveal(
					RevealOptions::default()
						.vertical(ScrollAlignment::Nearest)
						.animated(!settings::reduced_motion()),
				)
			});
		}
	});

	let header = view()
		.flex_row()
		.items_center()
		.flex_wrap()
		.justify_between()
		.min_h(prelude::px(28.))
		.pl(prelude::px(5.))
		.child(navigation)
		.child(prelude::dynamic(move || {
			if page.get() != active_page.get() || !composer::can_add_context(client) {
				return None;
			}

			Some(reply_action(client, index, index.current.get()?, follow_up.get()?))
		}));

	Some(view().element_ref(&section).gap(prelude::px(3.)).min_w_0().child(header).child(
		prelude::dynamic(move || {
			let end = count.saturating_sub(page.get() * limit);
			let start = end.saturating_sub(limit);

			view().min_w_0().children((start..end).map(|i| {
				let selected = prelude::computed(move || index.current.get() == Some(i));
				let source = questions.clone();
				let title = &questions.marks[i].title;

				view()
					.role(AccessibilityRole::Button)
					.label(format!("Go to: {title}"))
					.accessibility_state(move || AccessibilityState {
						selected: selected.get(),
						..Default::default()
					})
					.focusable(true)
					.cursor_pointer()
					.min_w_0()
					.flex_row()
					.items_center()
					.min_h(prelude::px(28.))
					.py(prelude::px(4.))
					.transition_colors()
					.duration(|| if settings::reduced_motion() { 0. } else { 125_f32 })
					.bg(move || {
						prelude::rgba(if selected.get() { settings::accent_fill(0x22) } else { 0 })
					})
					.tooltip(overlay::hint(title.clone()))
					.pr(prelude::px(5.))
					.rounded(prelude::px(7.))
					.hover(|v| v.bg(|| prelude::rgba(settings::accent_fill(0x18))))
					.focus_visible(|v| v.bg(|| prelude::rgba(settings::accent_fill(0x42))))
					.on_press(move || source.jump(i))
					.child(
						view()
							.w(prelude::px(2.))
							.h(prelude::px(14.))
							.ml(prelude::px(4.))
							.mr(prelude::px(6.))
							.rounded_full()
							.bg(move || {
								if selected.get() {
									prelude::rgb(settings::accent())
								} else {
									prelude::rgba(0)
								}
							}),
					)
					.child(
						work::body(title.clone())
							.flex_1()
							.min_w_0()
							.number_of_lines(2)
							.text_size(prelude::px(12.))
							.line_height(prelude::px(16.)),
					)
			}))
		}),
	))
}

fn outline_navigation(page: Signal<usize>, count: usize, limit: usize) -> View {
	let last = count - 1;

	view().flex_row().items_center().child(work::heading("Chat outline")).when(count > limit, |h| {
		h.child(
			work::control("Earlier questions", move || page.update(|n| *n += 1))
				.w(prelude::px(20.))
				.min_h(prelude::px(24.))
				.px(prelude::px(0.))
				.items_center()
				.disabled(move || page.get() >= last / limit)
				.child(crate::icon("chevron-left", 11., muted)),
		)
		.child(
			work::control("Later questions", move || page.update(|n| *n = n.saturating_sub(1)))
				.w(prelude::px(20.))
				.min_h(prelude::px(24.))
				.px(prelude::px(0.))
				.items_center()
				.disabled(move || page.get() == 0)
				.child(crate::icon("chevron-right", 11., muted)),
		)
	})
}

fn reply_action(client: Client, index: Outline, i: usize, next: saved::Target) -> impl IntoElement {
	let label = "Quote this reply in draft";

	work::control(label, move || {
		if index.current.get_untracked() == Some(i) {
			next.quote(client);
		}
	})
	.flex_none()
	.px(prelude::px(6.))
	.tooltip(overlay::hint(label))
	.child(
		work::note("Quote reply")
			.font_weight(FontWeight::MEDIUM)
			.text_color(|| prelude::rgb(settings::accent())),
	)
}

fn destinations(client: Client, context: Context) -> Vec<MenuButtonItem> {
	let mut items = Vec::new();

	// The main task toolbar already switches between the list and map.
	if !work_home(client) {
		items.push(MenuButtonItem::new("all", "All tasks"));

		if context.scope.get().project_id().is_some() {
			items.push(MenuButtonItem::new("project", "Project tasks"));
		}

		items.push(MenuButtonItem::new("map", "Task map"));
	}
	if client.snapshot.with(|s| {
		s.as_ref().is_some_and(|s| {
			client.surface.get() == Section::Work
				|| !s.pending_events.is_empty()
				|| s.agents.len() > 1
				|| s.work_items.iter().any(|item| item.parent_goal_id.is_some())
		})
	}) {
		items.push(MenuButtonItem::new("messages", "Agent messages"));
	}

	items
}

fn navigate(client: Client, context: Context, id: &str) {
	match id {
		"all" => work::open_all(client),
		"project" =>
			if let Some(project) = context.scope.get_untracked().project_id() {
				prelude::batch(|| {
					context.project.set(Some(project.to_owned()));

					work::open_list(client);
				});
			},
		"map" => super::show_map_in(client, Some(context)),
		"messages" => prelude::global::<Inspection>().set(Inspection::Collaboration),
		_ => (),
	}
}

fn overview_menu(client: Client, context: Context) -> impl IntoElement {
	let items = prelude::computed(move || destinations(client, context));
	let has_menu = prelude::computed(move || !items.with(Vec::is_empty));

	prelude::dynamic(move || {
		let title = overview_title(client);
		let caption = work::body(title)
			.text_size(prelude::px(14.))
			.font_weight(FontWeight::SEMIBOLD)
			.min_w_0()
			.truncate();
		let slot = view().self_start().max_w_full().min_w_0();

		if !has_menu.get() {
			return slot.pl(prelude::px(5.)).child(caption);
		}

		slot.child(
			nsh_base::menu_button()
				.accessibility_label(format!("{title} options"))
				.items(move || items.get())
				.on_select(move |id: &SharedString| navigate(client, context, id))
				.min_h(prelude::px(24.))
				.flex_row()
				.items_center()
				.gap(prelude::px(5.))
				.px(prelude::px(5.))
				.cursor_pointer()
				.rounded(prelude::px(5.))
				.hover(|v| v.bg(|| prelude::rgba(settings::palette().hover_fill())))
				.focus_visible(|v| v.bg(|| prelude::rgba(settings::accent_fill(0x38))))
				.child(caption)
				.child(crate::icon("chevron-down", 11., muted)),
		)
	})
}

fn close(client: Client) -> View {
	relations::dock_button("Close sidebar", move || workspace::toggle_overview(client))
		.child(crate::icon("close", 12., muted))
}

fn all_pending(client: Client, count: usize) -> impl IntoElement {
	let label = attention::pending_label("All pending", count);

	work::control(attention::pending_label("View all pending items", count), move || {
		super::show_pending(client)
	})
	.px(prelude::px(4.))
	.child(
		work::note(label)
			.font_weight(FontWeight::MEDIUM)
			.text_color(|| prelude::rgb(settings::accent())),
	)
}

fn delivered(client: Client, map: &WorkMap, all: Signal<bool>) -> Option<View> {
	let items: Vec<_> = map.page.works.iter().filter(|w| list::group(w) == Group::Done).collect();

	if items.is_empty() {
		return None;
	}

	let snapshot = client.snapshot.get();
	let count = items.len();
	let limit = if all.get() { count } else { 3 };

	Some(
		view()
			.gap(prelude::px(2.))
			.child(work::heading(format!("Completed ({count})")).px(prelude::px(4.)))
			.children(items.into_iter().take(limit).map(|work| {
				let id = work.id.clone();
				let context = work
					.accepted_at_micros
					.and_then(|at| catalog::reply_end(at, false))
					.or_else(|| snapshot.as_ref().and_then(|s| work::list::context(s, work)))
					.unwrap_or_default();
				let title = super::scoped_caption(client, work.project_id.as_deref(), &work.title);

				row(&title, &context, settings::palette().status_success, move || {
					work::overview::inspect(client, &id)
				})
			}))
			.when(count > 3, |v| {
				let label =
					if all.get() { "Show less".to_owned() } else { format!("Show all ({count})") };

				v.child(
					work::control(label.clone(), move || all.update(|open| *open = !*open))
						.child(work::note(label)),
				)
			}),
	)
}

fn work_home(client: Client) -> bool {
	client.surface.get() == Section::Work
		&& client.work_detail.get().is_none()
		&& !super::reviewing()
}

// The list already has the queue. The map only shows saved Work, so keep
// native requests and live chats reachable alongside the dependencies.
fn work_inspector(client: Client, context: Context, prompts: &[Prompt]) -> Option<View> {
	let mut pane = view().gap(prelude::px(12.));
	let mut empty = true;

	if super::mapping() {
		let scope = context.scope.get();

		if !prompts.is_empty() {
			empty = false;
			pane = pane.child(
				view()
					.gap(prelude::px(6.))
					.child(work::heading("Needs you"))
					.children(prompts.iter().cloned().map(|p| prompt_card(client, context, p))),
			);
		}

		if let Some(s) = client.snapshot.get().filter(|_| client.connected.get()) {
			let active = tasks::active_chats(&s, &scope, prompts);

			if !active.is_empty() {
				empty = false;
				pane = pane.child(
					view().gap(prelude::px(2.)).child(work::heading("Active chats")).children(
						active.into_iter().map(|chat| {
							row(&chat.title, chat.status, settings::accent(), move || {
								workspace::reveal_request(client, chat.id.clone());
							})
						}),
					),
				);
			}
		}
	}

	match context.page.get() {
		Page::Loading => Some(pane.child(work::note("Loading tasks…"))),
		Page::Error(message) => Some(pane.child(context.error(message))),
		Page::Ready(map) => {
			if let Some(recent) = delivered(client, &map, context.show_all_results) {
				Some(pane.child(recent))
			} else if !empty {
				Some(pane)
			} else if !map.page.works.is_empty() || !map.proposals.is_empty() || !prompts.is_empty()
			{
				Some(pane.child(work::note("Select a task to see its details.")))
			} else {
				None
			}
		},
	}
}

fn queue(
	client: Client,
	context: Context,
	pending: tasks::Pending,
	has_requests: bool,
) -> Option<View> {
	let Context { blocked, waiting, ready, assigned, paused, assessment, show_all_results, .. } =
		context;
	let tasks::Pending { prompts: native, total } = pending;
	let scope = context.scope.get();
	let activity = tasks::activity(client, &scope, &native);

	if work_home(client) {
		return work_inspector(client, context, &native);
	}

	let page = context.page.get();
	let more = scope != WorkScope::All
		&& matches!(&page, Page::Ready(map)
		if total > native.len() + map.proposals.len() + map.page.works.iter().filter(|w| list::group(w) == Group::Attention).count());
	let mut pane = view().gap(prelude::px(12.));

	// Native controls remain available during a Work refresh or read failure.
	if has_requests {
		let title = if scope == WorkScope::All && total > 0 {
			attention::pending_label("Needs you", total)
		} else {
			"Needs you".into()
		};
		let mut actions = view()
			.gap(prelude::px(7.))
			.child(
				view()
					.flex_row()
					.flex_wrap()
					.items_center()
					.justify_between()
					.child(work::heading(title).px(prelude::px(4.)))
					.when(more, |v| v.child(all_pending(client, total))),
			)
			.children(native.into_iter().map(|p| prompt_card(client, context, p)));

		if let Page::Ready(map) = &page {
			actions = actions
				.children(
					map.page
						.works
						.iter()
						.filter(|w| list::group(w) == Group::Attention)
						.map(|w| request(client, w, map)),
				)
				.children(map.proposals.iter().map(|plan| {
					let id = plan.id.clone();
					let caption =
						super::scoped_caption(client, plan.project_id.as_deref(), &plan.title);

					pending_row(
						caption,
						Some(format!("{} outcomes", plan.outcomes)),
						false,
						"Review plan",
						move || plans::open(client, Some(id.clone())),
					)
				}));
		}

		pane = pane.child(actions);
	} else if more {
		pane = pane.child(view().flex_row().child(all_pending(client, total)));
	}

	let map = match page {
		Page::Loading => return Some(pane.child(work::note("Loading tasks…")).children(activity)),
		Page::Error(message) => return Some(pane.child(context.error(message)).children(activity)),
		Page::Ready(data) => data,
	};

	if activity.is_none() && map.page.works.is_empty() && !has_requests && !more {
		return None;
	}

	let mut ids = HashSet::new();
	let saved = map
		.page
		.works
		.iter()
		.filter(|w| list::group(w) == Group::Saved)
		.filter_map(|w| w.plan.as_ref())
		.filter(|p| ids.insert(&p.id))
		.collect::<Vec<_>>();

	if !has_requests
		&& !more
		&& map.page.works.iter().all(|w| list::group(w) == Group::Cancelled)
		&& context.cursors.with(Vec::is_empty)
		&& map.page.next_after.is_none()
		&& activity.is_none()
	{
		pane = pane.child(work::note("No decisions or reviews pending.").px(prelude::px(4.)));
	}

	Some(
		pane.children(other(client, &map, Group::Blocked, blocked))
			.children(other(client, &map, Group::Waiting, waiting))
			.children(activity)
			.children(other(client, &map, Group::Assessment, assessment))
			.children(other(client, &map, Group::Assigned, assigned))
			.children(other(client, &map, Group::Ready, ready))
			.children(other(client, &map, Group::Paused, paused))
			.when(!saved.is_empty(), |v| {
				v.child(
					view()
						.gap(prelude::px(4.))
						.child(work::heading(Group::Saved.heading()))
						.children(saved.iter().map(|plan| plans::link(client, plan))),
				)
			})
			.children(delivered(client, &map, show_all_results)),
	)
}

fn overview_title(client: Client) -> &'static str {
	if client.surface.get() == Section::Work && !work_home(client) { "Up next" } else { "Overview" }
}

fn dependencies(client: Client, work: &Work, data: &WorkPortfolio, mut page: View) -> View {
	let context = prelude::use_context::<Context>();
	let checking = prelude::signal(inputs::pending(&data.links));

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

		page = page.child(work::group().child(work::heading(label)).children(links.map(|link| {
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
				let open = prelude::computed(move || checking.with(|v| v.as_ref() == Some(&key)));
				let link = link.clone();
				let work = work.clone();
				let title = link.related_title.clone();
				let toggle =
					work::control(format!("{title} ({})", inputs::status(&link)), move || {
						checking.set((!open.get_untracked()).then(|| id.clone()))
					})
					.flex_row()
					.items_center()
					.gap(prelude::px(6.))
					.child(work::body(title).flex_1().min_w_0().number_of_lines(2))
					.child(prelude::dynamic(move || {
						crate::icon(
							if open.get() { "chevron-down" } else { "chevron-right" },
							11.,
							muted,
						)
					}));

				return view()
					.gap(prelude::px(4.))
					.child(toggle)
					.when(link.changed_feedback_id.is_some(), |v| {
						v.child(work::note("Check new evidence"))
					})
					.child(prelude::when(open, move || {
						view()
							.gap(prelude::px(6.))
							.children(inputs::review(client, &work, &link))
							.child(work::actions().child(work::action("View source", {
								let id = next.clone();

								move || super::follow(&id)
							})))
					}));
			}

			let checked = data.input_checks.iter().find(|c| {
				c.link_id == link.id && link.state == InputState::Checked && !link.downstream
			});

			if let Some(check) = checked {
				return view()
					.gap(prelude::px(2.))
					.child(row(&link.related_title, "Checked", color, move || super::follow(&next)))
					.child(work::body(&check.assessment).selectable(true).pl(prelude::px(19.)));
			}

			if link.state == InputState::Waiting
				&& !link.downstream
				&& let Some(context) = context
			{
				let title = link.related_title.clone();
				let fallback = inputs::status(link);

				return view().child(prelude::dynamic(move || {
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

#[cfg(test)]
mod tests {
	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::{self, Root},
		prelude::{
			self, Component, Environment, EventKind, EventPayload, IntoElement, NoEvent, Scope,
		},
	};

	use crate::{
		client::tests,
		work::overview::inspector::{
			self, Client, Context, Group, Page, WorkMap, WorkNext, list, tasks,
		},
	};
	use decodex_protocol::work::{PlanLabel, WorkState};

	struct EmptyFixture;
	impl Component for EmptyFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = Client::new();

			super::super::install(client, prelude::computed(|| false));

			let mut context = prelude::use_context::<Context>().unwrap();

			context.page = prelude::computed(|| Page::Ready(Default::default()));

			prelude::provide_context(context);

			super::overview(client)
		}
	}

	struct RecentResultsFixture;
	impl Component for RecentResultsFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = Client::new();

			client.surface.set(crate::Section::Work);

			super::super::install(client, prelude::computed(|| true));

			let mut context = prelude::use_context::<Context>().unwrap();
			let mut map = WorkMap::default();

			map.page.works = vec![
				crate::work::overview::tests::card("Hotel", WorkNext::Finished),
				crate::work::overview::tests::card("Train tickets", WorkNext::Blocked),
				crate::work::overview::tests::card("Dates", WorkNext::Decision),
			];
			map.page.works[0].state = WorkState::Completed;
			map.page.works[2].question = Some("Which weekend?".into());

			let map = std::rc::Rc::new(map);

			context.page = prelude::computed(move || Page::Ready(map.clone()));

			inspector::queue(client, context, tasks::Pending::default(), true).unwrap()
		}
	}

	struct NarrowSidebarFixture;
	impl Component for NarrowSidebarFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = Client::new();

			client.surface.set(crate::Section::Chat);

			super::super::install(client, prelude::computed(|| false));

			let mut context = prelude::use_context::<Context>().unwrap();
			let mut map = WorkMap::default();

			map.page.works = vec![
				crate::work::overview::tests::card("Hotel", WorkNext::Finished),
				crate::work::overview::tests::card("Fares", WorkNext::Waiting),
				crate::work::overview::tests::card("Train tickets", WorkNext::Blocked),
				crate::work::overview::tests::card("Dates", WorkNext::Decision),
			];
			map.page.works[0].state = WorkState::Completed;
			map.page.works[2].reason = Some("Booking opens in March".into());
			map.page.works[3].question = Some("Which weekend?".into());

			let map = std::rc::Rc::new(map);

			context.page = prelude::computed(move || Page::Ready(map.clone()));

			inspector::queue(client, context, tasks::Pending::default(), true).unwrap()
		}
	}

	#[test]
	fn a_decision_needs_an_explicit_question_to_offer_an_answer() {
		let mut work = crate::work::overview::tests::card("Travel dates", WorkNext::Decision);

		for question in [None, Some("  ".into())] {
			work.question = question;

			assert_eq!(super::decision(&work), None);
			assert_eq!(super::verb(&work), "View details");
		}

		work.question = Some("Which weekend?".into());

		assert_eq!(super::decision(&work), Some("Which weekend?"));
		assert_eq!(super::verb(&work), "Answer");

		work.next = WorkNext::Inputs;

		assert_eq!(super::decision(&work), None);
		assert_eq!(super::verb(&work), "Check inputs");
	}

	#[test]
	fn the_overview_menu_links_to_all_tasks_and_the_current_project_without_a_dependency() {
		tests::run(|client| {
			client.snapshot.set(Some(tests::snapshot(&[]).into()));

			let (owner, context) = element::create_root(|| {
				super::super::install(client, prelude::computed(|| false));

				prelude::use_context::<Context>().unwrap()
			});
			// Native menu callbacks can run without the inspector's owner.
			let labels = || {
				super::destinations(client, context)
					.into_iter()
					.map(|entry| entry.label.to_string())
					.collect::<Vec<_>>()
			};

			assert_eq!(labels(), ["All tasks", "Task map"]);

			client.project.set(Some("Japan".into()));

			assert_eq!(labels(), ["All tasks", "Project tasks", "Task map"]);

			super::navigate(client, context, "map");

			assert!(super::super::mapping());
			assert_eq!(context.project.get().as_deref(), Some("Japan"));

			super::navigate(client, context, "all");

			assert!(!super::super::mapping());
			assert!(super::super::pending_requested());

			super::navigate(client, context, "project");

			assert_eq!(context.project.get().as_deref(), Some("Japan"));

			client.surface.set(crate::Section::Work);

			assert_eq!(labels(), ["Agent messages"]);

			super::navigate(client, context, "messages");

			assert!(matches!(
				prelude::global::<super::Inspection>().get(),
				super::Inspection::Collaboration
			));

			owner.dispose();
		});
	}

	#[test]
	fn a_narrow_empty_overview_keeps_navigation_in_the_title() {
		for font_scale in [1., 1.5] {
			let window = prelude::size(prelude::px(160.), prelude::px(380.));
			let mut core = Core::new(ApproxTextEngine, window);

			// Headless NSH defaults to iOS, where a native overlay owns the menu label.
			core.set_environment(Environment {
				window,
				font_scale,
				os: nsh_core::platform::Os::MacOs,
				..Default::default()
			});
			core.mount_root(&Root::new::<EmptyFixture>(|| ()));

			let mounted = core.commit().unwrap();
			let span = |id| {
				let rect = core.measure(id).unwrap();

				(rect.page.x.0, rect.page.x.0 + rect.frame.size.width.0)
			};
			let bounds = |name: &str| {
				mounted
					.items
					.iter()
					.find_map(|item| match item {
						MountItem::ViewProps { id, props }
							if props.accessibility.label.as_deref() == Some(name) =>
							Some(span(*id)),
						MountItem::Text { id, text, .. } if text.text == name => Some(span(*id)),
						_ => None,
					})
					.unwrap_or_else(|| panic!("missing {name}"))
			};
			let (left, right) = bounds("Overview options");
			let (caption, end) = bounds("Overview");
			let (close, edge) = bounds("Close sidebar");

			assert!(left <= caption && caption < end);
			assert!(
				mounted.items.iter().any(|item| {
					let MountItem::Image { id, .. } = item else { return false };
					let (x, stop) = span(*id);

					end <= x && x < stop && stop <= right
				}),
				"Missing menu arrow after {end} in {left}..{right} at scale {font_scale}"
			);
			assert!(right <= close && close < edge && edge <= window.width.0);
			assert!(!mounted.items.iter().any(|item| matches!(item, MountItem::Text { text, .. }
				if matches!(text.text.as_ref(), "All tasks" | "Task map" | "New task…" | "New Work…")
			)));
		}
	}

	#[test]
	fn the_same_travel_tasks_have_one_priority_in_the_list_sidebar_and_map() {
		let mut work = crate::work::overview::tests::card("Budget", WorkNext::Waiting);

		work.plan = Some(PlanLabel { id: "jp".into(), title: "Japan".into(), started: false });

		assert_eq!(list::group(&work), Group::Saved);

		work.plan.as_mut().unwrap().started = true;

		for (next, group) in [
			(WorkNext::Decision, Group::Attention),
			(WorkNext::Inputs, Group::Attention),
			(WorkNext::Blocked, Group::Blocked),
			(WorkNext::Waiting, Group::Waiting),
			(WorkNext::Review, Group::Assessment),
			(WorkNext::Assigned, Group::Assigned),
			(WorkNext::Ready, Group::Ready),
			(WorkNext::Paused, Group::Paused),
		] {
			work.next = next;

			assert_eq!(list::group(&work), group);
		}

		work.next = WorkNext::Finished;
		work.state = WorkState::Completed;
		work.draft_preview = Some("Compare peak fares".into());

		assert_eq!(list::group(&work), Group::Done);

		work.review_due_on = Some("2026-12-28".into());

		assert_eq!(list::group(&work), Group::Attention);
	}

	#[test]
	fn work_list_sidebar_keeps_recent_results_without_copying_the_queue() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(226.), prelude::px(660.)));

		core.mount_root(&Root::new::<RecentResultsFixture>(|| ()));

		let mounted = core.commit().unwrap();
		let has = |label: &str| {
			mounted
				.items
				.iter()
				.any(|item| matches!(item, MountItem::Text {text,..} if text.text == label))
		};

		assert!(has("Completed (1)") && has("Hotel"));
		assert!(!has("Which weekend?") && !has("Train tickets"));
	}

	#[test]
	fn a_narrow_sidebar_shows_decisions_and_blockers_before_results_and_collapses_them_separately()
	{
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(226.), prelude::px(660.)));

		core.mount_root(&Root::new::<NarrowSidebarFixture>(|| ()));

		let mounted = core.commit().unwrap();
		let position = |label: &str| {
			let id = mounted
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::Text { id, text, .. } if text.text == label => Some(*id),
					_ => None,
				})
				.unwrap_or_else(|| panic!("missing {label}"));
			let rect = core.measure(id).unwrap();

			assert!(rect.page.x.0 + rect.frame.size.width.0 <= 226., "{label} overflows");

			rect.page.y.0
		};

		assert!(position("Which weekend?") < position("Blocked (1)"));
		assert!(position("Booking opens in March") < position("Waiting (1)"));
		assert!(position("Waiting (1)") < position("Completed (1)"));

		let button = |label: &str| {
			mounted
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::ViewProps { id, props }
						if props.accessibility.label.as_deref() == Some(label) =>
					{
						assert_eq!(props.accessibility.state.expanded, Some(true));

						Some(*id)
					},
					_ => None,
				})
				.unwrap()
		};
		let blocked = button("Blocked (1)");
		let waiting = button("Waiting (1)");

		assert!(core.component_event(blocked, EventKind::Press, &EventPayload::None));

		let collapse = core.commit().unwrap();
		let closed = |id| {
			collapse.items.iter().any(|item| matches!(item,
			MountItem::ViewProps { id: target, props } if *target == id && props.accessibility.state.expanded == Some(false)
		))
		};

		assert!(closed(blocked));
		assert!(!closed(waiting));
	}

	#[test]
	fn the_outline_limits_two_line_questions_to_the_available_panel() {
		for (height, line_pair, expected) in
			[(0., 40., 2), (140., 40., 2), (216., 40., 4), (216., 50., 3), (720., 40., 8)]
		{
			assert_eq!(super::outline_page(height, line_pair), expected);
		}
	}
}
