//! An archive has a separate read cursor and no service handle for sending or editing.
use nsh_core::prelude::{self, Owner, Stored};

use crate::{
	settings,
	tabs::find,
	timeline::{self, Client, ParentElement, Rc, Signal, Styled, View},
};
use decodex_protocol::{AgentClient, AgentSnapshotDto, EntityId, WireText};

#[derive(Clone, Copy)]
pub(super) struct Reader {
	owner: Owner,
	client: Client,
	work: Stored<String>,
	thread: Stored<String>,
	loading: Signal<bool>,
	failed: Signal<bool>,
}
impl Reader {
	pub fn fetch(self, cursor: Option<String>) {
		if self.loading.get_untracked() {
			return;
		}

		let client = self.client;
		let work = self.work.get();
		let thread = self.thread.get();
		let (Some(profile), Ok(work_id), Ok(thread_id)) =
			(client.profile.get(), EntityId::new(&work), EntityId::new(&thread))
		else {
			self.failed.set(true);

			return;
		};

		self.loading.set(true);
		self.failed.set(false);

		self.owner.run(|| {
			prelude::spawn(async move {
				let before = cursor.as_ref().and_then(|c| WireText::new(c).ok());
				let previous = client.timeline.get_untracked();
				let response = crate::background(async move {
					AgentClient::new(profile).timeline(work_id, thread_id, before).await
				})
				.await;

				if let Ok(Ok(result)) = response {
					timeline::receive(client, &work, &thread, cursor.as_deref(), result);
				}

				self.loading.set(false);
				self.failed.set(client.timeline.with_untracked(|next| Rc::ptr_eq(next, &previous)));
			})
		});
	}
}

pub(crate) fn archived(
	main: Client,
	snapshot: Rc<AgentSnapshotDto>,
	work: String,
	thread: String,
) -> View {
	// Reuse native page validation and activity details, without changing the active chat.
	let mut client = Client::new();

	client.profile = main.profile;
	client.browser = main.browser;
	client.workspace_alert = main.workspace_alert;

	client.snapshot.set(Some(snapshot));
	client.selected.set(Some(work.clone()));

	let reader = Reader {
		client,
		work: prelude::stored(work.clone()),
		thread: prelude::stored(thread),
		owner: Owner::current(),
		loading: prelude::signal(false),
		failed: prelude::signal(false),
	};

	reader.fetch(None);

	prelude::view()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.child(find::panel(client, move |cursor| reader.fetch(Some(cursor))))
		.child(prelude::when(
			move || reader.failed.get(),
			move || {
				prelude::view()
					.gap(prelude::px(8.))
					.p(prelude::px(16.))
					.items_center()
					.child(timeline::caption("Could not load archived messages."))
					.child(settings::action("Try again", move || {
						reader.fetch(client.timeline.with_untracked(|pages| {
							pages.first().and_then(|p| p.next_cursor.clone())
						}));
					}))
			},
		))
		.child(prelude::when(
			move || !reader.failed.get() || client.timeline.with(|p| !p.is_empty()),
			move || {
				timeline::conversation(
					client,
					Some(work.clone()),
					prelude::computed(|| 0.),
					Some(reader),
				)
			},
		))
}
