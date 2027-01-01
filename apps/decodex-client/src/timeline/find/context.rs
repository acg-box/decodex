//! Read one native turn from a search result or a tool disclosure. Keep the full timeline
//! mounted, so leaving Find restores its position, local disclosures and text selection.
use std::{collections::HashSet, rc::Rc, time::Duration};

use nsh_core::{
	RevealOptions, ScrollAlignment, element,
	prelude::{
		self, Accessible as _, Element as _, FluentBuilder as _, Interactive as _, IntoElement,
		Memo, ParentElement as _, Signal, Styled as _, View,
	},
};

use crate::{
	motion, overlay, settings,
	tabs::find,
	timeline::{self, Client, Item, Key, Kind, Row, find::Body, process},
};
use decodex_protocol::{
	AgentClient, AgentTimelineContent, ClientProfile, ConversationMatch, EntityId,
	ItemContextRequest, ItemContextResult, WireText,
};

type Reference = Rc<ConversationMatch>;

#[derive(Clone, Copy)]
pub(in crate::timeline) struct Reader {
	direct: Signal<Option<Reference>>,
	active: Memo<Option<Reference>>,
	cursor: Memo<Option<String>>,
	pub(super) located: Signal<Option<Key>>,
}
impl Reader {
	pub(super) fn new(
		client: Client,
		indexed: Memo<Option<Reference>>,
		cursor: Memo<Option<String>>,
	) -> Self {
		let direct = prelude::signal(None);

		prelude::provide_context(Direct(direct));

		let active = prelude::computed(move || direct.get().or_else(|| indexed.get()));
		let located = prelude::signal(None);

		// Returning to this same reference later must scroll to it again.
		prelude::effect(move || {
			if direct.get().is_some() {
				located.set(None);
			}
		});

		// Starting a new search leaves the previous direct reference behind.
		let search = prelude::computed(move || {
			(find::active(client), find::query(client), find::options(client), find::index(client))
		});

		prelude::effect(move || {
			if search.get().0 {
				direct.set(None);
				located.set(None);
			}
		});

		Self { direct, active, cursor, located }
	}

	fn close(self, client: Client) {
		if self.direct.get_untracked().is_some() {
			self.direct.set(None);
		} else {
			find::dismiss(client);
		}
	}

	pub(in crate::timeline) fn reader(
		self,
		client: Client,
		rows: Memo<Vec<Rc<Row>>>,
		offset: Memo<f32>,
		original: View,
	) -> View {
		prelude::view()
			.flex_1()
			.min_h_0()
			.min_w_0()
			.relative()
			.child(original.style_when(move || self.active.get().is_some(), |s| s.invisible()))
			.child(prelude::dynamic(move || {
				let hit = self.active.get()?;
				let source = client.profile.get()?;
				let request = ItemContextRequest {
					work_id: EntityId::new(client.selected.get()?).ok()?,
					thread_id: hit.thread_id.clone(),
					turn_id: hit.turn_id.clone(),
					item_id: hit.item_id.clone(),
					cursor: None,
					before: false,
				};

				Some(prelude::untracked(move || {
					let target = super::key(&hit);

					prelude::view()
						.absolute()
						.inset_0()
						.mr(move || prelude::px(offset.get().max(0.)))
						.ml(move || prelude::px((-offset.get()).max(0.)))
						.child(contents(
							client,
							source,
							request,
							hit.snippet.clone(),
							self.direct.get_untracked().is_some().then(|| target.clone()),
						))
						.child(self.navigation(client, rows, target))
				}))
			}))
	}

	fn navigation(self, client: Client, rows: Memo<Vec<Rc<Row>>>, target: Key) -> View {
		let locating = prelude::signal(false);
		let failed = prelude::signal(false);

		if self.direct.get_untracked().is_some() {
			prelude::on_key("escape", move |_| self.close(client));
		}

		// Read only through the normal conversation pager. It owns source, account,
		// cursor and overlap checks. Changing the selected reference cancels this effect.
		prelude::effect(move || {
			if locating.get() {
				prelude::set_timeout(Duration::from_secs(15), move || {
					if locating.try_get() == Some(true) {
						locating.set(false);
						failed.set(true);
					}
				});
			}
		});

		let seen = prelude::signal(HashSet::<String>::new());
		let present = prelude::computed({
			let target = target.clone();

			move || {
				rows.with(|all| {
					all.iter().any(|row| match &row.body {
						Body::Message(item) => item.key == target,
						Body::Tools { items, .. } | Body::Steps(items) =>
							items.iter().any(|item| item.key == target),
					})
				})
			}
		});

		prelude::effect(move || {
			if !locating.get() {
				return;
			}
			if present.get() {
				locating.set(false);
				self.close(client);
				self.located.set(Some(target.clone()));

				return;
			}

			if let Some(cursor) = self.cursor.get()
				&& !seen.with_untracked(|previous| previous.contains(&cursor))
			{
				seen.update(|previous| {
					previous.insert(cursor.clone());
				});
				client.older(&cursor);
			} else {
				locating.set(false);
				failed.set(true);
			}
		});

		prelude::view()
			.w_full()
			.gap(prelude::px(4.))
			.px(prelude::px(16.))
			.pb(prelude::px(8.))
			.child(prelude::when(
				move || failed.get(),
				|| {
					timeline::caption(
						"Could not locate this item in the full conversation. You can still read this turn.",
					)
					.selectable(true)
				},
			))
			.child(
				prelude::view()
					.flex_row()
					.flex_wrap()
					.items_center()
					.justify_between()
					.gap(prelude::px(4.))
					.child(timeline::caption("Conversation history (this turn)"))
					.child(
						prelude::view()
							.flex_row()
							.flex_wrap()
							.items_center()
							.gap(prelude::px(4.))
							.child(prelude::dynamic(move || {
								if locating.get() {
									command("Cancel locating", move || locating.set(false))
								} else {
									navigation(
										"Jump to this item",
										"Jump to this item in the full conversation.",
										move || {
											seen.set(HashSet::new());
											failed.set(false);
											locating.set(true);
										},
									)
								}
							}))
							.child(navigation(
								"Return to conversation",
								"Go back to your previous reading position.",
								move || self.close(client),
							)),
					),
			)
	}
}

#[derive(Clone, Copy)]
struct Direct(Signal<Option<Reference>>);

// An activity inside this reader already has its surrounding messages.
#[derive(Clone, Copy)]
struct InsideTurn;

#[derive(Clone, Default, PartialEq)]
struct Window {
	rows: Vec<Rc<AgentTimelineContent>>,
	earlier: Option<WireText>,
	later: Option<WireText>,
}
impl Window {
	fn extend(&mut self, page: ItemContextResult) -> Result<(), ()> {
		let ItemContextResult::Available { request, items, previous_cursor, next_cursor } = page
		else {
			return Err(());
		};
		let mut seen = self.rows.iter().filter_map(|item| id(item)).collect::<HashSet<_>>();

		for row in &items {
			let pair = id(row).ok_or(())?;

			if pair.0 != request.turn_id.as_str() || !seen.insert(pair) {
				return Err(());
			}
		}

		if request.cursor.is_none() {
			if !self.rows.is_empty()
				|| !seen.contains(&(request.turn_id.as_str(), request.item_id.as_str()))
			{
				return Err(());
			}

			self.earlier = previous_cursor;
			self.later = next_cursor;
		} else if request.before && request.cursor == self.earlier {
			self.earlier = previous_cursor;
		} else if !request.before && request.cursor == self.later {
			self.later = next_cursor;
		} else {
			return Err(());
		}

		let at = if request.before { 0 } else { self.rows.len() };

		self.rows.splice(at..at, items.into_iter().map(Rc::new));

		Ok(())
	}
}

pub(in crate::timeline) fn show_context(hit: Reference) -> Option<View> {
	if prelude::use_context::<InsideTurn>().is_some() {
		return None;
	}

	let Direct(direct) = prelude::use_context()?;

	Some(navigation(
		"Show in conversation",
		"Read this step with the rest of its turn.",
		move || direct.set(Some(hit.clone())),
	))
}

fn navigation(label: &'static str, help: &'static str, action: impl Fn() + 'static) -> View {
	command(label, action).accessibility_description(help).tooltip(overlay::hint(help))
}

fn command(label: &'static str, action: impl Fn() + 'static) -> View {
	timeline::control(label)
		.h(prelude::px(26.))
		.px(prelude::px(6.))
		.child(timeline::caption(label))
		.on_press(action)
}

fn id(content: &AgentTimelineContent) -> Option<(&str, &str)> {
	match content {
		AgentTimelineContent::Item { turn_id, item_id, .. } => Some((turn_id, item_id)),
		_ => None,
	}
}

fn contents(
	client: Client,
	profile: ClientProfile,
	request: ItemContextRequest,
	snippet: String,
	disclosed: Option<Key>,
) -> impl IntoElement {
	prelude::provide_context(InsideTurn);

	let expanded = prelude::signal(disclosed.into_iter().collect::<HashSet<_>>());
	let thread = request.thread_id.clone();
	let anchor = request.item_id.clone();
	let page = prelude::signal(request);
	let window = prelude::signal(Window::default());
	let context = prelude::resource(
		move || Some((profile.clone(), page.get())),
		move |(profile, request), _| async move {
			let expected = request.clone();
			let result =
				crate::background(
					async move { AgentClient::new(profile).item_context(request).await },
				)
				.await
				.map_err(|_| ())?
				.map_err(|_| ())?;

			if !matches!(&result, ItemContextResult::Available { request, .. } if *request == expected)
			{
				return Err(());
			}

			let mut applied = Err(());

			window.update(|data| applied = data.extend(result));

			applied
		},
	);
	let target = prelude::element_ref();
	let ready = prelude::computed(move || window.with(|data| !data.rows.is_empty()));

	prelude::effect(move || {
		if ready.get() {
			element::after_render(move || {
				target.reveal(RevealOptions::default().vertical(ScrollAlignment::Center));
			});
		}
	});

	let paging = move |before| {
		prelude::dynamic(move || {
			let cursor = window
				.with(|data| if before { data.earlier.clone() } else { data.later.clone() })?;
			let label = if before { "Show earlier context" } else { "Show later context" };

			Some(
				timeline::control(label)
					.h(prelude::px(26.))
					.px(prelude::px(8.))
					.self_center()
					.disabled(move || context.loading())
					.child(timeline::caption(label))
					.on_press(move || {
						page.update(|p| {
							p.before = before;
							p.cursor = Some(cursor.clone());
						});
					}),
			)
		})
	};

	motion::scroll().flex_1().min_h_0().child(
		prelude::view().w_full().items_center().px(prelude::px(16.)).py(prelude::px(12.)).child(
			prelude::view()
				.w_full()
				.max_w(prelude::px(880.))
				.gap(prelude::px(8.))
				.child(paging(true))
				.child(prelude::when(move || !ready.get(), move || excerpt(&snippet)))
				.child(prelude::each(
					move || window.with(|data| data.rows.clone()),
					|row: &Rc<AgentTimelineContent>| id(row).map(|(_, item)| item.to_owned()),
					move |row, _| {
						let item = row.get_untracked();
						let selected = id(&item).is_some_and(|(_, item)| item == anchor.as_str());

						block(client, thread.as_str(), &item, expanded).when(selected, |v| {
							v.border_l(prelude::px(2.))
								.border_color(|| prelude::rgb(settings::palette().blue))
								.element_ref(&target)
						})
					},
				))
				.child(prelude::dynamic(move || {
					if context.loading() {
						return prelude::view().child(timeline::caption("Reading messages…"));
					}
					if context.error().is_some() {
						return prelude::view()
							.flex_row()
							.items_center()
							.gap(prelude::px(6.))
							.child(timeline::caption("Could not read the surrounding messages."))
							.child(
								timeline::control("Retry")
									.h(prelude::px(24.))
									.px(prelude::px(6.))
									.on_press(move || context.refetch())
									.child(timeline::caption("Retry")),
							);
					}

					prelude::view()
				}))
				.child(paging(false)),
		),
	)
}

fn excerpt(snippet: &str) -> View {
	prelude::view().gap(prelude::px(8.)).child(timeline::caption("Matching excerpt")).child(
		prelude::text(snippet.to_owned())
			.text_size(prelude::px(14.))
			.line_height(prelude::px(21.))
			.text_color(|| prelude::rgb(settings::ink()))
			.selectable(true),
	)
}

fn block(
	client: Client,
	thread: &str,
	item: &AgentTimelineContent,
	expanded: Signal<HashSet<Key>>,
) -> View {
	let AgentTimelineContent::Item { kind, text: body, activity, truncated, attachments, .. } =
		item
	else {
		return prelude::view();
	};

	if activity.is_some()
		&& let Some(tool) = Item::native(thread, item)
		&& tool.kind == Kind::Tool
	{
		return prelude::view()
			.px(prelude::px(8.))
			.py(prelude::px(4.))
			.child(process::activity(client, &tool, expanded))
			.children(attachments.iter().map(|a| timeline::caption(&a.label).selectable(true)))
			.when(*truncated, |v| v.child(timeline::caption("This message is incomplete.")));
	}

	let label = match kind.as_str() {
		"userMessage" => "You",
		"agentMessage" => "Assistant",
		_ => activity.as_ref().map_or(kind.as_str(), |action| &action.label),
	};
	let mut area = prelude::view()
		.w_full()
		.gap(prelude::px(5.))
		.p(prelude::px(8.))
		.child(timeline::caption(label));

	if !body.is_empty() {
		area = if kind == "agentMessage" {
			area.child(timeline::response(body))
		} else {
			area.child(
				prelude::text(body.clone())
					.text_size(prelude::px(14.))
					.line_height(prelude::px(21.))
					.text_color(|| prelude::rgb(settings::ink()))
					.selectable(true),
			)
		};
	}

	if let Some(action) = activity
		&& !action.detail.is_empty()
		&& action.detail != *body
	{
		area = area.child(timeline::caption(&action.detail).selectable(true));
	}

	area.children(attachments.iter().map(|a| timeline::caption(&a.label).selectable(true)))
		.when(*truncated, |v| v.child(timeline::caption("This message is incomplete.")))
}

#[cfg(test)]
mod tests {
	use crate::timeline::{
		find::context::{self, EntityId, ItemContextRequest, ItemContextResult, Window, WireText},
		pages::tests,
	};

	fn page(cursor: Option<&str>, before: bool, values: &[&str]) -> ItemContextResult {
		let wire = |s: &str| WireText::new(s).unwrap();

		ItemContextResult::Available {
			request: ItemContextRequest {
				work_id: EntityId::new("venue").unwrap(),
				thread_id: EntityId::new("source").unwrap(),
				turn_id: wire("turn"),
				item_id: wire("hit"),
				cursor: cursor.map(wire),
				before,
			},
			items: values
				.iter()
				.map(|item| tests::message("turn", item, "agentMessage", item))
				.collect(),
			previous_cursor: (!before).then(|| wire("earlier")),
			next_cursor: (before || cursor.is_none()).then(|| wire("later")),
		}
	}

	#[test]
	fn a_context_window_keeps_both_paging_directions_and_validates_its_anchor() {
		let mut window = Window::default();

		assert!(window.extend(page(None, false, &["wrong"])).is_err());

		window.extend(page(None, false, &["hit"])).unwrap();

		assert!(window.extend(page(Some("stale"), true, &["a"])).is_err());
		assert!(window.extend(page(Some("earlier"), true, &["hit"])).is_err());

		window.extend(page(Some("earlier"), true, &["a", "b"])).unwrap();

		assert!(window.earlier.is_none());

		window.extend(page(Some("later"), false, &["c", "d"])).unwrap();

		assert!(window.earlier.is_none() && window.later.is_none());

		let actual = window.rows.iter().map(|row| context::id(row).unwrap().1).collect::<Vec<_>>();

		assert_eq!(actual, ["a", "b", "hit", "c", "d"]);
	}
}
