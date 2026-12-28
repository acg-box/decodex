//! Manage the optional Chrome helper and native plugin. Setup never sends a prompt.
use std::{env, path::PathBuf, process::Command};

use decodex_components::{ComponentStore, NativePlugins, PluginAction, PluginComponent};
use decodex_pro_bridge::{Config, ConnectionState, ProBridge, install};
use nsh_core::prelude::{
	AnyElement, FluentBuilder, IntoElement, ParentElement, Styled, computed, dynamic, px, signal,
	view,
};

use super::{
	Request, action, actions,
	components::{self, header},
	note, row, worker,
};

#[derive(Clone, Copy, PartialEq)]
enum Action {
	Inspect,
	Install,
	Update,
	Reinstall,
	Connect,
	Disconnect,
	EnableTools,
	Extension,
	Folder,
	Remove,
}

#[derive(Clone, Default)]
struct Status {
	version: Option<String>,
	connected: Option<ConnectionState>,
	tools: Option<bool>,
}

impl Status {
	fn help(&self) -> &'static str {
		if self.version.is_none() {
			return "Setup installs a local helper and Chrome extension files. Research uses your ChatGPT Pro subscription.";
		}
		match self.connected {
			None =>
				"In Chrome Extensions, turn on Developer mode, choose Load unpacked and select the extension folder. Then connect to ChatGPT.",
			Some(ConnectionState::SignInRequired) =>
				"Sign in to ChatGPT in the research tab, then connect again.",
			Some(ConnectionState::VerificationRequired) =>
				"Complete verification in the research tab, then connect again.",
			Some(ConnectionState::AttentionRequired) =>
				"Open the research tab to finish setup, then connect again.",
			Some(ConnectionState::Connected) if self.tools == Some(true) =>
				"Research tools are ready. Decodex checks the model for each answer.",
			Some(ConnectionState::Connected) =>
				"Chrome is connected. Enable the research tools for your Agents.",
		}
	}
}

pub(super) fn panel(checks: &mut components::Checks) -> AnyElement {
	let expanded = signal(false);
	let request = Request::new();
	let run = move |op| {
		let progress = match op {
			Action::Inspect => components::CHECKING,
			Action::Connect => "Opening ChatGPT…",
			Action::Remove => "Uninstalling research tools and keeping results…",
			_ => "Preparing research tools…",
		};
		request.run(progress, worker(move || apply(op)));
	};
	let status = checks.register(request, || true, move || run(Action::Inspect));
	run(Action::Inspect);
	let detail = move || {
		request.data.with(|result| match result {
			None => String::new(),
			Some(state) =>
				state.version.as_deref().map_or_else(|| "Not installed".into(), components::version),
		})
	};
	let entry = computed(move || {
		request.data.with(|result| {
			result.as_ref().map(|state| {
				if state.version.is_none() {
					("Install", Action::Install)
				} else if state.connected.is_none() {
					("Connect", Action::Connect)
				} else {
					("Open ChatGPT", Action::Connect)
				}
			})
		})
	});
	let heading = header("Decodex Pro Research", detail, Some(status), expanded, move || {
		entry
			.get()
			.map(|(label, op)| action(label, move || run(op)).disabled(move || request.active()))
	});
	view()
		.child(heading)
		.child(crate::motion::disclosure(computed(move || expanded.get()), None, move || {
			view().pl(px(18.)).pb(px(6.)).child(dynamic(move || {
				let Some(state) = request.data.get() else { return view() };
				let busy = request.active();
				let trigger =
					move |label, operation| action(label, move || run(operation)).disabled(busy);
				let mut body = view().child(note(state.help()).py(px(6.)));
				if state.version.is_some() {
					body = body
						.child(
							actions()
								.py(px(6.))
								.child(trigger("Chrome extension", Action::Extension))
								.child(trigger("Show folder", Action::Folder))
								.when(state.connected.is_some(), |v| {
									v.child(trigger("Close setup", Action::Disconnect))
								})
								.when(state.tools == Some(false), |v| {
									v.child(trigger("Enable Agent tools", Action::EnableTools))
								}),
						)
						.child(row(
							"Installation",
							"Uninstall keeps your research results.",
							actions()
								.child(trigger("Update", Action::Update))
								.child(trigger("Reinstall", Action::Reinstall))
								.child(trigger("Uninstall", Action::Remove)),
						));
				}
				body
			}))
		}))
		.into_element()
}

fn apply(op: Action) -> Result<Status, String> {
	let root = ComponentStore::for_user()?.research_directory();
	let registration = PathBuf::from(env::var_os("HOME").ok_or("Home is unavailable.")?)
		.join("Library/Application Support/Google/Chrome/NativeMessagingHosts");
	let installed = install::inspect(&root, &registration)?;
	if installed.is_none() && !matches!(op, Action::Install | Action::Reinstall) {
		return Ok(Status::default());
	}
	let plugin = PluginComponent {
		name: "decodex-research".into(),
		marketplace: "decodex-research".into(),
		source: root.to_string_lossy().into_owned(),
	};
	let tools = |action| NativePlugins::for_user()?.apply(&plugin, action);
	let runtime = tokio::runtime::Handle::current();
	let bridge = || ProBridge::new(Config::default(), &root);
	match op {
		Action::Install | Action::Reinstall | Action::Update => {
			let exe = env::current_exe().map_err(|e| e.to_string())?;
			let parent = exe.parent().ok_or("The app location is unavailable.")?;
			let helper = if parent.ends_with("Contents/MacOS") {
				parent
					.parent()
					.ok_or("The app bundle is unavailable.")?
					.join("Helpers/decodex-pro-bridge")
			} else {
				parent.join("decodex-pro-bridge")
			};
			if !helper.is_file() {
				return Err("This build does not include the research helper.".into());
			}
			install::install(&root, &registration, &helper)?;
			if !matches!(op, Action::Install) {
				if tools(PluginAction::Refresh)?.is_some_and(|p| p.enabled) {
					tools(if matches!(op, Action::Reinstall) {
						PluginAction::Reinstall
					} else {
						PluginAction::Update
					})?;
				}
				if root.join("extension.sock").exists() {
					runtime.block_on(bridge()?.reload_extension())?;
				}
			}
		},
		Action::EnableTools => {
			tools(PluginAction::Install)?;
		},
		Action::Connect => {
			runtime.block_on(bridge()?.connect())?;
		},
		Action::Disconnect => {
			runtime.block_on(bridge()?.disconnect())?;
		},
		Action::Remove => {
			runtime.block_on(bridge()?.remove_extension())?;
			install::removal_ready(&root)?;
			if tools(PluginAction::Refresh)?.is_some() {
				tools(PluginAction::Remove)?;
			}
			install::uninstall(&root, &registration)?;
			return Ok(Status::default());
		},
		Action::Extension | Action::Folder => {
			let mut command = Command::new("/usr/bin/open");
			if matches!(op, Action::Extension) {
				command.args([
					"-a",
					"Google Chrome",
					"chrome://extensions/?id=appokabijkobnaennkffkjldbikangai",
				]);
			} else {
				command.arg(root.join("extension"));
			}
			if !command.status().is_ok_and(|s| s.success()) {
				return Err("Could not open the Chrome extension setup.".into());
			}
		},
		Action::Inspect => {},
	}
	let version = install::inspect(&root, &registration)?.map(|i| i.version);
	let connected = runtime.block_on(bridge()?.check())?.map(|c| c.state);
	let tools = tools(PluginAction::Refresh).ok().map(|p| p.is_some_and(|plugin| plugin.enabled));
	Ok(Status { version, connected, tools })
}
