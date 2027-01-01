//! Retain unresolved attempts even when there is no navigable side chat yet.
use nsh_core::prelude::{
	self, Element as _, FluentBuilder as _, Interactive as _, ParentElement as _, Styled as _, View,
};

use crate::{
	settings,
	tabs::{
		self, Kind, Tab,
		options::{self, Panel},
	},
};

pub(super) fn panel(panel: Panel) -> View {
	let strip = panel.strip;

	if strip.branches.loading() {
		return options::group().child(options::note("Loading…"));
	}
	if strip.branches.error().is_some() {
		return options::group().child(
			options::note("Could not read side chats. Refresh to try again.").selectable(true),
		);
	}

	strip.branches.with(|result| {
		let Some((family, history)) = result else {
			return options::group().child(options::note("Loading…"));
		};

		if strip.family.get().as_ref() != Some(family) {
			return options::unavailable();
		}
		if history.receipts.is_empty() {
			return options::group().child(options::note("No recorded side chats."));
		}

		let tabs = strip.tabs.get();
		let mut list = options::group();

		for receipt in &history.receipts {
			let entry = match receipt.tab(&tabs) {
				Some(tab) => actions(panel, tab),
				None => options::group()
					.child(
						tabs::caption(
							if receipt.kind == Kind::Temporary {
								"Temporary side chat"
							} else {
								"Side chat"
							},
							12.,
							settings::ink(),
						)
						.px(prelude::px(6.)),
					)
					.child(options::note(receipt.message()).selectable(true)),
			};

			list = list.child(entry.py(prelude::px(3.)));
		}

		list.when(history.truncated, |v| {
			v.child(options::note("Showing the newest 100 side chats."))
		})
	})
}

fn actions(panel: Panel, tab: &Tab) -> View {
	let strip = panel.strip;
	let open = tab.clone();
	let mut item = options::group().child(options::row(
		format!("{} {}", if tab.visible { "Open" } else { "Reopen" }, tab.title()),
		move || {
			panel.open.set(false);
			strip.select(&open);
		},
	));

	if tab.kind == Kind::Temporary {
		return item.child(options::note("Closing this temporary tab discards the side chat."));
	}

	let target = tab.clone();

	item = item.child(
		options::row(format!("Archive {}", tab.title()), move || {
			panel.open.set(false);
			strip.mutate(&target);
		})
		.disabled({
			let running = tab.running;

			move || running || !strip.ready.get()
		}),
	);

	item.when(tab.running, |v| {
		v.child(options::note("You can archive this side chat when it is idle."))
	})
}
