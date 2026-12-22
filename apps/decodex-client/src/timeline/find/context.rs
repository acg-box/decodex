//! Read one native turn from a search result or a tool disclosure. Keep the full timeline
//! mounted, so leaving Find restores its position, local disclosures and text selection.
use std::{collections::HashSet, rc::Rc};

use decodex_protocol::{
	AgentClient, AgentTimelineContent as Content, ClientProfile, ConversationMatch, EntityId,
	ItemContextRequest as Request, ItemContextResult as ResultPage, WireText,
};
use nsh_core::{
	RevealOptions, ScrollAlignment,
	prelude::{
		Accessible, Element, FluentBuilder, Interactive, IntoElement, Memo, ParentElement, Signal,
		Styled, View, computed, dynamic, each, effect, element_ref, on_key, provide_context, px,
		resource, rgb, set_timeout, signal, text, untracked, use_context, view, when,
	},
};

use super::super::{Client, Item, Key, Kind, Row, caption, control, ink, process, response};
use crate::tabs::find;

type Reference = Rc<ConversationMatch>;

#[derive(Clone, Copy)]
struct Direct(Signal<Option<Reference>>);

// An activity inside this reader already has its surrounding messages.
#[derive(Clone, Copy)]
struct InsideTurn;

pub(in crate::timeline) fn show_context(hit: Reference) -> Option<View> {
	if use_context::<InsideTurn>().is_some() {
		return None;
	}
	let Direct(direct) = use_context()?;
	Some(navigation(
		"Show in conversation",
		"Read this step with the rest of its turn.",
		move || direct.set(Some(hit.clone())),
	))
}

fn navigation(label: &'static str, help: &'static str, action: impl Fn() + 'static) -> View {
	command(label, action)
		.accessibility_description(help)
		.tooltip(view().px(px(8.)).py(px(6.)).child(text(help).text_size(px(12.))))
}

fn command(label: &'static str, action: impl Fn() + 'static) -> View {
	control(label).h(px(26.)).px(px(6.)).child(caption(label)).on_press(action)
}

#[derive(Clone, Copy)]
pub(in crate::timeline) struct Reader {
	direct: Signal<Option<Reference>>,
	active: Memo<Option<Reference>>,
	cursor: Memo<Option<String>>,
	pub(super) located: Signal<Option<Key>>,
}

#[derive(Clone, Default, PartialEq)]
struct Window {
	rows: Vec<Rc<Content>>,
	earlier: Option<WireText>,
	later: Option<WireText>,
}

fn id(content: &Content) -> Option<(&str, &str)> {
	match content {
		Content::Item { turn_id, item_id, .. } => Some((turn_id, item_id)),
		_ => None,
	}
}

impl Window {
	fn extend(&mut self, page: ResultPage) -> Result<(), ()> {
		let ResultPage::Available { request, items, previous_cursor, next_cursor } = page else {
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

impl Reader {
	pub(super) fn new(
		client: Client,
		indexed: Memo<Option<Reference>>,
		cursor: Memo<Option<String>>,
	) -> Self {
		let direct = signal(None);
		provide_context(Direct(direct));
		let active = computed(move || direct.get().or_else(|| indexed.get()));
		let located = signal(None);
		// Returning to this same reference later must scroll to it again.
		effect(move || {
			if direct.get().is_some() {
				located.set(None);
			}
		});
		// Starting a new search leaves the previous direct reference behind.
		let search = computed(move || {
			(find::active(client), find::query(client), find::options(client), find::index(client))
		});
		effect(move || {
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
		view()
			.flex_1()
			.min_h_0()
			.min_w_0()
			.relative()
			.child(original.style_when(move || self.active.get().is_some(), |s| s.invisible()))
			.child(dynamic(move || {
				let hit = self.active.get()?;
				let source = client.profile.get()?;
				let request = Request {
					work_id: EntityId::new(client.selected.get()?).ok()?,
					thread_id: hit.thread_id.clone(),
					turn_id: hit.turn_id.clone(),
					item_id: hit.item_id.clone(),
					cursor: None,
					before: false,
				};
				Some(untracked(move || {
					let target = super::key(&hit);
					view()
						.absolute()
						.inset_0()
						.mr(move || px(offset.get().max(0.)))
						.ml(move || px((-offset.get()).max(0.)))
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
		let locating = signal(false);
		let failed = signal(false);
		if self.direct.get_untracked().is_some() {
			on_key("escape", move |_| self.close(client));
		}
		// Read only through the normal conversation pager. It owns source, account,
		// cursor and overlap checks. Changing the selected reference cancels this effect.
		effect(move || {
			if locating.get() {
				set_timeout(std::time::Duration::from_secs(15), move || {
					if locating.try_get() == Some(true) {
						locating.set(false);
						failed.set(true);
					}
				});
			}
		});
		let seen = signal(HashSet::<String>::new());
		let present = computed({
			let target = target.clone();
			move || {
				rows.with(|all| {
					all.iter().any(|row| match &row.body {
						super::Body::Message(item) => item.key == target,
						super::Body::Tools { items, .. } | super::Body::Steps(items) =>
							items.iter().any(|item| item.key == target),
					})
				})
			}
		});
		effect(move || {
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
		view()
			.w_full()
			.gap(px(4.))
			.px(px(16.))
			.pb(px(8.))
			.child(when(
				move || failed.get(),
				|| {
					caption(
						"Could not locate this item in the full conversation. You can still read this turn.",
					)
					.selectable(true)
				},
			))
			.child(
				view()
					.flex_row()
					.flex_wrap()
					.items_center()
					.justify_between()
					.gap(px(4.))
					.child(caption("Conversation history (this turn)"))
					.child(
						view()
							.flex_row()
							.flex_wrap()
							.items_center()
							.gap(px(4.))
							.child(dynamic(move || {
								if locating.get() {
									command("Cancel locating", move || locating.set(false))
								} else {
									navigation(
										"Show in conversation",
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

fn contents(
	client: Client,
	profile: ClientProfile,
	request: Request,
	snippet: String,
	disclosed: Option<Key>,
) -> impl IntoElement {
	provide_context(InsideTurn);
	let expanded = signal(disclosed.into_iter().collect::<HashSet<_>>());
	let thread = request.thread_id.clone();
	let anchor = request.item_id.clone();
	let page = signal(request);
	let window = signal(Window::default());
	let context = resource(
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
			if !matches!(&result, ResultPage::Available { request, .. } if *request == expected) {
				return Err(());
			}
			let mut applied = Err(());
			window.update(|data| applied = data.extend(result));
			applied
		},
	);
	let target = element_ref();
	let ready = computed(move || window.with(|data| !data.rows.is_empty()));
	effect(move || {
		if ready.get() {
			nsh_core::element::after_render(move || {
				target.reveal(RevealOptions::default().vertical(ScrollAlignment::Center));
			});
		}
	});
	let paging = move |before| {
		dynamic(move || {
			let cursor = window
				.with(|data| if before { data.earlier.clone() } else { data.later.clone() })?;
			let label = if before { "Show earlier context" } else { "Show later context" };
			Some(
				control(label)
					.h(px(26.))
					.px(px(8.))
					.self_center()
					.disabled(move || context.loading())
					.child(caption(label))
					.on_press(move || {
						page.update(|p| {
							p.before = before;
							p.cursor = Some(cursor.clone());
						});
					}),
			)
		})
	};
	crate::motion::scroll().flex_1().min_h_0().child(
		view().w_full().items_center().px(px(16.)).py(px(12.)).child(
			view()
				.w_full()
				.max_w(px(880.))
				.gap(px(8.))
				.child(paging(true))
				.child(when(move || !ready.get(), move || excerpt(&snippet)))
				.child(each(
					move || window.with(|data| data.rows.clone()),
					|row: &Rc<Content>| id(row).map(|(_, item)| item.to_owned()),
					move |row, _| {
						let item = row.get_untracked();
						let selected = id(&item).is_some_and(|(_, item)| item == anchor.as_str());
						block(client, thread.as_str(), &item, expanded).when(selected, |v| {
							v.border_l(px(2.))
								.border_color(|| rgb(crate::settings::palette().blue))
								.element_ref(&target)
						})
					},
				))
				.child(dynamic(move || {
					if context.loading() {
						return view().child(caption("Reading messages…"));
					}
					if context.error().is_some() {
						return view()
							.flex_row()
							.items_center()
							.gap(px(6.))
							.child(caption("Could not read the surrounding messages."))
							.child(
								control("Retry")
									.h(px(24.))
									.px(px(6.))
									.on_press(move || context.refetch())
									.child(caption("Retry")),
							);
					}
					view()
				}))
				.child(paging(false)),
		),
	)
}

fn excerpt(snippet: &str) -> View {
	view().gap(px(8.)).child(caption("Matching excerpt")).child(
		text(snippet.to_owned())
			.text_size(px(14.))
			.line_height(px(21.))
			.text_color(|| rgb(ink()))
			.selectable(true),
	)
}

fn block(client: Client, thread: &str, item: &Content, expanded: Signal<HashSet<Key>>) -> View {
	let Content::Item { kind, text: body, activity, truncated, attachments, .. } = item else {
		return view();
	};
	if activity.is_some()
		&& let Some(tool) = Item::native(thread, item)
		&& tool.kind == Kind::Tool
	{
		return view()
			.px(px(8.))
			.py(px(4.))
			.child(process::activity(client, &tool, expanded))
			.children(attachments.iter().map(|a| caption(&a.label).selectable(true)))
			.when(*truncated, |v| v.child(caption("This message is incomplete.")));
	}
	let label = match kind.as_str() {
		"userMessage" => "You",
		"agentMessage" => "Assistant",
		_ => activity.as_ref().map_or(kind.as_str(), |action| &action.label),
	};
	let mut area = view().w_full().gap(px(5.)).p(px(8.)).child(caption(label));
	if !body.is_empty() {
		area = if kind == "agentMessage" {
			area.child(response(body))
		} else {
			area.child(
				text(body.clone())
					.text_size(px(14.))
					.line_height(px(21.))
					.text_color(|| rgb(ink()))
					.selectable(true),
			)
		};
	}
	if let Some(action) = activity
		&& !action.detail.is_empty()
		&& action.detail != *body
	{
		area = area.child(caption(&action.detail).selectable(true));
	}
	area.children(attachments.iter().map(|a| caption(&a.label).selectable(true)))
		.when(*truncated, |v| v.child(caption("This message is incomplete.")))
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::timeline::pages::tests::message;

	fn page(cursor: Option<&str>, before: bool, values: &[&str]) -> ResultPage {
		let wire = |s: &str| WireText::new(s).unwrap();
		ResultPage::Available {
			request: Request {
				work_id: EntityId::new("venue").unwrap(),
				thread_id: EntityId::new("source").unwrap(),
				turn_id: wire("turn"),
				item_id: wire("hit"),
				cursor: cursor.map(wire),
				before,
			},
			items: values.iter().map(|item| message("turn", item, "agentMessage", item)).collect(),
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
		let actual = window.rows.iter().map(|row| id(row).unwrap().1).collect::<Vec<_>>();
		assert_eq!(actual, ["a", "b", "hit", "c", "d"]);
	}
}
