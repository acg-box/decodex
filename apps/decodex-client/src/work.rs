//! Views of saved outcomes, conversations and scheduled deliveries.
mod automations;
pub(crate) use automations::link::{Delivery, marker as schedule_marker};
mod context;
mod evidence;
mod exchanges;
mod files;
mod graph;
mod relations;
pub(crate) use relations::{Inspection, data::Brief};
mod guardian;
mod projects;
pub(crate) mod transcript;
mod usage;
mod viewer;

pub(crate) use exchanges::collaboration;
pub(crate) use graph::native_descendants;
pub(crate) use projects::add_project;

use crate::motion::scroll;
use decodex_protocol::{
	AgentSnapshotDto, AgentWorkItemDto, ClientProfile, EntityId,
	work::{Work, WorkState},
};
use nsh_base::{ButtonElement, MenuButtonItem, button, input, menu_button};
use nsh_core::prelude::{
	Accessible, AnyElement, ComponentBuilder, Element, FluentBuilder, FontWeight, Input,
	IntoElement, Memo, ParentElement, Scroll, SharedString, Signal, Styled, Text, View, batch,
	computed, dynamic, px, rgb, rgba, signal, text, view, when,
};

use crate::{Client, Section, icon};

pub(crate) fn panel(client: Client, section: Section) -> impl IntoElement {
	match section {
		Section::Work => portfolio(client),
		Section::Projects => projects::panel(client),
		Section::Automations => automations::panel(client),
		_ => view(),
	}
}

pub(crate) fn reset_inspector() {
	nsh_core::prelude::global::<Inspection>().set(Inspection::Overview);
}

pub(crate) fn open_speed(client: Client) {
	if let Some(id) = crate::composer::speed_target(client) {
		nsh_core::prelude::global::<Inspection>().set(Inspection::SubagentSpeed(id));
		crate::workspace::examine_graph();
	}
}

fn reference_header(title: impl Into<String>, back: Option<impl Fn() + 'static>) -> View {
	view()
		.flex_none()
		.flex_row()
		.items_center()
		.min_h(px(36.))
		.py(px(5.))
		.px(px(16.))
		.gap(px(4.))
		.when_some(back, |header, back| {
			header.child(
				control("Back to collaboration", back)
					.flex_row()
					.items_center()
					.gap(px(6.))
					.min_h(px(26.))
					.px(px(4.))
					.child(icon("chevron-left", 14., ink))
					.child(
						text("Back")
							.text_size(px(11.))
							.line_height(px(18.))
							.font_weight(FontWeight::MEDIUM)
							.text_color(|| rgb(ink())),
					),
			)
		})
		.child(
			text(title.into())
				.flex_1()
				.min_w_0()
				.font_weight(FontWeight::MEDIUM)
				.text_size(px(13.))
				.line_height(px(19.))
				.text_color(|| rgb(ink()))
				.truncate(),
		)
}

pub(crate) fn inspector(client: Client) -> View {
	let picked = nsh_core::prelude::global::<Inspection>();
	view().flex_1().min_h_0().min_w_0().overflow_hidden().child(dynamic(move || {
		let content = |title: String| {
			view().flex_1().min_h_0().child(reference_header(title, Some(reset_inspector)))
		};
		let pane = || view().flex_1().min_h_0().pl(px(16.)).pr(px(17.)).py(px(5.)).gap(px(8.));
		match picked.get() {
			Inspection::Overview => collaboration(client),
			Inspection::SubagentSpeed(work) => {
				let panel = content("Subagent speed".into());
				if crate::composer::speed_target(client).as_ref() != Some(&work) {
					return panel
						.child(exchanges::empty("This chat’s draft is unavailable.", None));
				}
				panel.child(pane().child(rows(crate::composer::speed_panel(client))))
			},
			Inspection::Edge { title, detail, .. } =>
				content(title).child(pane().child(rows(body(detail).selectable(true)))),
			Inspection::Actor { key, work: id, native } => content("Agent context".into())
				.child(pane().child(rows(context::panel(client, key, id, native.as_deref())))),
		}
	}))
}

pub(crate) fn dock(client: Client) -> View {
	relations::panel(client)
}

fn ink() -> u32 {
	crate::settings::ink()
}

fn muted() -> u32 {
	crate::settings::muted()
}

fn accent() -> u32 {
	crate::settings::accent()
}

fn tint() -> u32 {
	if crate::dark() { 0xffffff10 } else { 0x2619300d }
}

fn page(title: &'static str) -> View {
	view().flex_1().min_w(px(0.)).min_h(px(0.)).p(px(16.)).gap(px(12.)).child(
		text(title)
			.text_size(px(15.))
			.line_height(px(22.))
			.font_weight(FontWeight::SEMIBOLD)
			.text_color(|| rgb(ink())),
	)
}

fn rows(content: impl IntoElement) -> Scroll {
	scroll().flex_1().min_h(px(0.)).child(view().gap(px(12.)).pb(px(16.)).child(content))
}

fn actions() -> View {
	view().flex_row().items_center().flex_wrap().gap(px(6.))
}

fn group() -> View {
	view().gap(px(6.)).py(px(8.)).border_t_1().border_color(rgba(tint()))
}

fn heading(value: impl Into<String>) -> Text {
	text(value.into())
		.text_size(px(12.5))
		.line_height(px(19.))
		.font_weight(FontWeight::MEDIUM)
		.text_color(|| rgb(ink()))
}

fn body(value: impl Into<String>) -> Text {
	text(value.into()).text_size(px(12.5)).line_height(px(19.)).text_color(|| rgb(ink()))
}

fn note(value: impl Into<String>) -> Text {
	text(value.into()).text_size(px(11.5)).line_height(px(16.)).text_color(|| rgb(muted()))
}

fn control(name: impl Into<String>, press: impl Fn() + 'static) -> ButtonElement {
	button()
		.accessibility_label(name.into())
		.cursor_pointer()
		.rounded(px(6.))
		.min_h(px(28.))
		.px(px(8.))
		.py(px(4.))
		.justify_center()
		.hover(|s| s.bg(rgba(tint())))
		.focus_visible(|s| s.bg(rgba(0xe49a7038)))
		.active(|s| s.bg(rgba(0xe49a7048)))
		.on_press(press)
}

fn action(label: &'static str, press: impl Fn() + 'static) -> ButtonElement {
	control(label, press)
		.bg(rgba(tint()))
		.child(text(label).text_size(px(11.5)).line_height(px(16.)).text_color(|| rgb(ink())))
}

fn search(label: &'static str, query: Signal<String>) -> Input {
	input()
		.label(label)
		.placeholder(label)
		.value(move || query.get())
		.on_change(move |value: &str| query.set(value.to_owned()))
		.h(px(30.))
		.px(px(9.))
		.text_size(px(12.5))
		.text_color(|| rgb(ink()))
		.bg(rgba(tint()))
		.rounded(px(7.))
}

fn title<'a>(snapshot: &'a AgentSnapshotDto, item: &'a AgentWorkItemDto) -> &'a str {
	item.codex_thread_id
		.as_ref()
		.and_then(|id| snapshot.conversation_titles.get(id))
		.map_or(&item.title, String::as_str)
}

pub(crate) fn actor_title<'a>(
	snapshot: &'a AgentSnapshotDto,
	item: &'a AgentWorkItemDto,
) -> &'a str {
	snapshot
		.agents
		.iter()
		.find(|a| a.id == item.id)
		.map_or_else(|| title(snapshot, item), |a| &a.name)
}

fn agent_name<'a>(snapshot: &'a AgentSnapshotDto, id: &'a str) -> &'a str {
	snapshot.agents.iter().find(|agent| agent.id == id).map_or(id, |agent| &agent.name)
}

/// A daemon change invalidates open readers even when the same ID is still selected.
fn source(client: Client) -> Memo<Option<(ClientProfile, Option<EntityId>)>> {
	computed(move || {
		if !client.connected.get() {
			return None;
		}
		let snapshot = client.snapshot.get()?;
		Some((client.profile.get()?, snapshot.runtime_source.clone()))
	})
}

fn state(work: &Work) -> &'static str {
	match work.state {
		WorkState::Blocked if work.user_hold => "Paused",
		WorkState::Blocked => "Blocked",
		WorkState::Open => "Open",
		WorkState::Completed => "Completed",
		WorkState::Cancelled => "Cancelled",
	}
}

pub(crate) fn open_work(client: Client, id: String) {
	batch(|| {
		client.work_detail.set(Some(id));
		client.section.set(Section::Work);
		client.search.set(false);
	});
}

fn portfolio(client: Client) -> View {
	let selected = client.work_detail;
	let reviews = signal(false);
	let query = signal(String::new());
	let saved = crate::settings::preference(STATUS_KEY, None);
	let status = signal(
		STATUSES.into_iter().find(|s| Some(*s) == saved.as_deref()).unwrap_or("All statuses"),
	);
	let project_filter = signal(None::<String>);
	let detail = evidence::reader(client, selected);
	page("Work")
		.child(when(
			move || selected.get().is_none() && !reviews.get(),
			move || {
				view()
					.gap(px(8.))
					.flex_1()
					.child(search("Search Work", query))
					.child(
						filters(client, status, project_filter)
							.child(action("Guardian history", move || reviews.set(true))),
					)
					.child(rows(dynamic(move || {
						let Some(snapshot) = client.snapshot.get() else {
							return view().child(note("Connect to read Work."));
						};
						let project = project_filter.get();
						view()
							.gap(px(12.))
							.child(work_list(
								&snapshot,
								&query.get().trim().to_lowercase(),
								status.get(),
								project.as_deref(),
								selected,
							))
							.when(snapshot.assistant.agent_id.is_some(), |v| {
								v.child(assistant_summary(client, &snapshot))
							})
					})))
			},
		))
		.child(when(
			move || selected.get().is_none() && reviews.get(),
			move || guardian::panel(client, reviews),
		))
		.child(detail)
}

const STATUS_KEY: &str = "DecodexWorkListStatus";
const STATUSES: [&str; 6] = ["All statuses", "Open", "Blocked", "Paused", "Completed", "Cancelled"];

fn filters(client: Client, status: Signal<&'static str>, project: Signal<Option<String>>) -> View {
	actions()
		.child(dynamic(move || {
			let current = status.get();
			let items = STATUSES
				.into_iter()
				.map(|label| MenuButtonItem::new(label, label).checked(label == current))
				.collect::<Vec<_>>();
			filter_menu("Status", current, items, move |id| {
				if let Some(label) = STATUSES.into_iter().find(|name| *name == id) {
					let value = if label == "All statuses" { "" } else { label };
					crate::settings::preference(STATUS_KEY, Some(value));
					status.set(label);
				}
			})
		}))
		.child(dynamic(move || {
			let snapshot = client.snapshot.get()?;
			if snapshot.projects.is_empty() && project.get().is_none() {
				return None;
			}
			let current = project.get();
			let mut items =
				vec![MenuButtonItem::new("", "All projects").checked(current.is_none())];
			let mut label = if current.is_none() { "All projects" } else { "Unavailable project" };
			for p in &snapshot.projects {
				let selected = current.as_ref() == Some(&p.id);
				if selected {
					label = &p.name;
				}
				items.push(
					MenuButtonItem::new(p.id.clone(), p.name.clone())
						.subtitle(p.directory.clone())
						.checked(selected),
				);
			}
			Some(filter_menu("Project", label, items, move |id| {
				project.set((!id.is_empty()).then(|| id.to_owned()))
			}))
		}))
}

fn filter_menu(
	name: &str,
	label: &str,
	items: Vec<MenuButtonItem>,
	select: impl Fn(&str) + 'static,
) -> AnyElement {
	menu_button()
		.items(items)
		.accessibility_label(format!("{name}: {label}"))
		.cursor_pointer()
		.min_h(px(28.))
		.max_w(px(210.))
		.px(px(8.))
		.rounded(px(6.))
		.bg(rgba(tint()))
		.hover(|s| s.bg(rgba(0xe49a7024)))
		.focus_visible(|s| s.bg(rgba(0xe49a7038)))
		.flex_row()
		.gap(px(6.))
		.items_center()
		.child(body(label).number_of_lines(1).flex_shrink(1.))
		.child(icon("chevron-down", 10., muted))
		.on_select(move |id: &SharedString| select(id))
		.into_element()
}

fn assistant_summary(client: Client, snapshot: &AgentSnapshotDto) -> View {
	let assistant = &snapshot.assistant;
	let active = assistant.wakes.iter().filter(|w| w.due_at_micros.is_some()).count();
	group()
		.child(
			actions()
				.child(action("Open Assistant", move || client.assistant()))
				.child(note(format!("Teams ({})", assistant.teams.len())))
				.child(note(format!("Active duties ({active})"))),
		)
		.children(
			assistant
				.teams
				.iter()
				.map(|team| note(format!("{} (members: {})", team.name, team.members.len()))),
		)
		.when(assistant.context_pending, |v| {
			v.child(note(
				"Context refresh is pending confirmation. You can continue in the current conversation.",
			))
		})
}

fn work_list(
	snapshot: &AgentSnapshotDto,
	query: &str,
	status: &str,
	project_filter: Option<&str>,
	selected: Signal<Option<String>>,
) -> View {
	let mut list = view().gap(px(12.));
	let mut count = 0;
	for project in snapshot.projects.iter().map(Some).chain(std::iter::once(None)) {
		if project_filter.is_some() && project_filter != project.map(|p| p.id.as_str()) {
			continue;
		}
		let mut section =
			view().gap(px(4.)).child(heading(project.map_or("No Project", |p| &p.name)));
		let mut empty = true;
		for work in &snapshot.portfolio.works {
			if work.project_id.as_deref() != project.map(|p| p.id.as_str())
				|| status != "All statuses" && status != state(work)
				|| !work.title.to_lowercase().contains(query)
			{
				continue;
			}
			count += 1;
			empty = false;
			let id = work.id.clone();
			let owner = agent_name(snapshot, &work.owner_agent_id);
			let waiting = snapshot.portfolio.awaiting_assessment.contains(&id);
			let status = if waiting { "Open (awaiting assessment)" } else { state(work) };
			section = section.child(
				control(format!("{} ({status})", work.title), move || {
					selected.set(Some(id.clone()))
				})
				.child(
					view()
						.flex_row()
						.items_center()
						.gap(px(10.))
						.child(icon("activity-work", 15., muted))
						.child(
							view()
								.flex_1()
								.min_w(px(0.))
								.gap(px(2.))
								.child(body(work.title.clone()).font_weight(FontWeight::MEDIUM))
								.child(note(format!("Owner: {owner}"))),
						)
						.child(
							note(status).when(waiting || work.state == WorkState::Blocked, |t| {
								t.text_color(|| rgb(accent()))
							}),
						)
						.child(icon("forward", 12., muted)),
				),
			);
		}
		if !empty {
			list = list.child(section);
		}
	}

	if count == 0 {
		let message = if snapshot.portfolio.works.is_empty() {
			"Discuss your goal with an Agent to create Work."
		} else {
			"No matching Work in this list."
		};
		list = list.child(note(message));
	}
	list.when(snapshot.portfolio.has_more, |v| {
		v.child(note("More Work and evidence are available in storage."))
	})
}
