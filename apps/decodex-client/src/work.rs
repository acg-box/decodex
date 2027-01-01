//! Views of saved outcomes, conversations and scheduled deliveries.
pub(crate) mod files;
pub(crate) mod keep;
pub(crate) mod overview;
pub(crate) mod reply;
pub(crate) mod saved;
pub(crate) mod transcript;

mod assessment;
mod automations;
mod context;
mod delivery;
mod drafts;
mod evidence;
mod exchanges;
mod feedback;
mod graph;
mod guardian;
mod inputs;
mod list;
mod projects;
mod relations;
mod review;
mod usage;
mod viewer;

pub(crate) use self::{
	automations::link::{Delivery, schedule_marker},
	exchanges::collaboration,
	feedback::turn_links,
	graph::{creation_label, message_note, native_descendants},
	list::work_pages,
	projects::add_project,
	relations::{Inspection, data::Brief, show_thread_in_graph},
};

use nsh_base::{ButtonElement, MenuButtonItem};
#[cfg(test)]
use nsh_core::{
	ApproxTextEngine, Core, MountItem,
	element::Root,
	prelude::{self, Component, Environment, EventKind, EventPayload, NoEvent, Scope},
};
use nsh_core::{
	keymap::When,
	prelude::{
		Accessible, AnyElement, ComponentBuilder, Composition, Element, FluentBuilder, FontWeight,
		Input, Interactive, IntoElement, IntoReactive, KeyOptions, Memo, ParentElement, Scroll,
		SharedString, Signal, Styled, Text, View, view,
	},
};

use crate::{
	Client, Section, composer, islands::status, motion, settings, sidebar, timeline, workspace,
};
use decodex_protocol::{
	AgentSnapshotDto, AgentWorkItemDto, ClientProfile, EntityId, NativeAgentDto,
	work::{WorkFilter, WorkQuery},
};
#[cfg(test)] use decodex_protocol::{work::WorkNext, work::WorkState};
use list::Location;
use overview::plans;

const STATUS_KEY: &str = "DecodexWorkListStatus";
const STATUSES: [&str; 12] = [
	"All statuses",
	"Needs your decision",
	"Review due",
	"Check inputs",
	"Open",
	"Blocked",
	"On hold",
	"Completed",
	"Cancelled",
	"Awaiting assessment",
	"Ready",
	"Waiting",
];

#[derive(Clone, PartialEq)]
pub(crate) struct Record {
	direction: String,
	label: String,
	detail: String,
	source: Option<std::rc::Rc<graph::EventSource>>,
}

#[derive(Clone, Copy, PartialEq)]
enum SearchOrigin {
	List,
	Map,
}

#[cfg(test)]
struct BoardFixture;
#[cfg(test)]
impl Component for BoardFixture {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		let client = Client::new();

		client.surface.set(Section::Work);

		overview::install(client, nsh_core::prelude::computed(|| false));

		let reviews = nsh_core::prelude::signal(false);

		view().flex_1().child(portfolio(client)).child(
			// NSH displays desktop menu items in AppKit, outside this test surface.
			view().absolute().label("Select map").on_press(move || {
				select_work_option(client, reviews, "map");
			}),
		)
	}
}

#[cfg(test)]
struct ConnectionDetailsFixture;
#[cfg(test)]
impl Component for ConnectionDetailsFixture {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		fn connection(from: &str, events: usize) -> Inspection {
			Inspection::Connection {
				from: from.into(),
				to: "reader".into(),
				records: (0..events)
					.map(|i| Record {
						direction: format!("{from} → Reader"),
						label: "Sent a message".into(),
						detail: String::new(),
						source: Some(std::rc::Rc::new(graph::EventSource {
							text: format!("Source item  {i}"),
							latest: None,
						})),
					})
					.collect(),
			}
		}

		let picked = prelude::global::<Inspection>();

		picked.set(connection("Route", 1));

		view()
			.w(nsh_core::prelude::px(480.))
			.h(nsh_core::prelude::px(540.))
			.child(control("Receive", move || picked.set(connection("Route", 2))))
			.child(control("Select another", move || picked.set(connection("Chart", 2))))
			.child(inspector(Client::new()))
	}
}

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

pub(crate) fn open_child(work: String, child: NativeAgentDto) {
	nsh_core::prelude::global::<Inspection>().set(Inspection::Actor {
		key: child.display_slot_key(&work),
		work,
		native: Some(Box::new(child)),
	});
	workspace::examine_graph();
}

pub(crate) fn open_speed(client: Client) {
	if let Some(id) = composer::speed_target(client) {
		nsh_core::prelude::global::<Inspection>().set(Inspection::SubagentSpeed(id));
		workspace::examine_graph();
	}
}

pub(crate) fn inspector(client: Client) -> View {
	let picked = nsh_core::prelude::global::<Inspection>();
	// New observations can replace the records without changing the selected link.
	let pair = nsh_core::prelude::computed(move || {
		picked.with(|inspection| match inspection {
			Inspection::Connection { from, to, .. } =>
				Some((from.min(to).clone(), from.max(to).clone())),
			_ => None,
		})
	});
	let show = nsh_core::prelude::signal(false);
	let reply = nsh_core::prelude::signal(false);

	nsh_core::prelude::effect(move || {
		pair.get();
		show.set(false);
		reply.set(false);
	});

	view().flex_1().min_h_0().min_w_0().overflow_hidden().child(nsh_core::prelude::dynamic(
		move || {
			let content = |title: String| {
				view().flex_1().min_h_0().child(reference_header(title, Some(reset_inspector)))
			};
			let pane = || {
				view()
					.flex_1()
					.min_h_0()
					.pl(nsh_core::prelude::px(16.))
					.pr(nsh_core::prelude::px(17.))
					.py(nsh_core::prelude::px(5.))
					.gap(nsh_core::prelude::px(8.))
			};

			match picked.get() {
				Inspection::Overview => overview::overview(client),
				Inspection::Collaboration => collaboration(client),
				Inspection::Outcome { id, trail } => overview::selected(client, id, trail),
				Inspection::SubagentSpeed(work) => {
					let panel = content("Subagent speed".into());

					if composer::speed_target(client).as_ref() != Some(&work) {
						return panel
							.child(exchanges::empty("This chat’s draft is unavailable.", None));
					}

					panel.child(pane().child(rows(composer::speed_panel(client))))
				},
				Inspection::Connection { records, .. } => {
					let title = if records.len() == 1 {
						records[0].label.clone()
					} else {
						format!("Relationship records ({})", records.len())
					};
					// A pair can have several completions. Never repeat one latest reply under each
					// event.
					let latest =
						records.iter().rev().find_map(|r| r.source.as_ref()?.latest.clone());
					let details = view()
						.gap(nsh_core::prelude::px(5.))
						.when_some(latest, |v, source| v.child(source.disclosure(client, reply)))
						.when(records.iter().any(|r| r.source.is_some()), |v| {
							v.child(actions().child(action(
								move || if show.get() { "Hide sources" } else { "Show sources" },
								move || show.update(|s| *s = !*s),
							)))
						})
						.children(records.iter().map(|r| {
							group()
								.when(records.len() > 1, |v| v.child(heading(&r.label)))
								.child(note(&r.direction).selectable(true))
								.when(!r.detail.is_empty(), |v| {
									v.child(body(&r.detail).selectable(true))
								})
								.when_some(r.source.clone(), |v, s| {
									v.child(nsh_core::prelude::when(
										move || show.get(),
										move || note(&s.text).selectable(true),
									))
								})
						}));

					content(title).child(pane().child(rows(details)))
				},
				Inspection::Edge { title, detail, .. } =>
					content(title).child(pane().child(rows(body(detail).selectable(true)))),
				Inspection::Actor { key, work: id, native } => content("Agent context".into())
					.child(pane().child(rows(context::panel(client, key, id, native.as_deref())))),
			}
		},
	))
}

pub(crate) fn dock(client: Client) -> View {
	relations::panel(client)
}

pub(crate) fn actor_title<'a>(
	snapshot: &'a AgentSnapshotDto,
	item: &'a AgentWorkItemDto,
) -> &'a str {
	snapshot
		.agents
		.iter()
		.find(|a| a.id == item.id)
		.filter(|a| !(sidebar::provisional(item) && a.name == item.title))
		.map_or_else(|| title(snapshot, item), |a| &a.name)
}

pub(crate) fn open_all(client: Client) {
	nsh_core::prelude::batch(|| {
		open_list(client);

		overview::request_all();
	});
}

pub(crate) fn open_list(client: Client) {
	nsh_core::prelude::batch(|| {
		overview::list_view();

		if client.surface.get_untracked() == Section::Work {
			workspace::reveal_work();
		}

		client.work_detail.set(None);
		client.section.set(Section::Work);
		client.search.set(false);
	});
}

pub(crate) fn open_work(client: Client, id: String) {
	nsh_core::prelude::batch(|| {
		client.work_detail.set(Some(id));

		if client.surface.get_untracked() == Section::Work {
			workspace::reveal_work();
		}

		client.section.set(Section::Work);
		client.search.set(false);
	});
}

fn reference_header(title: impl Into<String>, back: Option<impl Fn() + 'static>) -> View {
	view()
		.flex_none()
		.flex_row()
		.items_center()
		.min_h(nsh_core::prelude::px(36.))
		.py(nsh_core::prelude::px(5.))
		.px(nsh_core::prelude::px(16.))
		.gap(nsh_core::prelude::px(4.))
		.when_some(back, |header, back| {
			header.child(
				control("Back to overview", back)
					.flex_row()
					.items_center()
					.gap(nsh_core::prelude::px(6.))
					.min_h(nsh_core::prelude::px(26.))
					.px(nsh_core::prelude::px(4.))
					.child(crate::icon("chevron-left", 14., ink))
					.child(
						nsh_core::prelude::text("Back")
							.text_size(nsh_core::prelude::px(11.))
							.line_height(nsh_core::prelude::px(18.))
							.font_weight(FontWeight::MEDIUM)
							.text_color(|| nsh_core::prelude::rgb(ink())),
					),
			)
		})
		.child(
			nsh_core::prelude::text(title.into())
				.flex_1()
				.min_w_0()
				.font_weight(FontWeight::MEDIUM)
				.text_size(nsh_core::prelude::px(13.))
				.line_height(nsh_core::prelude::px(19.))
				.text_color(|| nsh_core::prelude::rgb(ink()))
				.truncate(),
		)
}

fn ink() -> u32 {
	settings::ink()
}

fn muted() -> u32 {
	settings::muted()
}

fn accent() -> u32 {
	settings::accent()
}

fn tint() -> u32 {
	if crate::dark() { 0xffffff10 } else { 0x2619300d }
}

fn page(title: &'static str) -> View {
	view()
		.flex_1()
		.min_w(nsh_core::prelude::px(0.))
		.min_h(nsh_core::prelude::px(0.))
		.p(nsh_core::prelude::px(16.))
		.gap(nsh_core::prelude::px(12.))
		.child(
			nsh_core::prelude::text(title)
				.text_size(nsh_core::prelude::px(15.))
				.line_height(nsh_core::prelude::px(22.))
				.font_weight(FontWeight::SEMIBOLD)
				.text_color(|| nsh_core::prelude::rgb(ink())),
		)
}

fn rows(content: impl IntoElement) -> Scroll {
	motion::scroll()
		.flex_1()
		.min_h(nsh_core::prelude::px(0.))
		.child(view().gap(nsh_core::prelude::px(12.)).pb(nsh_core::prelude::px(16.)).child(content))
}

fn actions() -> View {
	view().flex_row().items_center().flex_wrap().gap(nsh_core::prelude::px(6.))
}

fn group() -> View {
	view()
		.gap(nsh_core::prelude::px(6.))
		.py(nsh_core::prelude::px(8.))
		.border_t_1()
		.border_color(nsh_core::prelude::rgba(tint()))
}

fn disclosure(
	label: impl Into<String>,
	initial: bool,
	content: impl Fn() -> View + 'static,
) -> View {
	disclosure_with(label, nsh_core::prelude::signal(initial), content)
}

fn disclosure_with(
	label: impl Into<String>,
	expanded: Signal<bool>,
	content: impl Fn() -> View + 'static,
) -> View {
	let label = label.into();
	let open = nsh_core::prelude::computed(move || expanded.get());

	view()
		.min_w_0()
		.child(
			actions().child(
				control(label.clone(), move || expanded.update(|v| *v = !*v))
					.expanded(move || Some(open.get()))
					.flex_row()
					.items_center()
					.gap(nsh_core::prelude::px(6.))
					.px(nsh_core::prelude::px(2.))
					.child(timeline::arrow(open))
					.child(heading(label)),
			),
		)
		.child(motion::disclosure(open, None, content))
}

fn heading(value: impl Into<String>) -> Text {
	nsh_core::prelude::text(value.into())
		.text_size(nsh_core::prelude::px(12.5))
		.line_height(nsh_core::prelude::px(19.))
		.font_weight(FontWeight::MEDIUM)
		.text_color(|| nsh_core::prelude::rgb(ink()))
}

fn body(value: impl Into<String>) -> Text {
	nsh_core::prelude::text(value.into())
		.text_size(nsh_core::prelude::px(12.5))
		.line_height(nsh_core::prelude::px(19.))
		.text_color(|| nsh_core::prelude::rgb(ink()))
}

fn note(value: impl Into<String>) -> Text {
	nsh_core::prelude::text(value.into())
		.text_size(nsh_core::prelude::px(11.5))
		.line_height(nsh_core::prelude::px(16.))
		.text_color(|| nsh_core::prelude::rgb(muted()))
}

fn control(name: impl IntoReactive<SharedString>, press: impl Fn() + 'static) -> ButtonElement {
	nsh_base::button()
		.accessibility_label(name.into_reactive().map(Some))
		.cursor_pointer()
		.rounded(nsh_core::prelude::px(6.))
		.min_h(nsh_core::prelude::px(28.))
		.px(nsh_core::prelude::px(8.))
		.py(nsh_core::prelude::px(4.))
		.justify_center()
		.hover(|s| s.bg(|| nsh_core::prelude::rgba(settings::palette().hover_fill())))
		.focus_visible(|s| s.bg(|| nsh_core::prelude::rgba(settings::accent_fill(0x38))))
		.active(|s| s.bg(|| nsh_core::prelude::rgba(settings::accent_fill(0x48))))
		.disabled_style(|s| s.opacity(0.48))
		.on_press(press)
}

fn action(
	label: impl IntoReactive<SharedString> + Copy,
	press: impl Fn() + 'static,
) -> ButtonElement {
	control(label, press).bg(nsh_core::prelude::rgba(tint())).child(
		nsh_core::prelude::text(label)
			.text_size(nsh_core::prelude::px(11.5))
			.line_height(nsh_core::prelude::px(16.))
			.text_color(|| nsh_core::prelude::rgb(ink())),
	)
}

fn primary(label: &'static str, press: impl Fn() + 'static) -> ButtonElement {
	settings::primary_button(label, press)
		.rounded(nsh_core::prelude::px(6.))
		.min_h(nsh_core::prelude::px(29.))
		.px(nsh_core::prelude::px(11.))
		.py(nsh_core::prelude::px(4.))
		.child(
			nsh_core::prelude::text(label)
				.text_size(nsh_core::prelude::px(12.5))
				.line_height(nsh_core::prelude::px(19.))
				.font_weight(FontWeight::MEDIUM)
				.text_color(|| nsh_core::prelude::rgb(settings::palette().on_primary)),
		)
}

fn field(label: &'static str, query: Signal<String>) -> Input {
	nsh_base::input()
		.label(label)
		.placeholder(label)
		.value(move || query.get())
		.on_change(move |value: &str| {
			status::writing();

			query.set(value.to_owned())
		})
		.px(nsh_core::prelude::px(9.))
		.text_size(nsh_core::prelude::px(12.5))
		.text_color(|| nsh_core::prelude::rgb(ink()))
		.bg(nsh_core::prelude::rgba(tint()))
		.rounded(nsh_core::prelude::px(7.))
}

fn search(label: &'static str, query: Signal<String>) -> Input {
	field(label, query).h(nsh_core::prelude::px(30.))
}

fn response(label: &'static str, value: Signal<String>) -> Input {
	field(label, value)
		.multiline(true)
		.py(nsh_core::prelude::px(6.))
		.min_h(nsh_core::prelude::px(50.))
		.max_h(nsh_core::prelude::px(132.))
		.line_height(nsh_core::prelude::px(18.))
}

fn title<'a>(snapshot: &'a AgentSnapshotDto, item: &'a AgentWorkItemDto) -> &'a str {
	if sidebar::provisional(item) {
		return sidebar::chat_title(snapshot, item);
	}

	item.codex_thread_id
		.as_ref()
		.and_then(|id| snapshot.conversation_titles.get(id))
		.map_or(&item.title, String::as_str)
}

fn agent_name<'a>(snapshot: &'a AgentSnapshotDto, id: &'a str) -> &'a str {
	snapshot.agents.iter().find(|agent| agent.id == id).map_or(id, |agent| &agent.name)
}

fn open_task_chat(client: Client, id: &str, title: Option<&str>) {
	if !client
		.snapshot
		.with_untracked(|s| s.as_ref().is_some_and(|s| Client::chat_available(s, id)))
	{
		sidebar::preview_archived(client, id.to_owned());
	} else if let Some(title) = title {
		client.discuss_work(id, title);
	} else {
		client.open(id.to_owned());
	}
}

fn owner_action(client: Client, owner: String, title: Option<String>) -> impl IntoElement {
	let id = owner.clone();
	let available = nsh_core::prelude::computed(move || {
		client.snapshot.with(|s| s.as_ref().is_some_and(|s| Client::chat_available(s, &id)))
	});
	let continue_in_chat = title.is_some();

	action(
		move || {
			if continue_in_chat && available.get() {
				"Continue in chat"
			} else {
				"Open original chat"
			}
		},
		move || open_task_chat(client, &owner, title.as_deref()),
	)
}

fn owner_label(snapshot: &AgentSnapshotDto, id: &str) -> String {
	let name = snapshot
		.work_items
		.iter()
		.find(|w| w.id == id)
		.map_or_else(|| agent_name(snapshot, id), |w| actor_title(snapshot, w));

	if snapshot.agents.iter().any(|agent| agent.id != id && agent.name == name) {
		// Use the same display slot as the Agents graph. Commands always use the exact ID.
		return match snapshot.agent_slots.get(id) {
			Some(slot) => format!("{name} (A{slot})"),
			None => format!("{name} ({id})"),
		};
	}

	name.into()
}

/// A daemon change invalidates open readers even when the same ID is still selected.
fn source(client: Client) -> Memo<Option<(ClientProfile, Option<EntityId>)>> {
	nsh_core::prelude::computed(move || {
		if !client.connected.get() {
			return None;
		}

		let snapshot = client.snapshot.get()?;

		Some((client.profile.get()?, snapshot.runtime_source.clone()))
	})
}

fn version(client: Client) -> Option<(i64, String)> {
	client
		.snapshot
		.with(|s| s.as_ref().map(|s| (s.work_status.revision, s.work_status.local_day.clone())))
}

fn delivery_version(client: Client) -> Option<(i64, String, i64)> {
	client.snapshot.with(|s| {
		let status = &s.as_ref()?.work_status;

		Some((status.revision, status.local_day.clone(), status.latest_reply_link))
	})
}

fn portfolio(client: Client) -> View {
	let selected = client.work_detail;
	let reviews = nsh_core::prelude::signal(false);
	let query = nsh_core::prelude::signal(String::new());
	let saved = settings::preference(STATUS_KEY, None);
	let status = nsh_core::prelude::signal(
		STATUSES.into_iter().find(|s| Some(*s) == saved.as_deref()).unwrap_or("All statuses"),
	);
	let project_filter = overview::project_filter();
	let detail = evidence::reader(client, selected);
	let filter = nsh_core::prelude::computed(move || WorkQuery {
		project_id: project_filter.get(),
		search: query.get().trim().to_owned(),
		filter: status_filter(status.get()),
		after: None,
	});
	// Both views share one toolbar. Searching uses the list's
	// authorized query, never a partial filter of the visible dependency graph.
	let searching = nsh_core::prelude::signal(None::<SearchOrigin>);
	let location = Location::new(client, filter);

	nsh_core::prelude::effect(move || {
		if overview::pending_requested() {
			// The system menu has no project context. Clear filters here for
			// all entry points without changing the saved status preference.
			nsh_core::prelude::batch(|| {
				project_filter.set(None);
				reviews.set(false);
				searching.set(None);
				query.set(String::new());
				status.set("All statuses");
				location.first();

				overview::list_view();
			});
		} else if overview::mapping() {
			query.set(String::new());
			searching.set(None);
		}
	});

	let home = move || selected.get().is_none() && !reviews.get() && !overview::reviewing();
	let board = nsh_core::prelude::when(home, move || {
		let header = actions()
			.child(work_menu(client, reviews, project_filter))
			.child(nsh_core::prelude::when(
				move || project_filter.get().is_some() || searching.get().is_some(),
				move || project_menu(client, project_filter, "All projects"),
			))
			.child(view().flex_1())
			.child(search_toggle(searching, query));

		view()
			.gap(nsh_core::prelude::px(12.))
			.flex_1()
			.min_h_0()
			.child(header)
			.child(plans::entry(client))
			.child(
				nsh_core::prelude::when(overview::mapping, move || overview::map_panel(client))
					.otherwise(move || {
						view()
							.flex_1()
							.min_h_0()
							.gap(nsh_core::prelude::px(16.))
							.child(nsh_core::prelude::when(
								move || searching.get().is_some(),
								move || {
									actions()
										.child(work_search(searching, query))
										.child(status_menu(status))
								},
							))
							.child(nsh_core::prelude::when(
								move || searching.get().is_none() && status.get() != "All statuses",
								move || actions().child(status_menu(status)),
							))
							.child(list::panel(client, filter, selected, location))
					}),
			)
	});

	view().flex_1().min_w_0().min_h_0().items_center().p(nsh_core::prelude::px(20.)).child(
		view()
			.flex_1()
			.min_h_0()
			.min_w_0()
			.w_full()
			.max_w(move || nsh_core::prelude::px(if home() { 1_024. } else { 780. }))
			.child(board)
			.child(nsh_core::prelude::when(
				move || selected.get().is_none() && !overview::reviewing() && reviews.get(),
				move || guardian::panel(client, reviews),
			))
			.child(nsh_core::prelude::when(
				move || selected.get().is_none() && overview::reviewing(),
				move || plans::panel(client),
			))
			.child(detail),
	)
}

fn close_search(searching: Signal<Option<SearchOrigin>>, query: Signal<String>) {
	nsh_core::prelude::batch(|| {
		query.set(String::new());

		if matches!(searching.get_untracked(), Some(SearchOrigin::Map)) {
			overview::map_view();
		}

		searching.set(None);
	});
}

fn search_toggle(
	searching: Signal<Option<SearchOrigin>>,
	query: Signal<String>,
) -> impl IntoElement {
	nsh_core::prelude::dynamic(move || {
		let open = searching.get().is_some();
		let (name, glyph) = if open {
			("Close task search (Esc)", "close")
		} else {
			("Search and filter tasks", "activity-search")
		};

		workspace::toolbar_button(name, || false)
			.w(nsh_core::prelude::px(20.))
			.on_press(move || {
				if open {
					close_search(searching, query)
				} else {
					nsh_core::prelude::batch(|| {
						searching.set(Some(if overview::mapping() {
							SearchOrigin::Map
						} else {
							SearchOrigin::List
						}));

						overview::list_view();
					});
				}
			})
			.child(crate::icon(glyph, 15., muted))
	})
}

fn work_search(searching: Signal<Option<SearchOrigin>>, query: Signal<String>) -> Input {
	let focused = nsh_core::prelude::signal(false);
	let composing = nsh_core::prelude::signal(false);

	nsh_core::prelude::effect(move || {
		if focused.get() && !composing.get() {
			let options = KeyOptions { when: When::Always, for_focus: true, ..Default::default() };

			nsh_core::prelude::on_key_with("escape", options, move |_| {
				close_search(searching, query)
			});
		}
	});

	search("Search tasks", query)
		.on_focus(move || focused.set(true))
		.on_blur(move || focused.set(false))
		.on_composition_change(move |event: &Composition| composing.set(event.composing))
		.auto_focus(true)
		.flex_1()
		.min_w(nsh_core::prelude::px(128.))
}

fn work_menu(
	client: Client,
	reviews: Signal<bool>,
	project: Signal<Option<String>>,
) -> impl IntoElement {
	let list_title = move || if project.with(Option::is_some) { "Tasks" } else { "All tasks" };

	const MAP_TITLE: &str = "Task map";

	nsh_base::menu_button()
		.accessibility_label("Task views and options")
		.accessibility_hint("Switch between the list and map, or open more task actions.")
		.flex_row()
		.gap(nsh_core::prelude::px(5.))
		.px(nsh_core::prelude::px(5.))
		.h(nsh_core::prelude::px(30.))
		.items_center()
		.justify_start()
		// Keep the project picker in place when the view changes.
		.min_w(move || {
			let face = format!(
				"600 {}px {}",
				18. * nsh_core::prelude::font_scale(),
				settings::font_family()
			);
			let width = |label| nsh_core::prelude::measure_text(&face, label).0.ceil();

			nsh_core::prelude::px(width(list_title()).max(width(MAP_TITLE)) + 2. * 5. + 5. + 11.)
		})
		.cursor_pointer()
		.rounded(nsh_core::prelude::px(5.))
		.hover(|v| v.bg(|| nsh_core::prelude::rgba(settings::palette().hover_fill())))
		.focus_visible(|v| v.bg(|| nsh_core::prelude::rgba(settings::accent_fill(0x38))))
		.items(move || {
			let map = overview::mapping();
			let mut items = vec![
				MenuButtonItem::section(
					"",
					[
						MenuButtonItem::new("list", "List").checked(!map),
						MenuButtonItem::new("map", "Map").checked(map),
					],
				)
				.single_selection(true),
			];

			if keep::can_create(client) {
				items.push(MenuButtonItem::new("new", "New task…"));
			}

			items.push(MenuButtonItem::new("guardian", "Guardian history"));

			items
		})
		.on_select(move |id: &SharedString| select_work_option(client, reviews, id))
		.child(
			nsh_core::prelude::text(
				move || if overview::mapping() { MAP_TITLE } else { list_title() },
			)
			.text_size(nsh_core::prelude::px(18.))
			.line_height(nsh_core::prelude::px(25.))
			.font_weight(FontWeight::SEMIBOLD)
			.text_color(|| nsh_core::prelude::rgb(ink())),
		)
		.child(crate::icon("chevron-down", 11., muted))
}

fn select_work_option(client: Client, reviews: Signal<bool>, id: &str) {
	match id {
		"list" => overview::list_view(),
		"map" => overview::map_view(),
		"new" => keep::create(client),
		"guardian" => reviews.set(true),
		_ => (),
	}
}

fn status_filter(label: &str) -> WorkFilter {
	match label {
		"Needs your decision" => WorkFilter::Decision,
		"Review due" => WorkFilter::Due,
		"Check inputs" => WorkFilter::Inputs,
		"Open" => WorkFilter::Open,
		"Blocked" => WorkFilter::Blocked,
		"On hold" => WorkFilter::Paused,
		"Completed" => WorkFilter::Completed,
		"Cancelled" => WorkFilter::Cancelled,
		"Awaiting assessment" => WorkFilter::Review,
		"Ready" => WorkFilter::Ready,
		"Waiting" => WorkFilter::Waiting,
		_ => WorkFilter::All,
	}
}

fn status_menu(status: Signal<&'static str>) -> impl IntoElement {
	nsh_core::prelude::dynamic(move || {
		let current = status.get();
		let items = STATUSES
			.into_iter()
			.map(|label| MenuButtonItem::new(label, label).checked(label == current))
			.collect::<Vec<_>>();

		filter_menu("Status", current, items, move |id| {
			if let Some(label) = STATUSES.into_iter().find(|name| *name == id) {
				let value = if label == "All statuses" { "" } else { label };

				settings::preference(STATUS_KEY, Some(value));

				status.set(label);
			}
		})
	})
}

fn project_menu(
	client: Client,
	project: Signal<Option<String>>,
	empty: &'static str,
) -> impl IntoElement {
	nsh_core::prelude::dynamic(move || {
		let snapshot = client.snapshot.get()?;

		if snapshot.projects.is_empty() && project.get().is_none() {
			return None;
		}

		let current = project.get();
		let mut items = vec![MenuButtonItem::new("", empty).checked(current.is_none())];
		let mut label = if current.is_none() { empty } else { "Unavailable project" };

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
	})
}

fn filter_menu(
	name: &str,
	label: &str,
	items: Vec<MenuButtonItem>,
	select: impl Fn(&str) + 'static,
) -> AnyElement {
	nsh_base::menu_button()
		.items(items)
		.accessibility_label(format!("{name}: {label}"))
		.cursor_pointer()
		.min_h(nsh_core::prelude::px(28.))
		.max_w(nsh_core::prelude::px(210.))
		.px(nsh_core::prelude::px(8.))
		.rounded(nsh_core::prelude::px(6.))
		.bg(nsh_core::prelude::rgba(tint()))
		.hover(|s| s.bg(|| nsh_core::prelude::rgba(settings::accent_fill(0x24))))
		.focus_visible(|s| s.bg(|| nsh_core::prelude::rgba(settings::accent_fill(0x38))))
		.flex_row()
		.gap(nsh_core::prelude::px(6.))
		.items_center()
		.child(body(label).number_of_lines(1).flex_shrink(1.))
		.child(crate::icon("chevron-down", 10., muted))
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

#[cfg(test)]
#[test]
fn held_work_uses_the_same_label_in_the_list_and_status_filter() {
	let label = list::status(WorkNext::Paused, WorkState::Open);

	assert!(STATUSES.contains(&label));
	assert_eq!(status_filter(label), WorkFilter::Paused);
}

#[cfg(test)]
#[test]
fn opening_all_tasks_clears_the_task_scope_and_keeps_the_chat_project() {
	crate::client::tests::run(|client| {
		client.surface.set(Section::Work);
		client.project.set(Some("travel".into()));

		let saved = crate::settings::preference(STATUS_KEY, None);
		let (root, project) = nsh_core::element::create_root(|| {
			overview::install(client, nsh_core::prelude::computed(|| false));

			let project = overview::project_filter();
			let _board = portfolio(client);

			project.set(Some("research".into()));

			open_list(client);

			assert_eq!(project.get().as_deref(), Some("research"));

			overview::map_view();

			client.work_detail.set(Some("survey".into()));

			project
		});

		// The macOS menu runs outside the board's context.
		open_all(client);

		assert!(project.get().is_none());
		assert!(client.work_detail.get().is_none());
		assert!(!overview::mapping());
		assert!(!overview::pending_requested());
		assert_eq!(client.project.get().as_deref(), Some("travel"));
		assert_eq!(crate::settings::preference(STATUS_KEY, None), saved);

		root.dispose();
	});
}

#[cfg(test)]
#[test]
fn list_and_map_share_a_stable_toolbar_without_a_second_composer() {
	for width in [420., 760., 1_340.] {
		let window = prelude::size(nsh_core::prelude::px(width), nsh_core::prelude::px(650.));
		let mut core = Core::new(ApproxTextEngine, window);

		core.set_environment(Environment {
			window,
			os: nsh_core::platform::Os::MacOs,
			..Default::default()
		});
		core.mount_root(&Root::new::<BoardFixture>(|| ()));

		let mounted = core.commit().unwrap();
		let find = |label: &str| {
			mounted
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::ViewProps { id, props }
						if props.accessibility.label.as_deref() == Some(label) =>
						Some(*id),
					_ => None,
				})
				.unwrap_or_else(|| panic!("missing {label}"))
		};
		let map = find("Select map");
		let tools = [find("Task views and options"), find("Search and filter tasks")];
		let redundant = |item: &MountItem| {
			matches!(
				item,
				MountItem::ViewProps { props, .. } if matches!(
					props.accessibility.label.as_deref(),
					Some("Work view (Map)" | "Work view (List)" | "Project: All projects"
						| "New work" | "Close new work" | "Work request")
				)
			)
		};

		assert!(!mounted.items.iter().any(redundant));
		assert!(mounted.items.iter().any(|item| matches!(
			item, MountItem::Text { text, .. } if text.text == "All tasks"
		)));

		let bounds = |core: &Core<ApproxTextEngine>| {
			tools.map(|id| {
				let item = core.measure(id).unwrap();

				(item.page.x.0, item.page.y.0, item.frame.size.width.0)
			})
		};
		let before = bounds(&core);

		assert!(before.iter().all(|(x, _, w)| *x > 0. && x + w <= width));
		assert!(core.component_event(map, EventKind::Press, &EventPayload::None));

		let changed = core.commit().unwrap();

		assert!(!changed.items.iter().any(redundant));
		assert!(changed.items.iter().any(|item| matches!(
			item, MountItem::Text { text, .. } if text.text == "Task map"
		)));
		assert_eq!(before, bounds(&core));
	}
}

#[cfg(test)]
#[test]
fn closing_search_restores_the_view_that_opened_it() {
	crate::client::tests::run(|_| {
		let query = nsh_core::prelude::signal("Japan".to_owned());
		let search = nsh_core::prelude::signal(Some(SearchOrigin::Map));

		overview::list_view();

		close_search(search, query);

		assert!(query.get().is_empty());
		assert!(search.get().is_none());
		assert!(overview::mapping());

		overview::list_view();

		search.set(Some(SearchOrigin::List));

		close_search(search, query);

		assert!(!overview::mapping());
	});
}

#[cfg(test)]
#[test]
fn sources_stay_visible_while_the_same_connection_gets_another_event() {
	let mut core = Core::new(
		ApproxTextEngine,
		prelude::size(nsh_core::prelude::px(480.), nsh_core::prelude::px(540.)),
	);

	core.mount_root(&Root::new::<ConnectionDetailsFixture>(|| ()));

	let closed = core.commit().expect("relationship");
	let press = |core: &mut Core<ApproxTextEngine>, name: &str| {
		let target = closed
			.items
			.iter()
			.find_map(|i| match i {
				MountItem::ViewProps { id, props, .. }
					if props.accessibility.label.as_deref() == Some(name) =>
					Some(*id),
				_ => None,
			})
			.unwrap_or_else(|| panic!("missing {name}"));

		assert!(core.component_event(target, EventKind::Press, &EventPayload::None));

		core.commit().expect("changed relationship")
	};
	let has = |batch: &nsh_core::MountBatch, value: &str| {
		batch.items.iter().any(|i| matches!(i,MountItem::Text{text,..} if text.text==value))
	};
	let shown = press(&mut core, "Show sources");

	assert!(has(&shown, "Source item  0"));

	let added = press(&mut core, "Receive");

	assert!(has(&added, "Source item  1"));

	let switched = press(&mut core, "Select another");

	assert!(has(&switched, "Show sources") && !has(&switched, "Source item  0"));
}
