//! The right sidebar reads a selected source without navigating the main conversation.
#[path = "agent_collaboration_context.rs"] mod context;
#[path = "agent_report_reader.rs"] mod report_reader;
#[path = "agent_subagent_speed.rs"] mod subagent_speed;
#[path = "agent_collaboration_timing.rs"] mod timing;
#[path = "agent_turn_collaboration.rs"] mod turn_collaboration;

use std::mem;

use crate::{
	shell::agent_surface::{
		execution_dock,
		selectable_text::SelectableText,
		work_board::{
			board_topics,
			board_topics::Post,
			workbench::{
				collaboration,
				collaboration::{
					AgentClient, AgentSurface, AnyElement, BLUE, BODY, BODY_LINE_HEIGHT, BTreeMap,
					BTreeSet, Builder, CAPTION_SIZE, Context, Div, EntityId, Exchange,
					FluentBuilder, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
					PRIMARY, ParentElement, ReferencePage, Role, Row, SECONDARY, SharedString,
					SmoothControl, SmoothScrollArea, Stateful, StatefulInteractiveElement, Styled,
					Symbol, activity,
					activity::wording,
					markdown, ui_motion, ui_theme,
					ui_theme::{
						BODY_SIZE, CONTROL_SIZE, CONVERSATION_HEADER_HEIGHT, CONVERSATION_INSET,
						ColorScheme, NAVIGATION_ACTION_SIZE, NAVIGATION_DETAIL_SIZE,
						NAVIGATION_ROW_RADIUS, NAVIGATION_SECTION_GAP, NAVIGATION_TITLE_SIZE,
						PANEL_DIVIDER, WORKSPACE_GUTTER,
					},
					workspace_symbols,
				},
			},
		},
	},
	ui_empty,
	ui_motion::HoverHint as _,
	ui_theme::typography,
	ui_time,
};
use decodex_protocol::{
	AgentCollaborationDto, AgentTimelineContent, AgentWorkItemDto, ItemContextRequest,
	ItemContextResult, WireText,
};
use turn_collaboration::{Participant, ParticipantState};

struct DiscussionScope<'a> {
	work: &'a str,
	thread: Option<&'a str>,
	turn: Option<&'a str>,
	bound: bool,
	historical: bool,
}
impl DiscussionScope<'_> {
	fn contains(&self, row: &Row) -> bool {
		row.work == self.work && row.thread.as_deref() == self.thread
	}

	fn pending(&self, case: &Exchange) -> bool {
		!self.historical
			&& case.question.as_ref().is_some_and(|question| {
				question.pending
					&& question.work_id == self.work
					&& Some(question.thread_id.as_str()) == self.thread
			})
	}

	fn earlier(&self, case: &Exchange) -> bool {
		!self.historical
			&& (case.earlier
				|| (self.bound
					&& case.source_thread.as_deref() == self.thread
					&& case.source_turn.is_some()
					&& case.source_turn.as_deref() != self.turn))
	}
}

impl AgentSurface {
	fn clear_reference_source(&mut self) {
		self.work_board.collaboration.source_open = None;
		self.work_board.collaboration.original_text = None;
		self.work_board.collaboration.original_read = None;
	}

	pub(in crate::shell::agent_surface) fn reset_reference(&mut self) {
		self.work_board.reference = ReferencePage::Overview;
		self.work_board.reference_scroll = Default::default();

		self.work_board.reference_history.clear();
		self.clear_reference_source();
	}

	pub(in crate::shell::agent_surface::work_board) fn show_reference(
		&mut self,
		page: ReferencePage,
		cx: &mut Context<Self>,
	) {
		if self.work_board.reference != page {
			if page == ReferencePage::Overview {
				self.reset_reference();
			} else {
				let board = &mut self.work_board;

				board.reference_history.push((
					mem::replace(&mut board.reference, page),
					mem::take(&mut board.reference_scroll),
				));
				self.clear_reference_source();
			}
		}

		self.open_collaboration_sidebar();

		ui_motion::begin_interaction();

		cx.notify();
	}

	fn previous_reference(&mut self, cx: &mut Context<Self>) {
		let board = &mut self.work_board;

		(board.reference, board.reference_scroll) =
			board.reference_history.pop().unwrap_or_default();

		if board.reference == ReferencePage::Overview && board.view.picked_agent.take().is_some() {
			board.focus = None;
		}

		self.clear_reference_source();

		ui_motion::begin_interaction();

		cx.notify();
	}

	pub(in crate::shell::agent_surface) fn peek_conversation(
		&mut self,
		key: &str,
		cx: &mut Context<Self>,
	) {
		if let Some(thread) =
			self.factory_rows().into_iter().find(|row| row.key == key).and_then(|row| row.thread)
		{
			self.show_reference(
				ReferencePage::Conversation { key: key.into(), thread, message: None },
				cx,
			);
		}
	}

	fn discussion_calls<'a>(
		&'a self,
		thread: &'a str,
		turn: &'a str,
	) -> impl Iterator<Item = (&'a String, &'a AgentCollaborationDto)> {
		let bound =
			self.timeline.native.binding.as_ref().is_some_and(|binding| binding.thread == thread);

		self.timeline.native.entries.iter().filter_map(move |entry| match &entry.content {
			AgentTimelineContent::Item { turn_id, item_id, collaboration: Some(call), .. }
				if bound && turn_id == turn && call.sender_thread_id == thread =>
				Some((item_id, call)),
			_ => None,
		})
	}

	pub(in crate::shell::agent_surface::work_board) fn current_discussion_includes(
		&self,
		child: &str,
	) -> bool {
		let Some(binding) = self.timeline.native.binding.as_ref() else {
			return false;
		};
		let Some(turn) = self.latest_discussion_turn(&binding.thread) else {
			return false;
		};

		self.discussion_calls(&binding.thread, turn)
			.any(|(_, call)| call.receiver_thread_ids.iter().any(|id| id == child))
	}

	fn reference_link(
		&self,
		id: String,
		label: &str,
		icon: Symbol,
		action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
		cx: &mut Context<Self>,
	) -> AnyElement {
		self.reference_control(id, label.into(), action, cx)
			.justify_start()
			.px(gpui::px(0.))
			.bg(gpui::transparent_black())
			.text_color(ui_theme::rgb(BLUE))
			.child(workspace_symbols::icon_sized(icon, 13.))
			.child(label.to_owned())
			.smooth()
			.into_any_element()
	}

	pub(in crate::shell::agent_surface::work_board) fn reference_row(
		&self,
		id: String,
		title: String,
		detail: String,
		icon: Option<Symbol>,
		action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let arrow = format!("reference-arrow-{id}");
		let label = if detail.is_empty() {
			title.clone()
		} else if title.ends_with(['.', '?', '!', '。', '？', '！']) {
			format!("{title} {detail}")
		} else {
			format!("{title}. {detail}")
		};

		self.reference_control(id, label, action, cx)
			.w_full()
			.rounded(gpui::px(NAVIGATION_ROW_RADIUS))
			.justify_start()
			.items_center()
			.bg(gpui::transparent_black())
			.min_h(gpui::px(CONTROL_SIZE))
			.px(gpui::px(0.))
			.py(gpui::px(3.))
			.gap(gpui::px(8.))
			.when_some(icon, |row, icon| {
				row.child(
					gpui::div()
						.flex_none()
						.text_color(ui_theme::rgb(SECONDARY))
						.child(workspace_symbols::icon_sized(icon, NAVIGATION_ACTION_SIZE)),
				)
			})
			.child(
				gpui::div()
					.flex_1()
					.min_w_0()
					.flex()
					.flex_col()
					.child(
						gpui::div()
							.line_clamp(2)
							.text_ellipsis()
							.text_size(typography::text_size(NAVIGATION_TITLE_SIZE))
							.line_height(typography::text_size(19.))
							.text_color(ui_theme::rgb(PRIMARY))
							.child(title),
					)
					.when(!detail.is_empty(), |col| {
						col.child(
							gpui::div()
								.line_clamp(1)
								.text_ellipsis()
								.text_size(typography::text_size(NAVIGATION_DETAIL_SIZE))
								.font_weight(FontWeight::NORMAL)
								.text_color(ui_theme::rgb(SECONDARY))
								.line_height(typography::text_size(17.))
								.child(detail),
						)
					}),
			)
			.child(
				gpui::div()
					.flex_none()
					.text_color(ui_theme::rgb(SECONDARY))
					.child(workspace_symbols::process_chevron(arrow, false)),
			)
			.smooth()
			.into_any_element()
	}

	fn reference_content(
		&self,
		page: &ReferencePage,
		cx: &mut Context<Self>,
	) -> (&'static str, (Div, &'static str)) {
		match page {
			ReferencePage::Overview => {
				let child = self.native_agents.selected.as_ref().filter(|(owner, thread)| {
					self.selected.as_ref() == Some(owner)
						&& self
							.conversation_record(owner)
							.is_some_and(|work| work.codex_thread_id.as_ref() != Some(thread))
				});
				let rows = self.factory_rows();

				if let Some(row) = child.and_then(|(work, thread)| {
					rows.iter().find(|row| &row.work == work && row.thread.as_ref() == Some(thread))
				}) {
					("Agent context", (self.agent_context(row, &rows, cx), "content"))
				} else if child.is_some() {
					(
						"Agent context",
						(empty_collaboration("Loading agent context", None), "loading"),
					)
				} else {
					("Collaboration", self.reference_index(None, cx))
				}
			},
			ReferencePage::SubagentSpeed { work } =>
				("Subagent speed", (self.subagent_speed_reader(work, cx), "detail")),
			ReferencePage::Participant { thread, turn, agent } => {
				let rows = self.factory_rows();
				let members = self.turn_participants(thread, turn, &rows);
				let source = rows.iter().find(|row| row.thread.as_ref() == Some(agent));
				let (title, body) = match members.get(agent) {
					Some(member) => self.participant_reader(turn, agent, member, source),
					None => (
						"Agent activity",
						empty_collaboration("This contribution is unavailable.", None),
					),
				};

				(title, (body, "detail"))
			},
			ReferencePage::Topic { work, thread, historical_turn, topic } => {
				let rows = self.factory_rows();
				let posts = self
					.board_topics(work, thread, historical_turn.as_deref(), &rows)
					.into_iter()
					.find(|posts| posts.first().is_some_and(|p| &p.thread_id == topic));
				let body = match posts {
					Some(posts) => reading_body()
						.children(posts.iter().map(|p| self.board_post(p, &posts[0], &rows, cx))),
					None => empty_collaboration("This topic is no longer available.", None),
				};

				("Board topic", (body, "detail"))
			},
			ReferencePage::Exchange(id) => {
				let cases =
					self.collaboration_cases(&self.relation_graph().edges, &self.factory_rows());
				let detail = cases
					.iter()
					.find(|case| &case.id == id)
					.map(|case| self.exchange_reader(case, cx))
					.unwrap_or_else(|| {
						empty_collaboration("This exchange is no longer available.", None)
					});

				("Discussion", (detail, "detail"))
			},
			ReferencePage::Conversation { key, thread, message } => {
				let rows = self.factory_rows();
				let row = rows.iter().find(|r| &r.key == key && r.thread.as_ref() == Some(thread));

				(
					if message.is_some() { "Board message" } else { "Agent context" },
					(
						row.map(|r| match message {
							Some(message) => self.conversation_reader(r, &rows, message),
							None => self.agent_context(r, &rows, cx),
						})
						.unwrap_or_else(|| {
							empty_collaboration("This conversation is no longer available.", None)
						}),
						"detail",
					),
				)
			},
			ReferencePage::Discussion { turn, thread, title } => {
				let (body, state) = self.reference_index(Some((thread, turn)), cx);
				let page = reading_body()
					.when(state != "content", |page| page.min_h_full())
					.child(reader_title(title))
					.child(body.when(state != "content", |body| body.min_h_0().flex_1()));

				("Earlier discussion", (page, state))
			},
		}
	}

	fn reference_scroll_key(&self, page: &ReferencePage) -> String {
		match page {
			ReferencePage::Overview => format!(
				"reference-index-{}",
				self.native_agents
					.selected
					.as_ref()
					.filter(|(owner, _)| Some(owner) == self.selected.as_ref())
					.map(|(_, thread)| thread.as_str())
					.or(self.selected.as_deref())
					.unwrap_or("none")
			),
			ReferencePage::SubagentSpeed { work } => format!("reference-subagent-speed-{work}"),
			ReferencePage::Exchange(id) => format!("reference-exchange-{id}"),
			ReferencePage::Participant { turn, agent, .. } =>
				format!("reference-report-{turn}-{agent}"),
			ReferencePage::Topic { thread, topic, .. } =>
				format!("reference-topic-{thread}-{topic}"),
			ReferencePage::Conversation { thread, message, .. } => format!(
				"reference-conversation-{thread}-{}",
				message.as_deref().unwrap_or("activity")
			),
			ReferencePage::Discussion { turn, .. } => format!("reference-discussion-{turn}"),
		}
	}

	pub(in crate::shell::agent_surface) fn render_agent_workbench(
		&self,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let page = &self.work_board.reference;
		let (title, (body, state)) = self.reference_content(page, cx);
		let overview = matches!(page, ReferencePage::Overview);
		let back_label = match self.work_board.reference_history.last().map(|(page, _)| page) {
			Some(ReferencePage::Discussion { .. }) => "Back to earlier discussion",
			Some(ReferencePage::Exchange(_)) => "Back to exchange",
			Some(ReferencePage::Topic { .. }) => "Back to topic",
			Some(ReferencePage::Conversation { .. }) => "Back to agent context",
			_ => "Back to collaboration",
		};
		let scroll_key = self.reference_scroll_key(page);
		let header = gpui::div()
			.w_full()
			.h(gpui::px(CONVERSATION_HEADER_HEIGHT))
			.flex_none()
			.min_w_0()
			.flex()
			.items_center()
			.gap(gpui::px(4.))
			.px(gpui::px(CONVERSATION_INSET))
			.py(gpui::px(5.))
			.when(!overview, |header| {
				header.child(
					self.reference_control(
						"reference-back".into(),
						back_label.into(),
						|s, cx| s.previous_reference(cx),
						cx,
					)
					.bg(gpui::transparent_black())
					.px(gpui::px(4.))
					.child(workspace_symbols::icon_sized(Symbol::ChevronLeft, 14.))
					.child("Back")
					.smooth(),
				)
			})
			.child(
				gpui::div()
					.id("workbench-heading")
					.role(Role::Heading)
					.aria_level(2)
					.aria_label(title)
					.flex_1()
					.min_w_0()
					.font_weight(FontWeight::MEDIUM)
					.text_size(typography::text_size(13.))
					.text_color(ui_theme::rgb(PRIMARY))
					.child(title),
			);

		gpui::div()
			.id("reference-sidebar")
			.size_full()
			.flex()
			.flex_col()
			.min_w_0()
			.min_h_0()
			.role(Role::Group)
			.aria_label("Collaboration sidebar")
			.child(header)
			.when(
				overview && title == "Collaboration" && self.subagent_speed_work().is_some(),
				|sidebar| {
					sidebar.child(
						gpui::div().px(gpui::px(CONVERSATION_INSET)).child(
							self.reference_control(
								"collaboration-subagent-speed".into(),
								"Subagent speed…".into(),
								Self::open_subagent_speed,
								cx,
							)
							.justify_start()
							.child(workspace_symbols::icon_sized(Symbol::Fast, 14.))
							.child("Subagent speed…"),
						),
					)
				},
			)
			.child(
				gpui::div().relative().flex_1().min_h_0().overflow_hidden().child(
					ui_motion::arrival(
						format!("{scroll_key}-{state}"),
						gpui::div()
							.id(SharedString::from(scroll_key.clone()))
							.debug_selector(|| "workbench-body".into())
							.size_full()
							.min_w_0()
							.min_h_0()
							.overflow_y_scroll()
							.px(gpui::px(CONVERSATION_INSET))
							.py(gpui::px(5.))
							.child(
								body.flex_none()
									.debug_selector(|| "reference-reading-content".into()),
							)
							.smooth_scroll(SharedString::from(scroll_key))
							.with_handle(&self.work_board.reference_scroll)
							.contain_scroll()
							.with_scrollbar("reference-scrollbar", "Scroll reference"),
					),
				),
			)
			.into_any_element()
	}

	fn discussion_cases(
		&self,
		scope: &DiscussionScope<'_>,
		rows: &[Row],
		roster: &BTreeMap<String, Participant>,
	) -> Vec<Exchange> {
		// Graph observations lack a turn ID. Consult them only for sources without a native turn.
		let edges = if scope.bound && scope.turn.is_some() {
			Vec::new()
		} else {
			self.relation_graph().edges
		};

		self.collaboration_cases(&edges, rows)
			.into_iter()
			.filter(|case| {
				scope.contains(&case.from)
					|| case.to.as_ref().is_some_and(|row| scope.contains(row))
			})
			.filter(|case| {
				if scope.bound
					&& scope.turn.is_some()
					&& case.from.native
					&& case.state == "Reported"
					&& case.source_event.is_none()
					&& case.source_thread == case.from.thread
				{
					// Child reports belong to their own turn. The parent roster binds them when the
					// spawn is known.
					return false;
				}
				if case.source_event.is_none()
					&& case.edge.is_none()
					&& case.to.as_ref().is_some_and(|to| {
						[&case.from, to]
							.iter()
							.any(|r| r.thread.as_ref().is_some_and(|id| roster.contains_key(id)))
					}) {
					return false;
				}

				!scope.historical
					|| (case.source_thread.as_deref() == scope.thread
						&& case.source_turn.as_deref() == scope.turn)
			})
			.collect()
	}

	fn append_exchanges(
		&self,
		scope: &DiscussionScope<'_>,
		cases: &[Exchange],
		mut body: Div,
		mut populated: bool,
		cx: &mut Context<Self>,
	) -> (Div, bool) {
		let previous = if !scope.historical {
			scope
				.thread
				.zip(scope.turn)
				.map(|(thread, turn)| self.earlier_discussions(thread, turn))
				.unwrap_or_default()
		} else {
			Vec::new()
		};

		for historical in [false, true] {
			let mut exchanges = cases
				.iter()
				.filter(|case| !scope.pending(case) && scope.earlier(case) == historical)
				.peekable();

			if exchanges.peek().is_none() && (!historical || previous.is_empty()) {
				continue;
			}

			let heading = if historical { "Earlier discussions" } else { "Exchanges" };

			body = body.child(index_section(heading, populated));
			populated = true;

			if historical && let Some(thread) = scope.thread {
				for (turn, title) in &previous {
					let page = ReferencePage::Discussion {
						thread: thread.into(),
						turn: turn.clone(),
						title: title.clone(),
					};

					body = body.child(self.reference_row(
						format!("earlier-turn-{turn}"),
						title.clone(),
						String::new(),
						Some(Symbol::NavigationChats),
						move |s, cx| s.show_reference(page.clone(), cx),
						cx,
					));
				}
			}

			for case in exchanges {
				body = body.child(self.exchange_row(case, scope.contains(&case.from), cx));
			}
		}

		(body, populated)
	}

	fn reference_index(
		&self,
		scope: Option<(&str, &str)>,
		cx: &mut Context<Self>,
	) -> (Div, &'static str) {
		let mut body = reading_body();
		let Some(work) = self.selected.as_deref().and_then(|id| self.conversation_record(id))
		else {
			return (
				empty_collaboration(
					"Select a conversation",
					Some("Its collaborators and replies will appear here."),
				),
				"unselected",
			);
		};
		let thread = self
			.native_agents
			.selected
			.as_ref()
			.filter(|(id, _)| id == &work.id)
			.map(|(_, thread)| thread.as_str())
			.or(work.codex_thread_id.as_deref());
		let latest = thread.and_then(|thread| self.latest_discussion_turn(thread));
		let turn = scope.map(|(_, turn)| turn).or(latest);
		let thread = scope.map(|(thread, _)| thread).or(thread);
		let rows = self.factory_rows();
		let roster = thread
			.zip(turn)
			.map(|(thread, turn)| self.turn_participants(thread, turn, &rows))
			.unwrap_or_default();
		let bound = self
			.timeline
			.native
			.binding
			.as_ref()
			.is_some_and(|b| Some(b.thread.as_str()) == thread && b.work == work.id);
		let discussion =
			DiscussionScope { work: &work.id, thread, turn, bound, historical: scope.is_some() };
		let cases = self.discussion_cases(&discussion, &rows, &roster);
		let mut populated = false;

		if scope.is_none() && self.workspace.graph_expanded {
			let entries = self.workbench_entries();

			for entry in entries.iter().filter(|e| {
				e.needs_user
					&& discussion.contains(&e.row)
					&& self.collaboration_entry_visible(e, &cases)
			}) {
				if !populated {
					body = body.child(index_section("Needs your input", populated));
				}

				body = body.child(self.workbench_entry(entry, cx));
				populated = true;
			}
		}
		if scope.is_none() {
			for case in cases.iter().filter(|case| discussion.pending(case)) {
				if !populated {
					body = body.child(index_section("Needs your input", populated));
				}

				body = body.child(self.exchange_row(case, discussion.contains(&case.from), cx));
				populated = true;
			}
		}

		let topics = thread
			.map(|t| self.board_topics(&work.id, t, scope.map(|(_, turn)| turn), &rows))
			.unwrap_or_default();

		if let Some((thread, turn)) = thread.zip(turn) {
			if let Some(timing) = self.agent_timing(thread, turn, &roster, None, cx) {
				body = body.child(timing);
				populated = true;
			}
			if let Some(evidence) =
				self.round_evidence(&work.id, (thread, turn), &topics, &roster, None, cx)
			{
				body = body.child(evidence);
				populated = true;
			}

			if scope.is_some()
				&& let Some(outcome) = self.outcome_row(&work.id, thread, turn, cx)
			{
				body = body.child(outcome);
				populated = true;
			}
		}
		if let Some(thread) = thread.filter(|_| !topics.is_empty()) {
			body = body.child(index_section("Board topics", populated));
			populated = true;
			body = body.child(self.topic_rows(
				&work.id,
				thread,
				scope.map(|(_, turn)| turn),
				&topics,
				cx,
			));
		}

		let (body, populated) = self.append_exchanges(&discussion, &cases, body, populated, cx);

		self.reference_state(body, populated, work, bound, thread.is_some())
	}

	fn reference_state(
		&self,
		mut body: Div,
		populated: bool,
		work: &AgentWorkItemDto,
		bound: bool,
		has_thread: bool,
	) -> (Div, &'static str) {
		if self.work_board.collaboration.failed {
			if !populated {
				return (
					empty_collaboration("Could not refresh project discussions.", None),
					"error",
				);
			}

			body = body.child(note("Could not refresh project discussions."));
		} else if !populated {
			if !bound
				&& has_thread
				&& (self.native_history_loading(work) || self.timeline.native.task.is_some())
			{
				return (empty_collaboration("Loading collaborators", None), "loading");
			}

			return (
				empty_collaboration(
					"No collaboration yet",
					Some("Agent discussions and cited files appear here."),
				),
				"empty",
			);
		}

		(body, "content")
	}

	fn topic_rows(
		&self,
		work: &str,
		thread: &str,
		historical: Option<&str>,
		topics: &[Vec<Post>],
		cx: &mut Context<Self>,
	) -> Div {
		let mut body = reading_body();

		for posts in topics {
			let Some(first) = posts.first() else { continue };
			let opener = first.message_id == first.thread_id;
			let replies = posts.len() - usize::from(opener);
			let reply_count =
				if replies == 1 { "1 reply".to_owned() } else { format!("{replies} replies") };
			let page = ReferencePage::Topic {
				work: work.into(),
				thread: thread.into(),
				historical_turn: historical.map(str::to_owned),
				topic: first.thread_id.clone(),
			};
			let title = if opener && !first.text.trim().is_empty() {
				wording::message(&first.text)
			} else {
				format!("#{}", first.channel_name)
			};

			body = body.child(self.reference_row(
				format!("topic-{}", first.thread_id),
				title,
				if opener {
					format!("#{} ({reply_count})", first.channel_name)
				} else {
					reply_count
				},
				Some(Symbol::TeamMembers),
				move |s, cx| s.show_reference(page.clone(), cx),
				cx,
			));
		}

		body
	}

	fn board_post(
		&self,
		post: &Post,
		opener: &Post,
		rows: &[Row],
		cx: &mut Context<Self>,
	) -> AnyElement {
		let reply = post.message_id != post.thread_id;
		let source = post
			.posted_by_thread
			.as_deref()
			.and_then(|thread| rows.iter().find(|row| row.thread.as_deref() == Some(thread)));
		let author = if post.author == "/root" {
			"Lead"
		} else {
			source
				.map(participant_name)
				.filter(|name| !name.is_empty())
				.unwrap_or_else(|| post.author.strip_prefix("/root/").unwrap_or(&post.author))
		};
		let heading = if let Some(ms) = board_topics::time_since_topic(post, opener) {
			format!("{author} replied after {}", ui_time::duration(ms))
		} else if reply {
			format!("{author} replied")
		} else if post.text.trim_end().ends_with(['?', '？']) {
			format!("{author} asked")
		} else {
			author.to_owned()
		};
		let byline = if let Some((row, thread)) = source.zip(post.posted_by_thread.as_ref()) {
			let page = ReferencePage::Conversation {
				key: row.key.clone(),
				thread: thread.clone(),
				message: Some(post.message_id.clone()),
			};

			self.reference_control(
				format!("inspect-post-{}", post.message_id),
				format!(
					"{heading}. View board message: {}",
					execution_dock::preview(&post.text, 72)
				),
				move |s, cx| s.show_reference(page.clone(), cx),
				cx,
			)
			.bg(gpui::transparent_black())
			.justify_start()
			.px(gpui::px(0.))
			.min_h(gpui::px(24.))
			.child(named_heading(&post.message_id, &heading))
			.child(
				gpui::div()
					.text_size(typography::text_size(CAPTION_SIZE))
					.text_color(ui_theme::rgb(SECONDARY))
					.child("Source"),
			)
			.smooth()
			.into_any_element()
		} else {
			named_heading(&post.message_id, &heading).into_any_element()
		};
		// Preserve native Markdown and its links when the entire message fits.
		let excerpt = source
			.filter(|_| post.text.chars().nth(240).is_some() || post.text.contains("\n\n"))
			.map(|_| markdown::report_excerpt(&post.text))
			.filter(|preview| {
				!collaboration::same_excerpt(preview, &markdown::plain_text(&post.text))
			});

		discussion_message(&post.message_id, byline, &post.text, post.truncated, reply, excerpt)
			.into_any_element()
	}

	fn exchange_row(&self, case: &Exchange, outgoing: bool, cx: &mut Context<Self>) -> AnyElement {
		let key = case.id.clone();
		let peer = case.to.as_ref().filter(|_| outgoing).unwrap_or(&case.from);

		self.reference_row(
			format!("collaboration-{key}"),
			case.question
				.as_ref()
				.filter(|_| collaboration::needs_user(case))
				.map_or_else(|| case.title.clone(), |q| q.question.title.clone()),
			format!("{} ({})", participant_name(peer), case.state),
			Some(Symbol::TeamMembers),
			move |s, cx| s.show_reference(ReferencePage::Exchange(key.clone()), cx),
			cx,
		)
	}

	fn outcome_row(
		&self,
		work: &str,
		thread: &str,
		turn: &str,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		let (item, _, ended_at) = self.collaboration_outcome(thread, turn)?;
		let request = ItemContextRequest {
			work_id: EntityId::new(work).ok()?,
			thread_id: EntityId::new(thread).ok()?,
			turn_id: WireText::new(turn).ok()?,
			item_id: WireText::new(item).ok()?,
			cursor: None,
			before: false,
		};
		let action = self.reference_link(
			"locate-collaboration-outcome".into(),
			"Outcome",
			Symbol::Forward,
			move |s, cx| s.locate_find_match(request.clone(), cx),
			cx,
		);

		Some(match ended_at {
			Some(time) => gpui::div()
				.id("collaboration-outcome-date")
				.child(action)
				.hover_hint(ui_time::timestamp(time))
				.into_any_element(),
			None => action,
		})
	}

	fn conversation_reader(&self, row: &Row, rows: &[Row], message: &str) -> Div {
		let name = participant_name(row);
		let mut body = reading_body().child(reader_title(name));

		if let Some(agent) = self.native_agents.lists.get(&row.work).and_then(|agents| {
			agents.iter().find(|agent| Some(&agent.thread_id) == row.thread.as_ref())
		}) {
			let parent = if self.conversation_matches(&row.work, &agent.parent_thread_id) {
				Some("this conversation")
			} else {
				rows.iter()
					.find(|r| r.thread.as_ref() == Some(&agent.parent_thread_id))
					.map(participant_name)
			};

			if let Some(parent) = parent {
				let relation = format!("Assigned by {parent}");

				body = body.child(
					note(&relation)
						.id(SharedString::from(format!("agent-parent-{}", row.key)))
						.role(Role::Label)
						.aria_label(relation),
				);
			}
		}

		let Some((ReferencePage::Topic { work, thread, historical_turn, .. }, _)) =
			self.work_board.reference_history.last()
		else {
			return body.child(note("This message is unavailable."));
		};
		let topics = self.board_topics(work, thread, historical_turn.as_deref(), rows);

		for topic in &topics {
			let Some(post) =
				topic.iter().find(|p| p.message_id == message && p.posted_by_thread == row.thread)
			else {
				continue;
			};
			let mut heading = format!("Topic in #{}", post.channel_name);

			if post.thread_id != post.message_id {
				let author = topic
					.iter()
					.find(|p| p.message_id == post.thread_id)
					.and_then(|p| p.posted_by_thread.as_ref())
					.and_then(|id| rows.iter().find(|r| r.thread.as_ref() == Some(id)));

				heading = match author {
					Some(author) =>
						format!("Reply to {} in #{}", participant_name(author), post.channel_name),
					None => format!("Reply in #{}", post.channel_name),
				};
			}

			return body.child(discussion_message(
				&post.message_id,
				named_heading(&post.message_id, &heading).into_any_element(),
				&post.text,
				post.truncated,
				false,
				None,
			));
		}

		body.child(note("This message is unavailable."))
	}

	fn read_sidebar_source(&mut self, req: ItemContextRequest, cx: &mut Context<Self>) {
		let Some(profile) = self.profile.clone() else { return };
		let page = self.work_board.reference.clone();
		let read = cx.background_executor().spawn(async move {
			let rt = Builder::new_current_thread().enable_all().build().ok()?;
			let ItemContextResult::Available { request, items, .. } =
				rt.block_on(AgentClient::new(profile).item_context(req.clone())).ok()?
			else {
				return None;
			};

			if request != req {
				return None;
			}

			items.into_iter().find_map(|i| match i {
				AgentTimelineContent::Item { turn_id, item_id, text, .. }
					if turn_id == req.turn_id.as_str()
						&& item_id == req.item_id.as_str()
						&& !text.is_empty() =>
					Some(text),
				_ => None,
			})
		});

		self.work_board.collaboration.original_read = Some(cx.spawn(async move |surface, cx| {
			let text = read.await;
			let _ = surface.update(cx, |s, cx| {
				if s.work_board.reference == page
					&& s.work_board.collaboration.source_open.is_some()
				{
					s.work_board.collaboration.original_text = Some(
						text.unwrap_or_else(|| "The original message text is unavailable.".into()),
					);
					s.work_board.collaboration.original_read = None;

					cx.notify();
				}
			});
		}));
	}

	fn exchange_reader(&self, case: &Exchange, cx: &mut Context<Self>) -> Div {
		let mut body = reading_body().child(reader_title(&case.title));
		let route = case.to.as_ref().map_or_else(
			|| case.from.title.clone(),
			|to| format!("{} → {}", case.from.title, to.title),
		);

		body = body.child(note(&route));

		if !case.summary.is_empty()
			&& !collaboration::same_excerpt(&case.summary, &case.title)
			&& !collaboration::same_excerpt(&case.summary, &case.source_text)
		{
			body = body.child(note(&case.summary));
		}

		for (label, text) in
			[("Request", case.request.as_deref()), ("Source", Some(case.source_text.as_str()))]
		{
			if let Some(text) = text.filter(|text| {
				!text.trim().is_empty() && !collaboration::same_excerpt(&case.title, text)
			}) {
				body = body
					.child(section(label))
					.child(markdown::render(text, &format!("reference-{}-{label}", case.id)));
			}
		}
		for (label, text) in &case.steps {
			if !text.is_empty()
				&& !collaboration::same_excerpt(text, &case.source_text)
				&& !collaboration::same_excerpt(text, &case.title)
			{
				body = body.child(section(label)).child(note(text));
			}
		}

		if let Some(question) = case.question.as_ref().filter(|q| q.pending) {
			body =
				body.child(section("Awaiting your answer")).child(note(&question.question.title));
		}

		let row = case.source_row.clone();
		let anchor =
			case.source_turn.as_ref().zip(case.source_item.as_ref()).and_then(|(turn, item)| {
				if case.source_thread.as_ref() != row.thread.as_ref() {
					return None;
				}

				Some(ItemContextRequest {
					work_id: EntityId::new(&row.work).ok()?,
					thread_id: EntityId::new(row.thread.as_ref()?).ok()?,
					turn_id: WireText::new(turn).ok()?,
					item_id: WireText::new(item).ok()?,
					cursor: None,
					before: false,
				})
			});

		if let Some(request) = anchor.as_ref().filter(|request| {
			case.question.as_ref().is_some_and(|q| q.pending)
				&& self.conversation_matches(request.work_id.as_str(), request.thread_id.as_str())
		}) {
			let request = request.clone();

			body = body.child(self.reference_link(
				"locate-collaboration-question".into(),
				"Show question in chat",
				Symbol::Forward,
				move |s, cx| s.locate_find_match(request.clone(), cx),
				cx,
			));
		}

		let key = case.id.clone();
		let open = self.work_board.collaboration.source_open.as_deref() == Some(&key);

		body = body.child(
			self.reference_control(
				format!("collaboration-source-{key}"),
				"Source details".into(),
				move |s, cx| {
					s.work_board.collaboration.source_open = (!open).then(|| key.clone());
					s.work_board.collaboration.original_text = None;
					s.work_board.collaboration.original_read = None;

					if !open && let Some(request) = &anchor {
						s.read_sidebar_source(request.clone(), cx);
					}

					cx.notify();
				},
				cx,
			)
			.aria_expanded(open)
			.justify_start()
			.bg(gpui::transparent_black())
			.child(workspace_symbols::process_chevron(format!("source-arrow-{}", case.id), open))
			.child("Source details")
			.smooth(),
		);

		let mut fields = reading_body();

		fields = self.append_original_source(case, fields);
		body =
			body.child(ui_motion::disclosure(format!("exchange-fields-{}", case.id), open, fields));

		body
	}

	fn append_original_source(&self, case: &Exchange, mut fields: Div) -> Div {
		if let Some(original) = &self.work_board.collaboration.original_text {
			if !collaboration::same_excerpt(original, &case.source_text)
				&& !collaboration::same_excerpt(original, &case.title)
			{
				fields = fields
					.child(section("Original message"))
					.child(markdown::render(original, &format!("source-message-{}", case.id)));
			}
		} else if self.work_board.collaboration.original_read.is_some() {
			fields = fields.child(note("Reading the original message…"));
		}

		for (label, v) in [
			("Source", Some(case.source.clone())),
			("Event", case.source_event.map(|v| v.to_string())),
			("Thread", case.source_thread.clone()),
			("Turn", case.source_turn.clone()),
			("Item", case.source_item.clone()),
		] {
			if let Some(v) = v {
				fields = fields.child(self.collaboration_source_field(case, label, &v));
			}
		}

		fields
	}
}

fn participant_name(row: &Row) -> &str {
	if row.native && !row.owner.is_empty() { &row.owner } else { &row.title }
}

fn empty_collaboration(title: &'static str, detail: Option<&'static str>) -> Div {
	ui_empty::centered()
		.min_h_full()
		.gap(gpui::px(4.))
		.text_size(typography::text_size(BODY_SIZE))
		.px(gpui::px(12.))
		.py(gpui::px(WORKSPACE_GUTTER))
		.child(
			gpui::div()
				.debug_selector(|| "collaboration-empty-icon".into())
				.mb(gpui::px(4.))
				.text_color(ColorScheme::current().navigation_heading())
				.child(workspace_symbols::icon_sized(Symbol::TeamMembers, 28.)),
		)
		.child(
			gpui::div()
				.id("collaboration-empty-heading")
				.debug_selector(|| "collaboration-empty-heading".into())
				.role(Role::Heading)
				.aria_level(3)
				.aria_label(title)
				.text_color(ui_theme::rgb(PRIMARY))
				.font_weight(FontWeight::MEDIUM)
				.child(title),
		)
		.when_some(detail, |body, detail| {
			body.child(
				gpui::div()
					.id("collaboration-empty-description")
					.debug_selector(|| "collaboration-empty-description".into())
					.role(Role::Label)
					.aria_label(detail)
					.max_w(gpui::px(176.))
					.text_size(typography::text_size(CAPTION_SIZE))
					.line_height(typography::text_size(16.))
					.text_color(ui_theme::rgb(SECONDARY))
					.child(detail),
			)
		})
}

fn reading_body() -> Div {
	gpui::div()
		.w_full()
		.min_w_0()
		.flex()
		.flex_col()
		.gap(gpui::px(4.))
		.text_size(typography::text_size(12.5))
		.line_height(typography::text_size(BODY_LINE_HEIGHT))
		.text_color(ui_theme::rgb(BODY))
}

fn reader_title(title: &str) -> impl IntoElement {
	named_heading(title, title)
}

fn named_heading(id: &str, title: &str) -> impl IntoElement + use<> {
	gpui::div()
		.id(SharedString::from(format!("reference-heading-{id}")))
		.role(Role::Heading)
		.aria_level(3)
		.aria_label(title.to_owned())
		.py(gpui::px(5.))
		.font_weight(FontWeight::SEMIBOLD)
		.text_color(ui_theme::rgb(PRIMARY))
		.child(title.to_owned())
}

fn discussion_message(
	id: &str,
	byline: AnyElement,
	text: &str,
	truncated: bool,
	reply: bool,
	excerpt: Option<String>,
) -> impl IntoElement + use<> {
	let mut block = reading_body()
		.gap(gpui::px(2.))
		.when(reply, |block| {
			block
				.ml(gpui::px(3.))
				.pl(gpui::px(9.))
				.border_l_1()
				.border_color(ui_theme::rgba(PANEL_DIVIDER))
		})
		.child(byline);

	if let Some(preview) = excerpt {
		let preview = if preview.ends_with('…') { preview } else { format!("{preview}…") };

		block = block.child(SelectableText::plain(format!("discussion-excerpt-{id}"), preview));
	} else if text.is_empty() {
		block = block.child(note("The post text is unavailable."));
	} else {
		block = block.child(markdown::render(text, &format!("discussion-text-{id}")));

		if truncated {
			block = block.child(note("Showing an excerpt."));
		}
	}

	block
}

fn index_section(title: &str, follows_content: bool) -> Stateful<Div> {
	section(title).when(follows_content, |heading| {
		heading
			.mt(gpui::px(WORKSPACE_GUTTER))
			.border_t_1()
			.border_color(ui_theme::rgb(SECONDARY).opacity(0.25))
	})
}

fn section(title: &str) -> Stateful<Div> {
	gpui::div()
		.id(SharedString::from(format!("reference-heading-{title}")))
		.role(Role::Heading)
		.aria_level(3)
		.aria_label(title.to_owned())
		.pt(gpui::px(NAVIGATION_SECTION_GAP / 2.))
		.font_weight(FontWeight::MEDIUM)
		.text_size(typography::text_size(CAPTION_SIZE))
		.text_color(ui_theme::rgb(SECONDARY))
		.child(title.to_owned())
}

fn note(text: &str) -> Div {
	gpui::div().min_w_0().text_color(ui_theme::rgb(SECONDARY)).child(text.to_owned())
}
