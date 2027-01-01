//! Native thread attachments. Listing a URL never fetches its contents.
use nsh_core::{
	element,
	prelude::{
		self, Accessible as _, IntoElement, ParentElement as _, Signal, Stored, Styled as _, View,
	},
};
use url::Url;

use crate::{
	composer,
	composer::details::{self, Client},
	settings,
};
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentResourceDto, AgentResourcesResult, AgentSnapshotDto,
	EntityId, ResourceOwner, ResourceOwnersRequest, ResourceOwnersResult, WireText,
};

#[derive(Clone, Copy)]
struct Form {
	title: Signal<String>,
	url: Signal<String>,
	pending: Stored<Option<AgentActionDto>>,
	feedback: Signal<Option<String>>,
}
impl Form {
	fn change(self, client: Client, action: AgentActionDto) {
		if !client.connected.get_untracked() || client.busy.get_untracked() {
			return;
		}

		self.feedback.set(None);
		client.action(action.clone());

		if client.busy.get_untracked() {
			self.pending.replace(Some(action));
		}
	}

	fn add(self, client: Client, work_id: EntityId) {
		let title = self.title.get_untracked();
		let url = link(&self.url.get_untracked());
		let Some(url) = url.filter(|_| !title.trim().is_empty()) else {
			self.feedback.set(Some(
				"Enter a title and an HTTP or HTTPS link without a username or password.".into(),
			));

			return;
		};
		let (Ok(title), Ok(url)) = (WireText::new(title.trim()), WireText::new(url.as_str()))
		else {
			self.feedback.set(Some("Shorten the title and URL to 4 KiB each.".into()));

			return;
		};

		self.change(client, AgentActionDto::AddResourceLink { work_id, title, url });
	}

	fn readback(self, result: &AgentResourcesResult) {
		let Some(request) = self.pending.replace(None) else { return };

		if !observed(&request, result) {
			self.feedback.set(Some(
				"Could not confirm this change. Refresh the list before trying again.".into(),
			));
		} else if let AgentActionDto::AddResourceLink { title, url, .. } = &request
			&& self.title.get_untracked().trim() == title.as_str()
			&& link(&self.url.get_untracked()).as_ref().is_some_and(|u| u.as_str() == url.as_str())
		{
			self.title.set(String::new());
			self.url.set(String::new());
			self.feedback.set(Some("Link saved.".into()));
		} else if matches!(request, AgentActionDto::RemoveResource { .. }) {
			self.feedback.set(Some("Association removed.".into()));
		}
	}
}

pub(super) fn panel(client: Client, work: EntityId) -> impl IntoElement {
	let open = prelude::signal(false);
	let focus = prelude::stored(false);
	let form = Form {
		title: prelude::signal(String::new()),
		url: prelude::signal(String::new()),
		pending: prelude::stored(None),
		feedback: prelude::signal(None),
	};
	let work_id = work.clone();
	let list = prelude::resource(
		move || {
			if !open.get() || !client.connected.get() || client.busy.get() {
				return None;
			}

			Some((client.profile.get()?, work_id.clone()))
		},
		|(profile, work), _| async move {
			crate::background(async move {
				AgentClient::new(profile)
					.resources(work)
					.await
					.unwrap_or(AgentResourcesResult::Unavailable)
			})
			.await
		},
	);

	prelude::effect(move || {
		if open.get() && client.connected.get() && !client.busy.get() && !list.loading() {
			if list.error().is_some() {
				form.readback(&AgentResourcesResult::Unavailable)
			} else if let Some(result) = list.get() {
				form.readback(&result);
			}
		}
	});

	prelude::view()
		.gap(prelude::px(4.))
		.child(prelude::dynamic(move || {
			composer::row("Task resources", open.get(), move || {
				focus.replace(true);

				open.update(|v| *v = !*v)
			})
		}))
		.child(prelude::dynamic(move || {
			if !open.get() {
				return None;
			}

			let root = prelude::view().gap(prelude::px(6.)).child(prelude::dynamic(move || {
				form.feedback.get().map(crate::composer::details::note)
			}));

			if !client.connected.get() {
				return Some(root.child(details::note("Reconnect to see task resources.")));
			}
			if client.busy.get() || list.loading() {
				return Some(root.child(details::note("Checking task resources…")));
			}

			let result = list
				.get()
				.filter(|_| list.error().is_none())
				.unwrap_or(AgentResourcesResult::Unavailable);
			let retry = composer::row("Refresh resources", false, move || {
				form.feedback.set(None);

				list.refetch()
			});

			Some(match result {
				AgentResourcesResult::Unsupported =>
					root.child(details::note("This provider does not support task resources.")),
				AgentResourcesResult::CapacityExceeded =>
					root.child(details::note("Too many resources to display.")),
				AgentResourcesResult::Unavailable =>
					root.child(details::note("Task resources are unavailable.")).child(retry),
				AgentResourcesResult::Available { resources } => {
					let target = work.clone();
					let mut stack = root
						.child(field("Link title", form.title, focus.replace(false)))
						.child(field("URL", form.url, false))
						.child(composer::row("Add link", false, move || {
							form.add(client, target.clone())
						}));

					if resources.is_empty() {
						stack = stack.child(details::note("No task resources."));
					}

					for item in resources {
						stack = stack.child(composer::separator()).child(entry(
							client,
							work.clone(),
							form,
							item,
						));
					}

					stack.child(retry)
				},
			})
		}))
}

fn link(value: &str) -> Option<Url> {
	Url::parse(value.trim()).ok().filter(|u| {
		matches!(u.scheme(), "https" | "http")
			&& u.host_str().is_some()
			&& u.username().is_empty()
			&& u.password().is_none()
	})
}

fn payload(resource: &AgentResourceDto) -> serde_json::Value {
	if resource.payload_omitted {
		return serde_json::Value::Null;
	}

	serde_json::from_str(&resource.payload_json).unwrap_or_default()
}

fn observed(request: &AgentActionDto, result: &AgentResourcesResult) -> bool {
	let AgentResourcesResult::Available { resources } = result else { return false };

	match request {
		AgentActionDto::RemoveResource { attachment_type, identity_key, .. } =>
			!resources.iter().any(|r| {
				r.attachment_type == attachment_type.as_str()
					&& r.identity_key == identity_key.as_str()
			}),
		AgentActionDto::AddResourceLink { url, .. } => resources.iter().any(|r| {
			r.attachment_type == "decodex.link" && payload(r)["url"].as_str() == Some(url.as_str())
		}),
		_ => false,
	}
}

fn field(label: &'static str, value: Signal<String>, focus: bool) -> impl IntoElement {
	element::input()
		.label(label)
		.placeholder(label)
		.auto_focus(focus)
		.auto_correct(false)
		.value(value)
		.on_change(move |s: &str| value.set(s.to_owned()))
		.h(prelude::px(40.))
		.px(prelude::px(8.))
		.text_color(|| prelude::rgb(settings::ink()))
		.text_size(prelude::px(12.5))
		.bg(prelude::rgba(0x8087971a))
		.rounded(prelude::px(7.))
}

fn entry(client: Client, work_id: EntityId, form: Form, item: AgentResourceDto) -> View {
	let content = payload(&item);
	let title = content["title"]
		.as_str()
		.or_else(|| content["name"].as_str())
		.unwrap_or(&item.identity_key);
	let mut root = prelude::view().gap(prelude::px(3.)).child(details::body(title));

	if let Some(url) = content["url"].as_str().and_then(link) {
		root = root.child(details::note(url.as_str())).child(composer::row(
			"Open link",
			false,
			move || drop(prelude::open_url(url.to_string())),
		));
	} else if item.payload_omitted {
		root = root.child(details::note("Resource details are hidden."));
	}

	let (Ok(attachment_type), Ok(identity_key)) =
		(WireText::new(item.attachment_type), WireText::new(item.identity_key))
	else {
		return root;
	};
	let request = ResourceOwnersRequest {
		work_id: work_id.clone(),
		attachment_type: attachment_type.clone(),
		identity_key: identity_key.clone(),
		archived: None,
		cursor: None,
	};

	root.child(related(client, request)).child(composer::row(
		"Remove association",
		false,
		move || {
			form.change(
				client,
				AgentActionDto::RemoveResource {
					work_id: work_id.clone(),
					attachment_type: attachment_type.clone(),
					identity_key: identity_key.clone(),
				},
			);
		},
	))
}

fn destination<'a>(snapshot: &AgentSnapshotDto, owner: &'a ResourceOwner) -> Option<&'a str> {
	let id = owner.work_id.as_ref()?.as_str();

	snapshot
		.work_items
		.iter()
		.any(|work| {
			work.id == id && work.codex_thread_id.as_deref() == Some(owner.thread_id.as_str())
		})
		.then_some(id)
}

fn related(client: Client, first: ResourceOwnersRequest) -> impl IntoElement {
	let selection = prelude::signal(None::<ResourceOwnersRequest>);
	let result = prelude::resource(
		move || Some((client.profile.get()?, selection.get()?)),
		|(profile, request), _| async move {
			crate::background(async move {
				AgentClient::new(profile)
					.resource_owners(request)
					.await
					.unwrap_or(ResourceOwnersResult::Unavailable)
			})
			.await
		},
	);

	prelude::view()
		.child(composer::row("Related conversations", false, move || {
			selection.update(|s| *s = if s.is_some() { None } else { Some(first.clone()) });
		}))
		.child(prelude::dynamic(move || {
			let selected = selection.get()?;
			let mut list = prelude::view().gap(prelude::px(4.));

			if result.loading() {
				return Some(list.child(details::note("Finding related conversations…")));
			}

			match result.get().filter(|_| result.error().is_none()) {
				Some(ResourceOwnersResult::Available { request, owners, next_cursor, .. })
					if selected == request =>
				{
					for (label, archived) in
						[("All", None), ("Current", Some(false)), ("Archived", Some(true))]
					{
						let filter =
							ResourceOwnersRequest { archived, cursor: None, ..request.clone() };

						list = list.child(composer::row(
							label,
							archived == request.archived,
							move || selection.set(Some(filter.clone())),
						));
					}

					if owners.is_empty() {
						list = list.child(details::note("No matching conversations on this page."));
					}

					for owner in owners {
						let account =
							owner.account_id.as_ref().map_or("Account not retained".into(), |id| {
								format!("Account: {}", id.as_str())
							});
						let state = if owner.archived { " (archived)" } else { "" };

						list = list
							.child(details::body(format!("{}{state}", owner.title)))
							.child(details::note(account));

						if let Some(id) = client
							.snapshot
							.with(|s| destination(s.as_deref()?, &owner).map(str::to_owned))
						{
							list =
								list.child(composer::row("Open conversation", false, move || {
									if client
										.snapshot
										.with_untracked(|s| destination(s.as_deref()?, &owner))
										.is_some()
									{
										client.composer.menu.set(None);
										client.open(id.clone());
									}
								}));
						} else {
							list = list.child(composer::row("Copy thread ID", false, move || {
								drop(prelude::set_clipboard_text(
									owner.thread_id.as_str().to_owned(),
								))
							}));
						}
					}

					list = list.child(details::note(
						"Only conversations linked in this store are included.",
					));

					if let Some(cursor) = next_cursor {
						let next = ResourceOwnersRequest { cursor: Some(cursor), ..request };

						list = list.child(composer::row("Next conversations", false, move || {
							selection.set(Some(next.clone()))
						}));
					}
				},
				Some(ResourceOwnersResult::Unsupported) =>
					list =
						list.child(details::note("This store does not list related conversations.")),
				_ =>
					list = list
						.child(details::note("Related conversations are unavailable."))
						.child(composer::row("Try again", false, move || result.refetch())),
			}

			Some(list)
		}))
}

#[cfg(test)]
mod tests {
	use crate::composer::details::resources::{
		self, AgentActionDto, AgentResourceDto, AgentResourcesResult, EntityId, WireText,
	};

	#[test]
	fn only_browsable_addresses_without_credentials_can_be_saved_or_opened() {
		assert_eq!(
			resources::link("  HTTPS://EXAMPLE.org  ").unwrap().as_str(),
			"https://example.org/"
		);

		for url in
			["file:///a", "javascript:void(0)", "https://x:y@host/", "https://user@host", "https:"]
		{
			assert!(resources::link(url).is_none(), "{url}");
		}
	}

	#[test]
	fn readback_requires_a_complete_page_and_the_same_resource() {
		let work_id = EntityId::new("local").unwrap();
		let add = AgentActionDto::AddResourceLink {
			work_id: work_id.clone(),
			title: WireText::new("Title").unwrap(),
			url: WireText::new("https://example.org/").unwrap(),
		};
		let remove = AgentActionDto::RemoveResource {
			work_id,
			attachment_type: WireText::new("decodex.link").unwrap(),
			identity_key: WireText::new("entry").unwrap(),
		};
		let mut item = AgentResourceDto {
			id: "one".into(),
			attachment_type: "decodex.link".into(),
			identity_key: "entry".into(),
			payload_json: r#"{"url":"https://example.org/","title":"Existing"}"#.into(),
			payload_omitted: false,
			created_at: 0,
		};
		let list = |item: &AgentResourceDto| AgentResourcesResult::Available {
			resources: vec![item.clone()],
		};

		assert!(resources::observed(&add, &list(&item)));
		assert!(!resources::observed(&remove, &list(&item)));

		item.payload_omitted = true;

		assert!(!resources::observed(&add, &list(&item)));

		item.payload_omitted = false;
		item.attachment_type = "different".into();

		assert!(!resources::observed(&add, &list(&item)));
		assert!(resources::observed(&remove, &list(&item)));
		assert!(!resources::observed(&remove, &AgentResourcesResult::Unavailable));
		assert!(!resources::observed(&remove, &AgentResourcesResult::CapacityExceeded));
	}
}
