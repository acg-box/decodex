//! Keep Work evidence tied to the selected Work, exact input revision and running service.
use std::sync::Arc;

use nsh_base::MenuButtonItem;
use nsh_core::prelude::{
	self, AnyElement, ComponentBuilder as _, Element as _, FluentBuilder as _, FontWeight,
	IntoElement, ParentElement as _, SharedString, Signal, Styled as _, View,
};

use crate::{
	Client,
	client::ActionResult,
	overlay, settings, timeline,
	work::{
		self, ButtonElement, assessment,
		drafts::{Draft, Form},
		feedback, files, inputs,
		keep::methods,
		list, overview,
		overview::plans,
		review, usage,
	},
};
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentTimelineContent, ClientProfile, EntityId, ItemContextRequest,
	ItemContextResult, WireText,
	work::{
		CollaborationRequest, CollaborationState, InputState, ResultSource, Work, WorkAssessment,
		WorkCommand, WorkNext, WorkPortfolio, WorkResult, WorkState,
	},
};

#[derive(Clone, Copy)]
pub(super) enum ItemView {
	Source,
	SavedReply,
	CompleteReply,
}

pub(super) fn reader(client: Client, selected: Signal<Option<String>>) -> impl IntoElement {
	read(client, selected, false)
}

pub(super) fn preview(client: Client, id: String) -> impl IntoElement {
	read(client, prelude::signal(Some(id)), true)
}

pub(super) fn observe(
	client: Client,
	selected: Signal<Option<String>>,
	show: impl Fn(&Arc<WorkPortfolio>) -> View + 'static,
) -> impl IntoElement {
	let session = work::source(client);
	let selection = prelude::computed(move || Some((session.get()?, selected.get()?)));
	let detail = prelude::resource(
		move || {
			let drafts =
				client.snapshot.with(|s| s.as_ref().map(|s| s.work_status.draft_revision))?;

			Some((selection.get()?, (super::delivery_version(client)?, drafts)))
		},
		|(key, _), _| async move {
			let ((profile, _), id) = &key;
			let data = load(profile.clone(), id.clone()).await?;

			Ok((key, data))
		},
	);
	// Keep the mounted editor when another outcome changes. Never show a previous
	// selection, a previous service's data or a failed read as the current one.
	let visible = prelude::computed(move || {
		let key = selection.get().ok_or("Connect to view this task.")?;

		if let Some(error) = detail.error() {
			return Err(error);
		}

		detail.with(|value| {
			value
				.filter(|(origin, _)| origin == &key)
				.map(|(_, p)| p.clone())
				.ok_or("Loading task…")
		})
	});

	prelude::dynamic(move || match visible.get() {
		Ok(portfolio) => show(&portfolio),
		Err("Loading task…") => prelude::view(),
		Err(message) => work::actions()
			.child(work::note(message))
			.child(work::action("Refresh task", move || detail.refetch())),
	})
}

pub(super) fn reason(work: &Work) -> Option<View> {
	let resume = work.resume_condition.as_deref().filter(|s| !s.trim().is_empty());
	let reason = work.reason.as_deref().filter(|s| !s.trim().is_empty() && Some(*s) != resume);

	(resume.is_some() || reason.is_some()).then(|| {
		prelude::view()
			.gap(prelude::px(4.))
			.when_some(resume, |v, condition| {
				v.child(work::heading("To resume")).child(work::body(condition).selectable(true))
			})
			.when_some(reason, |v, why| {
				if resume.is_some() {
					v.child(work::note(why).selectable(true))
				} else {
					v.child(work::body(why).selectable(true))
				}
			})
	})
}

// Summarize each version once. Only stored branch links establish a merge.
pub(super) fn draft_flow(client: Client, p: &WorkPortfolio, inspector: bool) -> Option<View> {
	let work = p.works.first()?;
	let accepted = work.assessment.as_ref().filter(|a| {
		work.state == WorkState::Completed && a.requirements_id == work.requirements.id
	});
	let mut rows = prelude::view().min_w_0().gap(prelude::px(6.));
	let mut count = 0;
	let mut drafts = p.file_drafts.iter().collect::<Vec<_>>();

	drafts.sort_by_key(|d| d.sources.is_empty());

	for d in drafts {
		if p.file_drafts.len() == 1 && d.files.len() == 1 && !d.result_ids.is_empty() {
			continue;
		}

		let selected = d
			.result_ids
			.iter()
			.filter(|id| accepted.is_some_and(|a| a.result_ids.contains(id)))
			.count();
		let state = if d.writing {
			"Writing"
		} else if d.stopped {
			"Stopped"
		} else if d.result_ids.is_empty() {
			"Check draft"
		} else if d.publication.is_some() {
			"Published"
		} else if selected == d.files.len() {
			"Accepted"
		} else if selected > 0 {
			"Partly accepted"
		} else if p.file_drafts.iter().any(|m| m.sources.iter().any(|id| d.result_ids.contains(id)))
		{
			"Merged"
		} else {
			"Ready"
		};
		let heading = if d.files.len() > 1 {
			format!("{} ({} files)", d.title, d.files.len())
		} else {
			d.title.clone()
		};
		let mut line = prelude::view()
			.flex_row()
			.min_w_0()
			.items_center()
			.gap(prelude::px(8.))
			.child(work::body(heading).flex_1().min_w_0().truncate())
			.child(work::note(state));

		if !d.sources.is_empty() {
			let names = d
				.sources
				.iter()
				.map(|id| {
					p.file_drafts
						.iter()
						.find(|s| s.result_ids.contains(id))
						.map_or("Earlier draft", |s| &s.title)
				})
				.collect::<Vec<_>>()
				.join(", ");

			line = prelude::view()
				.gap(prelude::px(1.))
				.child(line)
				.child(work::note(format!("From {names}")).selectable(true));
		}
		if !d.result_ids.is_empty()
			&& (accepted.is_none() || state == "Merged" || (inspector && selected > 0))
		{
			let documents = d
				.result_ids
				.iter()
				.filter_map(|id| {
					let r = p.results.iter().find(|r| r.id == *id)?;
					let ResultSource::Artifact { path, sha256 } = &r.source else {
						return None;
					};

					Some((path.clone(), sha256.clone()))
				})
				.collect::<Vec<_>>();

			if !documents.is_empty() {
				let title = d.title.clone();
				let file_list = move || {
					prelude::view().gap(prelude::px(4.)).children(
						documents
							.iter()
							.map(|(path, hash)| files::delivery(client, path, hash, Some(&title))),
					)
				};

				line = if state == "Merged" || d.files.len() > 6 {
					line.child(super::disclosure(
						if state == "Merged" { "Source files" } else { "Files" },
						false,
						file_list,
					))
				} else {
					line.child(file_list())
				};
			}
		}

		rows = rows.child(line);
		count += 1;
	}

	(count > 0).then_some(rows)
}

pub(super) fn independent_delivery(work: &Work, portfolio: &WorkPortfolio) -> bool {
	work.state == WorkState::Completed
		&& !portfolio.has_more
		&& portfolio.input_gates.is_empty()
		&& portfolio.links.iter().all(|link| link.state == InputState::Reference)
}

/// The task and its inspector must offer the same immediate next step.
/// Decisions, reviews and required inputs have their own inline controls.
pub(super) fn next_action(client: Client, work: &Work, p: &WorkPortfolio) -> Option<View> {
	if work.user_hold {
		return release_control(client, work).map(|button| work::actions().child(button));
	}

	if let Some(start) = start_control(client, work, p) {
		return Some(work::actions().child(start));
	}

	chat_next(p).then(|| {
		work::actions().child(super::owner_action(
			client,
			work.owner_agent_id.clone(),
			Some(work.title.clone()),
		))
	})
}

pub(super) fn read_source(client: Client, result: &WorkResult) -> View {
	let Some(request) = result_request(client, result) else {
		return prelude::view().child(work::note("The original message is unavailable."));
	};

	super::disclosure("Read source", false, move || {
		prelude::view().child(native_item(client, Some(request.clone())))
	})
}

pub(super) fn item_request(
	work: &str,
	thread: &str,
	turn: &str,
	item: &str,
) -> Option<ItemContextRequest> {
	Some(ItemContextRequest {
		work_id: EntityId::new(work).ok()?,
		thread_id: EntityId::new(thread).ok()?,
		turn_id: WireText::new(turn).ok()?,
		item_id: WireText::new(item).ok()?,
		cursor: None,
		before: false,
	})
}

pub(super) fn native_item(client: Client, request: Option<ItemContextRequest>) -> AnyElement {
	original_item(client, request, None)
}

pub(super) async fn load(
	profile: ClientProfile,
	id: String,
) -> Result<Arc<WorkPortfolio>, &'static str> {
	let id = EntityId::new(id).map_err(|_| "The task ID is unavailable.")?;
	let reader = AgentClient::new(profile);
	let value = crate::background(async move { reader.work_detail(id).await })
		.await
		.map_err(|_| "Couldn’t load this task.")?
		.map_err(|_| "This task changed or is unavailable. Refresh to try again.")?;

	Ok(Arc::new(value))
}

pub(super) async fn read_item(
	profile: ClientProfile,
	request: ItemContextRequest,
	mode: ItemView,
) -> Result<(String, bool), ()> {
	let exact = request.clone();
	let Ok(Ok(ItemContextResult::Available { request: echoed, items, .. })) =
		crate::background(async move { AgentClient::new(profile).item_context(exact).await }).await
	else {
		return Err(());
	};

	if echoed != request {
		return Err(());
	}

	items.into_iter().find_map(|item| item_text(item, &request, mode)).ok_or(())
}

fn read(client: Client, selected: Signal<Option<String>>, compact: bool) -> impl IntoElement {
	let session = work::source(client);
	let selection = prelude::computed(move || Some((session.get()?, selected.get()?)));
	let disclosure = super::inputs::Disclosure::new(move || {
		selection.get();
	});

	prelude::when(
		move || selected.get().is_some(),
		move || {
			prelude::view()
				.flex_1()
				.gap(prelude::px(8.))
				.child(prelude::when(
					move || !compact,
					move || {
						work::actions().child(
							super::control("Back to tasks", move || selected.set(None))
								.flex_row()
								.items_center()
								.gap(prelude::px(5.))
								.px(prelude::px(2.))
								.child(crate::icon("chevron-left", 12., super::muted))
								.child(work::body("Tasks")),
						)
					},
				))
				.child(work::rows(observe(client, selected, move |data| {
					if compact {
						overview::preview(client, data)
					} else {
						contents(client, data, disclosure)
					}
				})))
		},
	)
}

fn contents(
	client: Client,
	portfolio: &Arc<WorkPortfolio>,
	disclosure: super::inputs::Disclosure,
) -> View {
	let mode = prelude::signal(None);
	let data = portfolio.clone();

	prelude::view().min_w_0().child(prelude::dynamic(move || task(client, &data, disclosure, mode)))
}

// Keep a single active form. The Work draft store owns unsent text while a
// different action is open, including an answer to a pending question.
fn task(
	client: Client,
	portfolio: &Arc<WorkPortfolio>,
	disclosure: super::inputs::Disclosure,
	mode: Signal<Option<SharedString>>,
) -> View {
	let work = &portfolio.works[0];
	let owner = work.owner_agent_id.clone();
	let title = work.title.clone();
	let display = client.snapshot.with_untracked(|s| {
		s.as_ref()
			.filter(|s| Client::chat_available(s, &owner))
			.map(|s| work::owner_label(s, &owner))
	});
	let delivered = work.assessment.as_ref().filter(|a| {
		work.state == WorkState::Completed && a.requirements_id == work.requirements.id
	});
	let receipt = portfolio
		.acceptances
		.iter()
		.find(|a| a.work_id == work.id && a.requirements.id == work.requirements.id);
	let status = if let Some(accepted) = receipt.filter(|_| delivered.is_some()) {
		assessment::acceptance_label(accepted.by_user, accepted.accepted_at_micros)
	} else {
		let state =
			portfolio.next.map(|n| list::status(n, work.state)).unwrap_or("Status unavailable");

		display.map_or_else(|| state.to_owned(), |name| format!("{name} ({state})"))
	};
	let editor = task_editor(client, portfolio, mode);
	let mut page = prelude::view().min_w_0().gap(prelude::px(14.)).child(
		prelude::view()
			.gap(prelude::px(4.))
			.child(
				prelude::view()
					.flex_row()
					.gap(prelude::px(8.))
					.items_center()
					.child(
						work::heading(&title)
							.flex_1()
							.min_w_0()
							.selectable(true)
							.text_size(prelude::px(19.))
							.line_height(prelude::px(26.))
							.font_weight(FontWeight::SEMIBOLD),
					)
					.when(editor.is_none(), |v| v.child(task_menu(client, portfolio, mode))),
			)
			.child(work::note(status).text_size(prelude::px(12.))),
	);

	if let Some(editor) = editor {
		return page.child(work::group().child(editor));
	}

	page = page.children(draft_flow(client, portfolio, false));

	if let Some(delivery) = delivered {
		page = page.child(delivery_summary(client, work, portfolio, delivery));
	} else {
		page = page
			.children(review::questions(client, work, portfolio))
			.children(reason(work))
			.children(next_action(client, work, portfolio));

		if !focused(portfolio) {
			page = page.child(requirements(work));
		}
	}

	if work.user_hold {
		page = page.child(work::note(
			"New assignments and completion are on hold. Running tasks can still return results.",
		));
	}

	if let Some(plan) = &portfolio.plan {
		page = page.child(plans::link(client, plan));
	}

	if !portfolio.links.is_empty()
		&& let Some(panel) = inputs::panel(client, work, portfolio, disclosure)
	{
		page = page.child(panel);
	}
	if portfolio.has_more {
		page = page.child(work::note(
			"More evidence is in storage. Ask the owner to review it before assessment.",
		));
	}
	if delivered.is_none() && !focused(portfolio) {
		page = page.child(results(client, work, portfolio));

		if let Some(panel) = assessment::review(client, work, portfolio) {
			page = page.child(panel);
		}
	}

	if let Some(panel) = feedback::pending(client, work, portfolio, false) {
		page = page.child(panel);
	}
	if let Some(accepted) = receipt
		&& let Some(panel) = feedback::delivery(client, work, portfolio, accepted)
	{
		page = page.child(panel);
	}
	if let Some(origin) = portfolio.method_origin.clone() {
		let id = origin.work_id.clone();

		page = page.child(super::disclosure("Method used", false, move || {
			let id = id.clone();
			let open =
				work::action("Open original task", move || super::open_work(client, id.clone()));

			methods::details(origin.clone(), open)
		}));
	}
	if let Some(earlier) = assessment::earlier_deliveries(client, portfolio) {
		page = page.child(earlier);
	}

	page.child(extra_details(client, portfolio.clone(), delivered.is_some()))
}

// Only an unambiguous, current reply from the owner can replace the assessment
// on first read. Files, mixed deliveries and incomplete pages keep the overview.
fn single_reply<'a>(work: &Work, results: &'a [WorkResult]) -> Option<&'a WorkResult> {
	let mut reply = None;

	for id in &work.assessment.as_ref()?.result_ids {
		let result = results.iter().find(|r| &r.id == id && r.work_id == work.id)?;

		if !matches!(result.source, ResultSource::NativeItem { .. }) {
			return None;
		}
		if result.native_contribution_id.is_some() {
			continue;
		}
		if reply.is_some()
			|| result.instruction_id.is_some()
			|| result.agent_id != work.owner_agent_id
			|| result.requirements_id != work.requirements.id
		{
			return None;
		}

		reply = Some(result);
	}

	reply
}

fn delivery_summary(
	client: Client,
	work: &Work,
	portfolio: &WorkPortfolio,
	delivery: &WorkAssessment,
) -> View {
	let reply = single_reply(work, &portfolio.results);
	let mut summary = prelude::view().gap(prelude::px(10.));

	if let Some(result) = reply {
		let limits =
			if result.limits.trim().is_empty() { &delivery.limits } else { &result.limits };

		summary = summary
			.child(original_item(
				client,
				result_request(client, result),
				Some(result.summary.clone()),
			))
			.when(!limits.trim().is_empty(), |v| {
				v.child(work::note(format!("Limits: {limits}")).selectable(true))
			});
	} else {
		summary = summary.child(assessment_summary(delivery));
	}

	let mut included = delivery
		.result_ids
		.iter()
		.filter_map(|id| portfolio.results.iter().find(|r| &r.id == id && r.work_id == work.id))
		.collect::<Vec<_>>();
	let missing = included.len() != delivery.result_ids.len();

	included.sort_by_key(|r| !matches!(r.source, ResultSource::Artifact { .. }));

	let mut contributions = Vec::new();

	for result in included {
		if reply.is_some_and(|r| r.id == result.id) {
			continue;
		}
		if matches!(result.source, ResultSource::NativeItem { .. })
			&& result.native_contribution_id.is_some()
		{
			let label = portfolio
				.native_contributions
				.iter()
				.find(|n| {
					Some(&n.id) == result.native_contribution_id.as_ref()
						&& n.work_id == result.work_id
				})
				.map(|n| timeline::assignment_label(&n.instruction).to_owned());

			contributions.push((label, result.clone()));

			continue;
		}

		summary = summary.child(match &result.source {
			ResultSource::Artifact { path, sha256 } =>
				files::delivery(client, path, sha256, draft_title(portfolio, result)),
			ResultSource::NativeItem { .. } => read_source(client, result),
		});

		if !result.limits.trim().is_empty() && result.limits.trim() != delivery.limits.trim() {
			summary = summary
				.child(work::note(format!("Result limits: {}", result.limits)).selectable(true));
		}
	}

	if !contributions.is_empty() {
		summary = summary.child(super::disclosure(
			format!("Subagent contributions ({})", contributions.len()),
			false,
			move || {
				prelude::view().gap(prelude::px(14.)).children(contributions.iter().map(
					|(label, r)| {
						prelude::view()
							.gap(prelude::px(4.))
							.when_some(label.as_deref(), |v, title| {
								v.child(work::heading(title).number_of_lines(2).selectable(true))
							})
							.child(work::body(&r.summary).selectable(true))
							.when(!r.limits.is_empty(), |v| {
								v.child(
									work::note(format!("Limits: {}", r.limits)).selectable(true),
								)
							})
					},
				))
			},
		));
	}
	if missing {
		summary = summary.child(work::note("An original result is outside this page of evidence."));
	}

	summary
}

fn assessment_summary(delivery: &WorkAssessment) -> View {
	prelude::view()
		.gap(prelude::px(10.))
		.child(timeline::response(&delivery.summary))
		.when(!delivery.limits.trim().is_empty(), |v| {
			v.child(work::note(format!("Limits: {}", delivery.limits)).selectable(true))
		})
}

// The menu opens one editor at a time. It is mounted with this exact set of
// requirements, so a new revision cannot submit another revision's draft.
fn task_menu(
	client: Client,
	data: &WorkPortfolio,
	mode: Signal<Option<SharedString>>,
) -> impl IntoElement {
	let work = &data.works[0];
	let owner = work.owner_agent_id.clone();
	let title = work.title.clone();
	let editable = !work.user_hold && matches!(work.state, WorkState::Open | WorkState::Blocked);
	let pause = (editable && data.plan.as_ref().is_none_or(|p| p.started))
		.then(|| hold_action(work))
		.flatten();
	let share = review::sharing(client, work, data);
	let question = Draft::new(&work.id, &work.requirements.id, Form::Decision(None));
	let revision = Draft::new(&work.id, &work.requirements.id, Form::Requirements);
	let show_chat = !chat_next(data);
	let can_revise = work.state != WorkState::Cancelled;
	let can_pause = pause.is_some();

	nsh_base::menu_button()
		.accessibility_label("Task actions")
		.tooltip(overlay::hint("Task actions"))
		.w(prelude::px(24.))
		.h(prelude::px(24.))
		.cursor_pointer()
		.rounded(prelude::px(6.))
		.items_center()
		.justify_center()
		.hover(|v| v.bg(|| prelude::rgba(settings::palette().hover_fill())))
		.focus_visible(|v| v.bg(|| prelude::rgba(settings::accent_fill(0x38))))
		.items(move || {
			let busy = client.busy.get() || !client.connected.get();
			let mut items = Vec::new();

			if show_chat {
				items.push(MenuButtonItem::new("chat", "Open original chat"));
			}
			if editable {
				let name =
					if question.has_text() { "Resume question…" } else { "Add question…" };

				items.push(MenuButtonItem::new("question", name));
				items.push(MenuButtonItem::new("dependency", "Add dependency…"));
			}
			if can_revise {
				let name = if revision.has_text() {
					"Resume revision…"
				} else {
					"Revise requirements…"
				};

				items.push(MenuButtonItem::new("requirements", name));
			}

			if let Some(WorkCommand::ShareOverview { shared, .. }) = &share {
				let name = if *shared { "Share status…" } else { "Stop sharing status…" };

				items.push(MenuButtonItem::new("sharing", name));
			}

			if can_pause {
				items.push(
					MenuButtonItem::new("hold", "Put on hold")
						.subtitle(
							"Pause new assignments and completion. Running tasks can still finish.",
						)
						.disabled(busy),
				);
			}

			items
		})
		.on_select(move |id: &SharedString| match id.as_ref() {
			"chat" => super::open_task_chat(client, &owner, Some(&title)),
			"hold" => {
				if let Some(op) = pause.as_ref()
					&& !client.busy.get_untracked()
					&& client.connected.get_untracked()
				{
					client.action(op.clone());
				}
			},
			_ => mode.set(Some(id.clone())),
		})
		.child(
			prelude::text("•••")
				.text_size(prelude::px(10.))
				.text_color(|| prelude::rgb(super::muted())),
		)
}

fn task_editor(
	client: Client,
	data: &WorkPortfolio,
	mode: Signal<Option<SharedString>>,
) -> Option<View> {
	let work = &data.works[0];
	let close = move || mode.set(None);

	match mode.get()?.as_ref() {
		"question" => Some(review::ask(client, work, close)),
		"dependency" => inputs::add_input(client, work, data, close),
		"requirements" => assessment::revise(client, work, close),
		"sharing" => {
			let share = review::sharing(client, work, data)?;

			review::share(client, work, share, close)
		},
		_ => None,
	}
}

fn extra_details(client: Client, data: Arc<WorkPortfolio>, completed: bool) -> View {
	work::group().child(super::disclosure("Details", false, move || {
		let work = &data.works[0];
		let mut extra = prelude::view().gap(prelude::px(10.));

		if completed {
			if let Some(assessment) = &work.assessment
				&& single_reply(work, &data.results).is_some()
			{
				extra =
					extra.child(work::heading("Acceptance")).child(assessment_summary(assessment));
			}

			extra = extra
				.when(
					work.requirements.goal.trim() != work.title.trim()
						|| work.requirements.criteria.trim() != work.requirements.goal.trim(),
					|v| v.child(work::heading("Original request")),
				)
				.child(requirements(work))
				.child(results(client, work, &data));
		}
		if focused(&data) {
			extra = extra.child(requirements(work)).child(results(client, work, &data));
		}

		extra = extra.children(review::history(work, &data));

		let more = data.clone();

		extra.child(usage::recorded(client, work)).child(super::disclosure(
			"Activity and identifiers",
			false,
			move || details(client, &more.works[0], &more),
		))
	}))
}

fn requirements(work: &Work) -> View {
	let r = &work.requirements;

	prelude::view()
		.gap(prelude::px(5.))
		.when(r.goal.trim() != work.title.trim(), |v| v.child(work::body(&r.goal).selectable(true)))
		.when(r.criteria.trim() != r.goal.trim(), |v| {
			v.child(work::note(format!("Completion criteria: {}", r.criteria)).selectable(true))
		})
}

fn contributor(client: Client, id: &str) -> String {
	client
		.snapshot
		.with_untracked(|s| s.as_ref().map_or_else(|| id.to_owned(), |s| work::owner_label(s, id)))
}

fn draft_title<'a>(portfolio: &'a WorkPortfolio, result: &WorkResult) -> Option<&'a str> {
	portfolio
		.file_drafts
		.iter()
		.find(|d| d.result_ids.contains(&result.id))
		.map(|d| d.title.as_str())
}

fn results(client: Client, work: &Work, portfolio: &WorkPortfolio) -> View {
	let mut panel = prelude::view().gap(prelude::px(10.));

	for result in portfolio.results.iter().filter(|r| r.work_id == work.id) {
		if work.state != WorkState::Completed
			&& matches!(result.source, ResultSource::Artifact { .. })
			&& portfolio.file_drafts.iter().any(|d| {
				(portfolio.file_drafts.len() > 1 || d.files.len() > 1)
					&& d.result_ids.contains(&result.id)
			}) {
			continue;
		}

		let included = work.assessment.as_ref().filter(|a| {
			work.state == WorkState::Completed
				&& a.requirements_id == work.requirements.id
				&& a.result_ids.contains(&result.id)
		});
		let mut row = result_view(
			client,
			result,
			contributor(client, &result.agent_id),
			included,
			draft_title(portfolio, result),
		);

		if let Some(check) = assessment::earlier(client, work, portfolio, result) {
			row = row.child(check);
		}

		panel = panel.child(work::group().child(row));
	}

	panel
}

fn details(client: Client, work: &Work, portfolio: &WorkPortfolio) -> View {
	let mut page = prelude::view().gap(prelude::px(8.));
	let mut ids = format!(
		"Task: {}\nRequirements: {}\nSource: {}",
		work.id, work.requirements.id, work.requirements.source
	);

	if let Some(a) = &work.assessment {
		if let Some(receipt) = portfolio
			.acceptances
			.iter()
			.find(|r| r.work_id == work.id && r.requirements.id == a.requirements_id)
		{
			let recorder = if receipt.by_user {
				"You".to_owned()
			} else {
				contributor(client, &work.owner_agent_id)
			};

			ids.push_str(&format!("\nAcceptance recorded by: {recorder}"));
		}

		ids.push_str(&format!("\nAccepted results: {}", a.result_ids.join(", ")));

		if !a.input_check_ids.is_empty() {
			ids.push_str(&format!("\nInput checks: {}", a.input_check_ids.join(", ")));
		}
	}

	page = page.child(work::note(ids).selectable(true));

	for draft in &portfolio.file_drafts {
		let mut info = draft.title.clone();

		if let Some(id) = &draft.revision {
			info.push_str(&format!("\nDraft version: {id}"));
		}
		if let Some(id) = &draft.publication {
			info.push_str(&format!("\nPublished version: {id}"));
		}

		page = page.child(work::note(info).selectable(true));
	}

	if independent_delivery(work, portfolio) {
		page = page.child(work::note("No dependencies."));
	}

	for material in portfolio.materials.iter().filter(|m| m.work_id == work.id) {
		page = page.child(
			work::group()
				.child(work::heading(format!("Material: {}", material.title)))
				.child(files::reference(client, &material.reference, material.sha256.as_deref())),
		);
	}
	for request in portfolio.collaborations.iter().filter(|r| r.work_id == work.id) {
		page = page.child(contribution(
			client,
			request,
			contributor(client, &request.recipient_agent_id),
		));
	}
	for native in portfolio.native_contributions.iter().filter(|n| n.work_id == work.id) {
		page = page.child(
			work::group()
				.child(work::heading(format!("Subagent: {}", native.id)))
				.child(work::body(&native.instruction).selectable(true))
				.child(work::note(format!(
					"Requirements: {}\nThread: {}",
					native.requirements_id,
					native
						.child_thread_id
						.as_deref()
						.unwrap_or("Unconfirmed. Check history before starting another Subagent.")
				))),
		);
	}

	page
}

fn contribution(client: Client, request: &CollaborationRequest, name: String) -> View {
	let status = match request.state {
		CollaborationState::Pending => "Pending",
		CollaborationState::Accepted => "Accepted",
		CollaborationState::Returned => "Returned",
		CollaborationState::Closed => "Closed",
	};
	let recipient = request.recipient_agent_id.clone();

	work::group()
		.child(work::heading(format!("Collaboration with {name} ({status})")))
		.child(work::note(if request.required {
			"Required contribution"
		} else {
			"Optional contribution"
		}))
		.child(work::body(&request.instruction.text).selectable(true))
		.child(work::note(format!(
			"Requirements: {}\nInstruction: {}",
			request.instruction.requirements_id, request.instruction.id
		)))
		.when_some(request.outcome.as_ref(), |v, outcome| {
			v.child(work::note(format!("Outcome: {}", outcome.replace('_', " "))))
		})
		.when_some(request.note.as_ref(), |v, message| v.child(work::note(message)))
		.child(work::actions().child(work::action("Open contributor", move || {
			super::open_task_chat(client, &recipient, None)
		})))
}

fn focused(p: &WorkPortfolio) -> bool {
	matches!(p.next, Some(WorkNext::Blocked | WorkNext::Decision | WorkNext::Inputs))
}

fn chat_next(p: &WorkPortfolio) -> bool {
	matches!(p.next, Some(WorkNext::Blocked | WorkNext::Assigned))
		&& p.works.first().is_some_and(|w| !w.user_hold)
}

fn ready(p: &WorkPortfolio) -> bool {
	p.plan.is_none() && p.next == Some(WorkNext::Ready)
}

fn start_control(client: Client, work: &Work, p: &WorkPortfolio) -> Option<ButtonElement> {
	if !ready(p) || work.user_hold || work.state != WorkState::Open {
		return None;
	}

	let owner = work.owner_agent_id.clone();
	let request = AgentActionDto::ManageWork {
		agent_id: EntityId::new(&owner).ok()?,
		command: WorkCommand::Start {
			reply: None,
			work_id: work.id.clone(),
			expected_requirements: work.requirements.id.clone(),
		},
	};
	let help = "Send the saved request to the owner. Uses account quota.";

	Some(
		super::primary("Start task", move || {
			if client.busy.get_untracked() {
				return;
			}

			let owner = owner.clone();

			client.track(request.clone(), move |result| match result {
				ActionResult::Accepted(_) => client.open(owner),
				ActionResult::Rejected => client.refresh(),
				ActionResult::Unknown => client
					.error("Start status is unknown. Check this task before trying again.".into()),
			});
		})
		.accessibility_description(help)
		.tooltip(overlay::hint(help))
		.disabled(move || client.busy.get() || !client.connected.get()),
	)
}

fn release_control(client: Client, work: &Work) -> Option<ButtonElement> {
	let change = hold_action(work)?;
	let help = "Allow new assignments and completion again.";

	Some(
		work::action("Release hold", move || client.action(change.clone()))
			.accessibility_description(help)
			.tooltip(overlay::hint(help))
			.disabled(move || client.busy.get()),
	)
}

fn hold_action(work: &Work) -> Option<AgentActionDto> {
	if !matches!(work.state, WorkState::Open | WorkState::Blocked) {
		return None;
	}

	let pause = !work.user_hold;

	Some(AgentActionDto::ManageWork {
		agent_id: EntityId::new(&work.owner_agent_id).ok()?,
		command: WorkCommand::SetHold {
			work_id: work.id.clone(),
			expected_requirements: work.requirements.id.clone(),
			held: pause,
		},
	})
}

fn result_view(
	client: Client,
	result: &WorkResult,
	contributor: String,
	included: Option<&WorkAssessment>,
	draft: Option<&str>,
) -> View {
	let mut ids = format!("Result: {}\nRequirements: {}", result.id, result.requirements_id);

	if let ResultSource::NativeItem { thread_id, turn_id, item_id } = &result.source {
		ids.push_str(&format!("\nThread: {thread_id}\nTurn: {turn_id}\nItem: {item_id}"));
	}

	let panel = prelude::view()
		.gap(prelude::px(5.))
		.when(included.is_none_or(|a| a.summary.trim() != result.summary.trim()), |v| {
			v.child(timeline::response(&result.summary))
		})
		.when(contributor != result.agent_id, |v| {
			v.child(work::note(format!("From {contributor}")))
		})
		.when(
			!result.limits.is_empty()
				&& included.is_none_or(|a| a.limits.trim() != result.limits.trim()),
			|v| v.child(work::note(format!("Limits: {}", result.limits)).selectable(true)),
		);

	match &result.source {
		ResultSource::Artifact { path, sha256 } =>
			panel.child(files::artifact(client, path, sha256, ids, draft)),
		ResultSource::NativeItem { .. } => {
			let request = result_request(client, result);
			let agent = result.agent_id.clone();

			panel.child(super::disclosure("Read source", false, move || {
				let id = agent.clone();

				prelude::view()
					.gap(prelude::px(8.))
					.child(native_item(client, request.clone()))
					.child(
						work::actions()
							.child(prelude::dynamic(move || {
								let available = client.snapshot.with(|s| {
									s.as_ref().is_some_and(|s| Client::chat_available(s, &id))
								});
								let id = id.clone();

								available.then(|| {
									work::action("Open chat", move || client.open(id.clone()))
								})
							}))
							.child(assessment::identities("Source details", ids.clone())),
					)
			}))
		},
	}
}

fn result_request(client: Client, result: &WorkResult) -> Option<ItemContextRequest> {
	let ResultSource::NativeItem { thread_id, turn_id, item_id } = &result.source else {
		return None;
	};
	let agent = result.agent_id.clone();
	let work = client
		.snapshot
		.get_untracked()
		.and_then(|s| {
			s.work_items
				.iter()
				.find(|w| w.codex_thread_id.as_ref() == Some(thread_id))
				.map(|w| w.id.clone())
		})
		.unwrap_or_else(|| agent.clone());

	item_request(&work, thread_id, turn_id, item_id)
}

fn item_text(
	item: AgentTimelineContent,
	request: &ItemContextRequest,
	mode: ItemView,
) -> Option<(String, bool)> {
	let AgentTimelineContent::Item {
		item_id,
		turn_id,
		kind,
		phase,
		text,
		activity,
		attachments,
		truncated,
		..
	} = item
	else {
		return None;
	};

	if item_id != request.item_id.as_str() || turn_id != request.turn_id.as_str() {
		return None;
	}
	if !matches!(mode, ItemView::Source)
		&& (kind != "agentMessage"
			|| phase.as_deref().is_some_and(|phase| phase != "final_answer")
			|| activity.is_some())
	{
		return None;
	}
	if matches!(mode, ItemView::CompleteReply) && (truncated || !attachments.is_empty()) {
		return None;
	}

	let value = if text.is_empty() {
		activity.map(|a| format!("{}\n{}", a.label, a.detail)).unwrap_or_default()
	} else {
		text
	};

	(!value.trim().is_empty()).then_some((value, truncated))
}

fn original_item(
	client: Client,
	request: Option<ItemContextRequest>,
	saved_summary: Option<String>,
) -> AnyElement {
	let mode = if saved_summary.is_some() { ItemView::CompleteReply } else { ItemView::Source };
	let source = prelude::resource(
		move || Some((client.profile.get()?, request.clone()?)),
		move |(profile, request), _| read_item(profile, request, mode),
	);

	prelude::dynamic(move || {
		if source.loading() {
			return prelude::view().child(work::note("Reading the original item…"));
		}

		source.with(|value| match (value, &saved_summary) {
			(Some((value, truncated)), _) => prelude::view()
				.child(timeline::response(value))
				.when(*truncated, |v| v.child(work::note("This item is incomplete."))),
			(None, Some(summary)) => prelude::view()
				.gap(prelude::px(5.))
				.child(work::note("Saved summary. Check Details for the original source."))
				.child(timeline::response(summary)),
			(None, None) =>
				prelude::view().child(work::note("The original message is unavailable.")),
		})
	})
}

#[cfg(test)]
mod tests {
	use std::{slice, sync::Arc};

	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::Root,
		prelude::{self, IntoElement, ParentElement as _, component},
	};

	use crate::{
		client::tests,
		work::{
			evidence::{self, ItemView},
			overview,
		},
	};
	use decodex_protocol::{
		AgentActionDto, AgentTimelineContent,
		work::{
			FileDraft, InputState, ResultSource, Work, WorkAssessment, WorkCommand, WorkDecision,
			WorkLink, WorkNext, WorkPortfolio, WorkRequirements, WorkResult, WorkState,
		},
	};

	fn venue() -> Work {
		Work {
			id: "venue".into(),
			owner_agent_id: "organizer".into(),
			project_id: None,
			title: "Venue capacity".into(),
			state: WorkState::Open,
			requirements: WorkRequirements {
				id: "capacity-80".into(),
				goal: "Check capacity".into(),
				criteria: "Seats for 80".into(),
				source: "event:81".into(),
			},
			reason: None,
			resume_condition: None,
			user_hold: false,
			assessment: None,
		}
	}

	#[test]
	fn a_pending_question_has_one_answer_form_per_reader_and_none_during_another_action() {
		#[component]
		fn Decision() -> impl IntoElement {
			let client = crate::Client::new();

			client.surface.set(crate::Section::Work);
			client.snapshot.set(Some(tests::snapshot(&["organizer"]).into()));

			overview::install(client, prelude::computed(|| false));

			let work = venue();
			let decision = WorkDecision {
				id: "choice".into(),
				work_id: work.id.clone(),
				requirements_id: work.requirements.id.clone(),
				question: "May we book the larger hall?".into(),
				requested_at_micros: 1,
				answer: None,
				answered_at_micros: None,
			};
			let data = Arc::new(WorkPortfolio {
				works: vec![work],
				decisions: vec![
					WorkDecision {
						requirements_id: "superseded".into(),
						question: "Old question".into(),
						..decision.clone()
					},
					decision,
				],
				next: Some(WorkNext::Decision),
				..Default::default()
			});

			prelude::view()
				.child(super::contents(client, &data, crate::work::inputs::Disclosure::new(|| ())))
				.child(overview::preview(client, &data))
				.child(super::task(
					client,
					&data,
					crate::work::inputs::Disclosure::new(|| ()),
					prelude::signal(Some("question".into())),
				))
		}

		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(360.), prelude::px(800.)));

		core.mount_root(&Root::of::<Decision>());

		let mounted = core.commit().unwrap();
		let actions = mounted
			.items
			.iter()
			.filter_map(|item| match item {
				MountItem::ViewProps { props, .. } => props.accessibility.label.as_deref(),
				_ => None,
			})
			.collect::<Vec<_>>();

		assert_eq!(actions.iter().filter(|name| **name == "Save answer").count(), 2, "{actions:?}");
		assert_eq!(
			actions.iter().filter(|name| **name == "Save question").count(),
			1,
			"{actions:?}"
		);
		assert_eq!(actions.iter().filter(|name| **name == "Details").count(), 1, "{actions:?}");

		for secondary in
			["Put on hold", "Add question…", "Share status…", "Continue in chat", "Add dependency…"]
		{
			assert!(!actions.contains(&secondary), "{actions:?}");
		}

		assert!(actions.contains(&"Details") && actions.contains(&"Full details"));
		assert!(!mounted.items.iter().any(
			|item| matches!(item, MountItem::Text { text, .. } if text.text == "Old question")
		));
	}

	#[test]
	fn the_inspector_reviews_the_whole_guide_without_highlighting_the_last_file() {
		#[component]
		fn Guide() -> impl IntoElement {
			let client = crate::Client::new();

			client.snapshot.set(Some(tests::snapshot(&["organizer"]).into()));

			overview::install(client, prelude::computed(|| false));

			let w = venue();
			let files = ["east.md", "notes.md", "west.md"].map(String::from).to_vec();
			let results = files
				.iter()
				.rev()
				.map(|name| WorkResult {
					id: name.clone(),
					work_id: w.id.clone(),
					agent_id: w.owner_agent_id.clone(),
					requirements_id: w.requirements.id.clone(),
					instruction_id: None,
					native_contribution_id: None,
					summary: format!("Guide ({name})"),
					limits: String::new(),
					source: ResultSource::Artifact {
						path: format!("/guide/{name}"),
						sha256: "a".repeat(64),
					},
				})
				.collect();
			let data = WorkPortfolio {
				file_drafts: vec![FileDraft {
					title: "Guide".into(),
					agent_id: w.owner_agent_id.clone(),
					writing: false,
					stopped: false,
					result_ids: files.clone(),
					files,
					sources: vec![],
					publication: None,
					revision: None,
				}],
				works: vec![w],
				results,
				next: Some(WorkNext::Review),
				..Default::default()
			};

			overview::preview(client, &data)
		}

		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(320.), prelude::px(700.)));

		core.mount_root(&Root::of::<Guide>());

		let mounted = core.commit().unwrap();
		let actions = mounted
			.items
			.iter()
			.filter_map(|item| match item {
				MountItem::ViewProps { props, .. } => props.accessibility.label.as_deref(),
				_ => None,
			})
			.collect::<Vec<_>>();

		assert!(actions.contains(&"Review results…"), "{actions:?}");
		assert!(!actions.contains(&"Review task"));
		assert_eq!(
			actions.iter().filter(|a| a.starts_with("Read ") && a.ends_with("in Decodex")).count(),
			3,
			"{actions:?}"
		);
		assert!(
			!mounted
				.items
				.iter()
				.any(|i| matches!(i,MountItem::Text{text,..} if text.text=="Result to review"))
		);
	}

	#[test]
	fn only_complete_records_can_rule_out_a_dependency() {
		let mut work = venue();
		let mut data = WorkPortfolio::default();

		assert!(!super::independent_delivery(&work, &data));

		work.state = WorkState::Completed;

		assert!(super::independent_delivery(&work, &data));

		data.has_more = true;

		assert!(!super::independent_delivery(&work, &data));

		data.has_more = false;

		data.links.push(WorkLink {
			work_id: work.id.clone(),
			id: "room".into(),
			downstream: true,
			related_work_id: "visit".into(),
			related_title: "Visit".into(),
			related_requirements_id: "r1".into(),
			state: InputState::Reference,
			changed_feedback_id: None,
		});

		assert!(super::independent_delivery(&work, &data));

		data.links[0].state = InputState::Checked;

		assert!(!super::independent_delivery(&work, &data));

		data.links[0].downstream = false;

		assert!(!super::independent_delivery(&work, &data));
	}

	#[test]
	fn only_one_accepted_owner_message_can_lead_the_delivery() {
		let mut work = venue();

		work.state = WorkState::Completed;
		work.assessment = Some(WorkAssessment {
			input_check_ids: vec![],
			requirements_id: work.requirements.id.clone(),
			result_ids: vec!["check".into(), "reply".into()],
			summary: "Verified seats".into(),
			limits: String::new(),
		});

		let reply = WorkResult {
			id: "reply".into(),
			work_id: work.id.clone(),
			agent_id: work.owner_agent_id.clone(),
			requirements_id: work.requirements.id.clone(),
			instruction_id: None,
			native_contribution_id: None,
			source: ResultSource::NativeItem {
				thread_id: "t".into(),
				turn_id: "a".into(),
				item_id: "m".into(),
			},
			summary: "80 seats".into(),
			limits: String::new(),
		};
		let mut check = WorkResult {
			id: "check".into(),
			native_contribution_id: Some("visit".into()),
			..reply.clone()
		};

		assert!(evidence::single_reply(&work, slice::from_ref(&reply)).is_none());
		assert!(evidence::single_reply(&work, slice::from_ref(&check)).is_none());

		let results = [check.clone(), reply.clone()];

		assert_eq!(evidence::single_reply(&work, &results), Some(&reply));

		check.native_contribution_id = None;

		assert!(evidence::single_reply(&work, &[check.clone(), reply.clone()]).is_none());

		check.source = ResultSource::Artifact { path: "map.pdf".into(), sha256: "0".repeat(64) };

		assert!(evidence::single_reply(&work, &[check, reply]).is_none());
	}

	#[test]
	fn an_automatic_preview_requires_exact_complete_message_text() {
		let request = evidence::item_request("venue", "t", "a", "m").unwrap();
		let item = |turn: &str, id: &str, kind: &str, truncated| AgentTimelineContent::Item {
			answers: vec![],
			turn_id: turn.into(),
			item_id: id.into(),
			kind: kind.into(),
			phase: None,
			text: "80 seats".into(),
			truncated,
			activity: None,
			collaboration: None,
			attachments: vec![],
		};
		let exact = item("a", "m", "agentMessage", false);

		assert_eq!(
			evidence::item_text(exact, &request, ItemView::CompleteReply),
			Some(("80 seats".into(), false))
		);

		for other in [
			item("a", "m", "agentMessage", true),
			item("a", "m", "commandExecution", false),
			item("b", "m", "agentMessage", false),
			item("a", "other", "agentMessage", false),
		] {
			assert!(evidence::item_text(other, &request, ItemView::CompleteReply).is_none());
		}
		for mode in [ItemView::Source, ItemView::SavedReply] {
			assert_eq!(
				evidence::item_text(item("a", "m", "agentMessage", true), &request, mode),
				Some(("80 seats".into(), true))
			);
		}

		let mut progress = item("a", "m", "agentMessage", false);

		if let AgentTimelineContent::Item { phase, .. } = &mut progress {
			*phase = Some("commentary".into());
		}

		assert!(evidence::item_text(progress, &request, ItemView::SavedReply).is_none());
	}

	#[test]
	fn pausing_only_changes_the_selected_outcome_and_revision() {
		let mut work = venue();
		let Some(AgentActionDto::ManageWork {
			agent_id,
			command: WorkCommand::SetHold { work_id, expected_requirements, held },
		}) = evidence::hold_action(&work)
		else {
			panic!("expected a user hold")
		};

		assert_eq!(agent_id.as_str(), "organizer");
		assert_eq!(work_id, "venue");
		assert_eq!(expected_requirements, "capacity-80");
		assert!(held);

		work.user_hold = true;
		work.state = WorkState::Blocked;

		assert!(matches!(
			evidence::hold_action(&work),
			Some(AgentActionDto::ManageWork {
				command: WorkCommand::SetHold { held: false, .. },
				..
			})
		));

		work.state = WorkState::Completed;

		assert!(evidence::hold_action(&work).is_none());
	}
}
