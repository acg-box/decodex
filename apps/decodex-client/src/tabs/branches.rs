//! Retain unresolved attempts even when there is no navigable side chat yet.
use super::{Panel, group, note, row, unavailable};
use crate::tabs::{Kind, Tab, caption, ink};
use nsh_core::prelude::{Element, FluentBuilder, Interactive, ParentElement, Styled, View, px};

pub(super) fn panel(panel: Panel) -> View {
	let strip = panel.strip;
	if strip.branches.loading() {
		return group().child(note("Loading…"));
	}
	if strip.branches.error().is_some() {
		return group()
			.child(note("Could not read side chats. Refresh to try again.").selectable(true));
	}
	strip.branches.with(|result| {
		let Some((family, history)) = result else { return group().child(note("Loading…")) };
		if strip.family.get().as_ref() != Some(family) {
			return unavailable();
		}
		if history.receipts.is_empty() {
			return group().child(note("No recorded side chats."));
		}
		let tabs = strip.tabs.get();
		let mut list = group();
		for receipt in &history.receipts {
			let entry = match receipt.tab(&tabs) {
				Some(tab) => actions(panel, tab),
				None => group()
					.child(
						caption(
							if receipt.kind == Kind::Temporary {
								"Temporary side chat"
							} else {
								"Side chat"
							},
							12.,
							ink(),
						)
						.px(px(6.)),
					)
					.child(note(receipt.message()).selectable(true)),
			};
			list = list.child(entry.py(px(3.)));
		}
		list.when(history.truncated, |v| v.child(note("Showing the newest 100 side chats.")))
	})
}

fn actions(panel: Panel, tab: &Tab) -> View {
	let strip = panel.strip;
	let open = tab.clone();
	let mut item = group().child(row(
		format!("{} {}", if tab.visible { "Open" } else { "Reopen" }, tab.title()),
		move || {
			panel.open.set(false);
			strip.select(&open);
		},
	));
	if tab.kind == Kind::Temporary {
		return item.child(note("Closing this temporary tab discards the side chat."));
	}
	let target = tab.clone();
	item = item.child(
		row(format!("Archive {}", tab.title()), move || {
			panel.open.set(false);
			strip.mutate(&target);
		})
		.disabled({
			let running = tab.running;
			move || running || !strip.ready.get()
		}),
	);
	item.when(tab.running, |v| v.child(note("You can archive this side chat when it is idle.")))
}
