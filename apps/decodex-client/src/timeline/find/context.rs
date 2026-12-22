//! Show a read-only slice around the selected native search hit. Keep the full timeline
//! mounted, so leaving Find restores its position, local disclosures and text selection.
use std::{collections::HashSet, rc::Rc};

use decodex_protocol::{
	AgentClient, AgentTimelineContent as Content, ClientProfile, ConversationMatch, EntityId,
	ItemContextRequest as Request, ItemContextResult as ResultPage, WireText,
};
use nsh_core::{
	RevealOptions, ScrollAlignment,
	prelude::{
		Element, FluentBuilder, Interactive, IntoElement, Memo, ParentElement, Styled, View,
		computed, dynamic, each, effect, element_ref, px, resource, rgb, rgba, signal, text,
		untracked, view, when,
	},
};

use super::super::{Client, caption, control, ink, response};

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

pub(in crate::timeline) fn reader(
	client: Client,
	indexed: Memo<Option<Rc<ConversationMatch>>>,
	offset: Memo<f32>,
	original: View,
) -> View {
	view()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.relative()
		.child(original.style_when(move || indexed.get().is_some(), |s| s.invisible()))
		.child(dynamic(move || {
			let hit = indexed.get()?;
			let work = EntityId::new(client.selected.get()?).ok()?;
			let source = client.profile.get()?;
			let request = Request {
				work_id: work,
				thread_id: hit.thread_id.clone(),
				turn_id: hit.turn_id.clone(),
				item_id: hit.item_id.clone(),
				cursor: None,
				before: false,
			};
			Some(untracked(move || {
				view()
					.absolute()
					.inset_0()
					.mr(move || px(offset.get().max(0.)))
					.ml(move || px((-offset.get()).max(0.)))
					.child(contents(source, request, hit.snippet.clone()))
			}))
		}))
}

fn contents(profile: ClientProfile, request: Request, snippet: String) -> impl IntoElement {
	let anchor = request.item_id.clone();
	let page = signal(request);
	let window = signal(Window::default());
	let context = resource(
		move || Some((profile.clone(), page.get())),
		move |(profile, request), _| async move {
			let result =
				crate::background(
					async move { AgentClient::new(profile).item_context(request).await },
				)
				.await
				.map_err(|_| ())?
				.map_err(|_| ())?;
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
						block(&item).when(selected, |v| v.bg(rgba(0xffbc4240)).element_ref(&target))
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

fn block(item: &Content) -> View {
	let Content::Item { kind, text: body, activity, truncated, attachments, .. } = item else {
		return view();
	};
	let label = match kind.as_str() {
		"userMessage" => "You",
		"agentMessage" => "Assistant",
		_ => activity.as_ref().map_or(kind.as_str(), |action| &action.label),
	};
	let mut area = view().w_full().gap(px(5.)).p(px(8.)).rounded(px(6.)).child(caption(label));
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
