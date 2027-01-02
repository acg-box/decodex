//! Codex owns the active conversation. Grok preferences apply only to new,
//! explicitly approved contributions from the personal Assistant.
use nsh_base::{SelectEntry, SelectItem, SelectValue};
use nsh_core::prelude::{
	self, AnyElement, IntoElement, ParentElement as _, SharedString, Styled as _, View,
};

use crate::{
	composer,
	settings::{self, Client, Request, Tab, agents, appearance, reasoning},
};
use decodex_core::assistant::GrokSelection;
use decodex_protocol::{
	AgentClient, AssistantCommand, ClientFailure, GrokCatalog, GrokOptions, GrokQuota,
};

type Catalog = Request<Option<GrokCatalog>>;
type Account = Request<Option<GrokQuota>>;

const GROK_SCOPE: &str = "For new Grok requests in Assistant.";

// Hold the last observation for this window. Reopening Settings can display it while
// Grok rechecks the visible tab. Sending a request never uses this cached information.
pub(crate) fn mount_grok() {
	if !settings::isolated() {
		prelude::provide_context(Catalog::new());
		prelude::provide_context(Account::new());
	}
}

pub(crate) fn grok_account(client: Client, date: fn(i64) -> Option<String>) -> Option<AnyElement> {
	let request = prelude::use_context::<Account>()?;

	prelude::effect(move || {
		if client.connected.get() {
			refresh_account(client, request, false);
		}
	});

	Some(
		prelude::dynamic(move || {
			let data = request.data.get();

			if data == Some(None) && request.error.get().is_none() {
				let label = if request.active() { "Continue in your browser." } else { "" };

				return settings::card(settings::row(
					"Grok Build",
					label,
					settings::action("Sign in", move || refresh_account(client, request, true))
						.disabled(move || request.active() || !client.connected.get()),
				));
			}

			let quota = data.flatten();
			let detail = if let Some(error) = request.error.get() {
				error
			} else if let Some(quota) = &quota {
				let remaining = 10_000_u16.saturating_sub(quota.used_basis_points);
				let amount = if (1..100).contains(&remaining) {
					"<1%".to_owned()
				} else if remaining % 100 == 0 {
					format!("{}%", remaining / 100)
				} else {
					format!("{:.1}%", f64::from(remaining) / 100.)
				};
				let reset = quota
					.resets_at
					.and_then(date)
					.map(|s| format!(" · Resets {s}"))
					.unwrap_or_default();

				format!("{amount} left this week{reset}")
			} else if request.active() {
				String::new()
			} else {
				"Check your Ultra subscription in Grok Build.".to_owned()
			};
			let title = if quota.is_some() { "Grok Ultra" } else { "Grok Build" };

			settings::card(settings::row(
				title,
				detail,
				settings::refresh_button(
					"Refresh Grok usage".into(),
					move || request.active(),
					move || refresh_account(client, request, false),
				)
				.disabled(move || request.active() || !client.connected.get()),
			))
		})
		.into_element(),
	)
}

pub(super) fn panel(client: Client) -> View {
	let Some(profile) = prelude::use_context::<Catalog>() else {
		return settings::column().child(settings::group("Codex", codex(client)));
	};

	prelude::effect(move || {
		if client.connected.get() {
			refresh_catalog(client, profile);
		}
	});

	// Refreshing identical options or receiving an unrelated Agent update must
	// not close an open menu.
	let catalog = prelude::computed(move || profile.data.get());
	let assistant = prelude::computed(move || {
		let snapshot = client.snapshot.get()?;

		Some((snapshot.assistant.agent_id.clone(), snapshot.assistant.settings.grok.clone()))
	});

	settings::column().child(settings::group("Codex", codex(client))).child(settings::group(
		"Grok",
		prelude::dynamic(move || {
			if catalog.get() == Some(None) && profile.error.get().is_none() {
				return settings::row(
					"Grok Build",
					"Sign in to choose a Grok model.",
					settings::action("Accounts", || prelude::global::<Tab>().set(Tab::Accounts)),
				);
			}

			let Some(data) = catalog.get().flatten().filter(|_| profile.error.get().is_none())
			else {
				return settings::row(
					"Model",
					profile.error.get().unwrap_or_else(|| GROK_SCOPE.to_owned()),
					catalog_button(client, profile),
				);
			};
			let Some((owner, choice)) = assistant.get() else {
				return settings::row(
					"Grok Build",
					"Reconnect to Decodex.",
					catalog_button(client, profile),
				);
			};
			let Some(owner) = owner else {
				return agents::setup(client);
			};

			controls(client, owner, data, choice)
		}),
	))
}

fn controls(
	client: Client,
	owner: String,
	data: GrokCatalog,
	choice: Option<GrokSelection>,
) -> View {
	let choice = choice.as_ref();
	let selected = choice.map(|s| &s.model).or(data.current.as_ref());
	let model = data.models.iter().find(|m| Some(&m.id) == selected);
	let current = data.current.clone();
	let description = if model.is_none() { "Choose an available Grok model." } else { GROK_SCOPE };
	let save = move |value: Option<GrokSelection>| {
		let Some(mut prefs) = client
			.snapshot
			.get_untracked()
			.filter(|s| s.assistant.agent_id.as_ref() == Some(&owner))
			.map(|s| s.assistant.settings.clone())
		else {
			return;
		};

		if prefs.grok != value && !client.busy.get_untracked() && client.connected.get_untracked() {
			prefs.grok = value;

			agents::manage(client, &owner, AssistantCommand::Configure { settings: prefs });
		}
	};
	let model_save = save.clone();
	let default_model = current.clone();
	let picker = picker(
		"Grok model",
		data.models.iter().map(|m| (m.id.clone(), m.name.clone())).collect(),
		selected.map(String::as_str),
		current.as_deref(),
		move |id| {
			model_save((default_model.as_deref() != Some(id)).then(|| GrokSelection {
				model: id.to_owned(),
				effort: None,
				speed: None,
			}));
		},
	);
	let mut rows = vec![settings::row("Model", description, picker).into_element()];

	if let Some(model) = model {
		let selected = choice.cloned().unwrap_or(GrokSelection {
			model: model.id.clone(),
			effort: None,
			speed: None,
		});

		for (title, options, effort) in
			[("Reasoning", &model.effort, true), ("Speed", &model.speed, false)]
		{
			if options.choices.len() < 2 {
				continue;
			}

			let choice = selected.clone();
			let value = if effort { &selected.effort } else { &selected.speed };
			let save = save.clone();
			let default_model = current.clone();
			let native = options.current.clone();
			let control = option(title, options, value.as_deref(), move |id| {
				let mut next = choice.clone();
				let target = if effort { &mut next.effort } else { &mut next.speed };

				*target = (native.as_deref() != Some(id)).then(|| id.to_owned());

				let automatic = default_model.as_ref() == Some(&next.model)
					&& next.effort.is_none()
					&& next.speed.is_none();

				save((!automatic).then_some(next));
			});

			rows.push(settings::row(title, "", control).into_element());
		}
	}

	settings::divided(rows)
}

fn refresh_catalog(client: Client, request: Catalog) {
	let Some(profile) = client.profile.get() else { return };

	request.run("Refresh", fetch(async move { AgentClient::new(profile).grok_catalog().await }));
}

fn refresh_account(client: Client, request: Account, sign_in: bool) {
	let Some(profile) = client.profile.get() else { return };

	request.run(
		if sign_in { "Sign in" } else { "Refresh" },
		fetch(async move {
			let service = AgentClient::new(profile);

			if sign_in { service.sign_in_to_grok().await } else { service.grok_quota().await }
		}),
	);
}

fn catalog_button(client: Client, request: Catalog) -> impl IntoElement {
	settings::refresh_button(
		"Refresh Grok models".into(),
		move || request.active(),
		move || refresh_catalog(client, request),
	)
	.disabled(move || request.active() || !client.connected.get())
}

fn option(
	title: &'static str,
	options: &GrokOptions,
	value: Option<&str>,
	change: impl Fn(&str) + 'static,
) -> AnyElement {
	let native = options.current.as_deref();

	picker(title, options.choices.clone(), value.or(native), native, change)
}

fn picker(
	title: &'static str,
	items: Vec<(String, String)>,
	current: Option<&str>,
	native: Option<&str>,
	change: impl Fn(&str) + 'static,
) -> AnyElement {
	let open = prelude::signal(false);
	let name = items
		.iter()
		.find(|(id, _)| Some(id.as_str()) == current)
		.map(|(_, name)| name.clone())
		.unwrap_or_else(|| "Choose…".to_owned());
	let label = format!("{title} ({name})");
	let accessible = label.clone();
	let trigger = appearance::trigger(move || label.clone(), open)
		.w(|| prelude::px(174. * prelude::font_scale().max(1.)))
		.child(settings::body(name).min_w_0().flex_1().truncate())
		.child(crate::icon("chevron-down", 10., settings::muted));
	let current = current.unwrap_or_default().to_owned();
	let entries = items
		.into_iter()
		.map(|(id, name)| {
			let text =
				if Some(id.as_str()) == native { format!("{name} · Default") } else { name };

			SelectItem::new(id, text)
		})
		.collect::<Vec<_>>();
	let selected = current.clone();

	settings::choices(open, trigger, 220.)
		.accessibility_label(move || Some(SharedString::from(accessible.clone())))
		.items(entries)
		.value(SelectValue::from(current.clone()))
		.render_item(move |entry: &SelectEntry| {
			settings::choice_label(
				entry.title.to_string(),
				entry.value.as_ref() == selected.as_str(),
			)
		})
		.on_change(move |value: &Option<SharedString>| {
			if open.get_untracked()
				&& let Some(id) = value.as_deref()
				&& id != current
			{
				change(id);
			}
		})
		.into_element()
}

fn codex(client: Client) -> View {
	prelude::view()
		.child(prelude::dynamic(move || {
			let (selected, catalog) = composer::current_chat_model(client);
			let options = catalog
				.into_iter()
				.map(|m| (m.model.as_str().to_owned(), m.name))
				.collect::<Vec<_>>();

			if options.is_empty() {
				return None;
			}

			Some(settings::row(
				"Current chat",
				"",
				picker(
					"Codex model",
					options,
					selected.as_ref().map(|v| v.as_str()),
					None,
					move |id| composer::pick_chat_model(client, id),
				),
			))
		}))
		.child(agents::speed(client))
		.child(reasoning::preferences(client))
}

async fn fetch<T>(
	query: impl Future<Output = Result<Result<T, String>, ClientFailure>> + Send + 'static,
) -> Result<T, String>
where
	T: Send + 'static,
{
	crate::background(query)
		.await
		.map_err(|_| "Could not check the service.")?
		.map_err(|_| "Reconnect to Decodex and try again.")?
}
