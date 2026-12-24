//! Manage the optional Chrome helper and native plugin. Setup never sends a prompt.
use std::{env, path::PathBuf, process::Command};

use decodex_components::{ComponentStore, NativePlugins, PluginAction, PluginComponent};
use decodex_pro_bridge::{Config, ConnectionState, ProBridge, install};
use nsh_core::prelude::{
	AnyElement, FluentBuilder, ParentElement, Styled, dynamic, px, signal, view,
};

use super::{Request, action, actions, components::header, note, row, worker};

#[derive(Clone, Copy)]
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

pub(super) fn panel() -> AnyElement {
	let expanded = signal(false);
	let request = Request::new();
	let run = move |op| {
		let progress = match op {
			Action::Inspect => "Checking research tools…",
			Action::Connect => "Opening ChatGPT…",
			Action::Remove => "Uninstalling research tools and keeping results…",
			_ => "Preparing research tools…",
		};
		request.run(progress, worker(move || apply(op)));
	};
	run(Action::Inspect);
	dynamic(move || {
		let busy = request.active();
		let result = request.data.get();
		let checked = result.is_some();
		let state = result.unwrap_or_default();
		let installed = state.version.is_some();
		let trigger = move |label, operation| action(label, move || run(operation)).disabled(busy);
		let entry = match (checked, installed, state.connected.is_some()) {
			(false, _, _) => trigger("Check status", Action::Inspect),
			(true, false, _) => trigger("Install", Action::Install),
			(true, true, false) => trigger("Connect", Action::Connect),
			(true, true, true) => trigger("Open ChatGPT", Action::Connect),
		};
		let status = state.version.as_ref().map_or_else(
			|| if checked { "Not installed".into() } else { String::new() },
			|s| format!("Version {s}"),
		);
		let mut body = view()
			.child(header("Decodex Pro Research", status, installed, expanded, entry))
			.child(request.feedback());
		if !expanded.get() {
			return body;
		}
		body = body.child(note(state.help()).py(px(6.)));
		if installed {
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
						})
						.child(trigger("Check status", Action::Inspect)),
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
	})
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
