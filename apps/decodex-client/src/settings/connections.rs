//! Connection observations belong to the selected conversation and its current native source.
use nsh_core::prelude::{
	self, AnyElement, Element as _, IntoElement as _, Memo, ParentElement as _, Styled as _, View,
};

use crate::settings::{self, Client, Request, visibility};
use decodex_protocol::{
	AgentAppInventory, AgentClient, AgentIntegrationsResult, AgentMcpInventory, AgentMcpStatusDto,
	AgentPluginInventory, ClientProfile, EntityId, McpLoginPhase, McpLoginRequest, McpLoginStatus,
	WireText,
};

#[derive(Clone, PartialEq)]
pub(crate) struct ConversationSource {
	pub profile: ClientProfile,
	pub work: EntityId,
	pub(crate) thread: String,
	runtime: EntityId,
}

pub(super) fn source(client: Client) -> Memo<Option<ConversationSource>> {
	prelude::computed(move || selected_source(client))
}

pub(super) fn panel(client: Client) -> View {
	let source = source(client);
	let inventory = prelude::resource(
		move || source.get(),
		|target, _| async move {
			crate::background(async move {
				AgentClient::new(target.profile).integrations(target.work).await
			})
			.await
			.map_err(|_| "Could not check the service.")?
			.map_err(|_| "Could not read connections. Check the service and try again.")
		},
	);

	settings::column().child(prelude::dynamic(move || {
		let Some(target) = source.get() else {
			return settings::group(
				"Connections",
				settings::note(
					"Select a connected conversation to inspect its apps, plugins and MCP servers.",
				)
				.py(prelude::px(10.)),
			);
		};
		let header = settings::row(
			"Conversation connections",
			"Running turns keep their existing tools.",
			settings::action("Refresh", move || inventory.refetch()).disabled(inventory.loading()),
		);
		let mut content = settings::column().child(header);

		if inventory.loading() {
			return content.child(settings::note("Reading connections…"));
		}

		if let Some(error) = inventory.error() {
			return content.child(settings::note(error));
		}

		inventory.with(|result| match result {
			Some(AgentIntegrationsResult::Available { cwd, mcp, plugins, apps }) => {
				content = content
					.child(settings::note(format!("Configured folder: {cwd}")).selectable(true));

				content
					.child(settings::group("MCP servers", servers(&target, mcp)))
					.child(settings::group("Apps", connectors(&target, apps)))
					.child(settings::group("Plugins", catalog(plugins)))
			},
			Some(AgentIntegrationsResult::CapacityExceeded) =>
				content.child(settings::note("There are too many connections to display.")),
			_ => content.child(settings::note(
				"Could not verify this conversation’s connections. Refresh to try again.",
			)),
		})
	}))
}

pub(crate) fn selected_source(client: Client) -> Option<ConversationSource> {
	if !client.connected.get() {
		return None;
	}

	let selected = client.selected.get()?;
	let snapshot = client.snapshot.get()?;
	let item = snapshot.work_items.iter().find(|w| w.id == selected)?;

	Some(ConversationSource {
		profile: client.profile.get()?,
		work: EntityId::new(selected).ok()?,
		thread: item.codex_thread_id.clone()?,
		runtime: snapshot.runtime_source.clone()?,
	})
}

fn message(text: &str) -> View {
	prelude::view().py(prelude::px(8.)).child(settings::note(text))
}

fn servers(source: &ConversationSource, mcp: &AgentMcpInventory) -> View {
	let servers = match mcp {
		AgentMcpInventory::Available { servers } if servers.is_empty() =>
			return message("Codex reported no servers."),
		AgentMcpInventory::Available { servers } => servers,
		AgentMcpInventory::Unsupported =>
			return message("This provider does not support MCP discovery."),
		AgentMcpInventory::Unavailable => return message("Could not read MCP status."),
		AgentMcpInventory::CapacityExceeded =>
			return message("There are too many servers to display."),
	};

	settings::divided(
		servers
			.iter()
			.map(|server| {
				let duplicate = servers.iter().filter(|s| s.name == server.name).count() > 1;

				server_row(source, server, !duplicate).into_element()
			})
			.collect(),
	)
}

fn server_row(source: &ConversationSource, server: &AgentMcpStatusDto, unambiguous: bool) -> View {
	let status = match server.runtime_status.as_deref() {
		Some("notStarted") => "Not started",
		Some("starting") => "Connecting",
		Some("connected") => "Connected",
		Some("authenticationRequired") => "Sign-in required",
		Some("failed") => "Connection failed",
		Some("cancelled") => "Cancelled",
		Some("disabled") => "Disabled",
		_ => "Status unavailable",
	};
	let auth = match server.auth_status.as_str() {
		"notLoggedIn" => "Not signed in",
		"bearerToken" => "Bearer credentials configured",
		"oAuth" | "oauth" => "OAuth credentials recorded",
		"unsupported" => "No supported sign-in method",
		_ => "Authentication status unknown",
	};
	let mut detail = format!("Authentication: {auth}");

	if let Some(environment) = &server.environment_id {
		detail.push_str(&format!("\nEnvironment: {environment}"));
	}
	if let Some(plugin) = &server.plugin_id {
		detail.push_str(&format!("\nPlugin: {plugin}"));
	}
	if let Some(reason) = &server.tools_error {
		detail.push_str(&format!("\nTool discovery failed. {reason}"));
	} else {
		detail.push_str(&format!("\nTools: {} (the list may be cached)", server.tool_count));
	}

	detail.push_str(&format!(
		"\nResources: {}\nTemplates: {}",
		server.resource_count, server.template_count
	));

	let mut v = prelude::view()
		.py(prelude::px(8.))
		.gap(prelude::px(3.))
		.child(settings::body(format!("{} ({status})", server.name)))
		.child(settings::note(detail));

	if let Some(presentation) = &server.presentation {
		v = v.child(settings::note(presentation));
	}
	if let Some(caps) = &server.advertised_capabilities
		&& !caps.is_empty()
	{
		v = v.child(settings::note(format!("Capabilities: {}", caps.join(", "))));
	}

	if unambiguous
		&& server.auth_status == "notLoggedIn"
		&& let Ok(name) = WireText::new(&server.name)
	{
		v = v.child(login(source.clone(), name));
	}

	v
}

fn login(target: ConversationSource, server_name: WireText) -> AnyElement {
	let request = Request::<McpLoginStatus>::new();
	let session = prelude::signal(None::<EntityId>);

	prelude::dynamic(move || {
		let status = request.data.get();
		let finished = status.as_ref().is_some_and(|s| {
			matches!(
				s.phase,
				McpLoginPhase::NativeCompleted
					| McpLoginPhase::Disconnected
					| McpLoginPhase::Expired
					| McpLoginPhase::Failed
			)
		});
		let profile = target.profile.clone();
		let work_id = target.work.clone();
		let server_name = server_name.clone();
		let mut buttons = settings::actions();

		if !finished {
			let caption = if session.get().is_some() { "Check sign-in" } else { "Sign in" };

			buttons = buttons.child(
				settings::action(caption, move || {
					let query = if let Some(session_id) = session.get_untracked() {
						McpLoginRequest::Poll { session_id, work_id: work_id.clone() }
					} else {
						let session_id =
							EntityId::new(crate::request_id()).expect("generated sign-in session");

						session.set(Some(session_id.clone()));
						McpLoginRequest::Start {
							session_id,
							work_id: work_id.clone(),
							server_name: server_name.clone(),
						}
					};
					let profile = profile.clone();

					request.run("Checking sign-in…", async move {
						crate::background(async move {
							AgentClient::new(profile).mcp_login(query).await
						})
						.await?
						.map_err(|_| {
							"Could not verify sign-in. Check the same request again.".to_owned()
						})
					});
				})
				.disabled(request.active()),
			);
		}

		if let Some(status) = &status
			&& status.phase == McpLoginPhase::AwaitingUser
			&& let Some(url) = status.authorization_url.clone()
		{
			buttons = buttons.child(
				settings::action("Open sign-in page", move || {
					drop(prelude::open_url(url.as_str().to_owned()));
				})
				.disabled(request.active() || request.error.get().is_some()),
			);
		}

		prelude::view()
			.child(buttons)
			.child(request.feedback())
			.children(status.map(|s| settings::note(s.message.as_str())))
	})
}

fn connectors(target: &ConversationSource, inventory: &AgentAppInventory) -> View {
	match inventory {
		AgentAppInventory::Unsupported => message("This provider does not support app discovery."),
		AgentAppInventory::Unavailable => message("Could not read the app list."),
		AgentAppInventory::CapacityExceeded => message("There are too many apps to display."),
		AgentAppInventory::Available { apps } if apps.is_empty() =>
			message("Codex reported no apps."),
		AgentAppInventory::Available { apps } => settings::divided(
			apps.iter()
				.map(|app| {
					let status = if !app.enabled {
						"Disabled"
					} else if app.callable {
						"Enabled"
					} else {
						"No callable tools"
					};
					let name = app.runtime_name.as_deref().unwrap_or(&app.id);

					match WireText::new(&app.id) {
						Ok(id) => visibility::panel(target.clone(), id, name, status),
						Err(_) =>
							settings::row(name, &app.id, settings::note(status)).into_element(),
					}
				})
				.collect(),
		),
	}
}

fn catalog(inventory: &AgentPluginInventory) -> View {
	match inventory {
		AgentPluginInventory::Unsupported =>
			message("This provider does not support plugin discovery."),
		AgentPluginInventory::Unavailable => message("Could not read the plugin list."),
		AgentPluginInventory::CapacityExceeded => message("There are too many plugins to display."),
		AgentPluginInventory::Available { plugins, errors } => {
			let mut rows = errors
				.iter()
				.map(|e| settings::note(e).py(prelude::px(6.)).into_element())
				.collect::<Vec<_>>();

			for plugin in plugins {
				let status = if !plugin.installed {
					"Not installed"
				} else if plugin.enabled {
					"Enabled"
				} else {
					"Disabled"
				};
				let detail = plugin
					.disabled_reason
					.clone()
					.unwrap_or_else(|| format!("Policy: {}", plugin.availability));

				rows.push(
					settings::row(&plugin.name, detail, settings::note(status)).into_element(),
				);
			}

			if rows.is_empty() {
				message("Codex reported no plugins.")
			} else {
				settings::divided(rows)
			}
		},
	}
}
