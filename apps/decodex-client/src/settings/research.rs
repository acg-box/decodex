//! Manage the optional Chrome helper and native plugin. Setup never sends a prompt.
use std::{env, path::PathBuf, process::Command};

use nsh_core::prelude::{
	self, AnyElement, FluentBuilder as _, IntoElement as _, ParentElement as _, Styled as _,
};
use tokio::runtime::Handle;

use crate::{
	motion,
	settings::{
		self, Request,
		components::{self, CHECKING, Checks},
	},
};
use decodex_components::{ComponentStore, NativePlugins, PluginAction, PluginComponent};
use decodex_pro_bridge::{
	Config,
	ConnectionState::{self},
	ProBridge, install,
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
	fn description(&self) -> (String, &'static str) {
		let Some(version) = self.version.as_deref() else {
			return (
				"Not installed".into(),
				"Setup installs a local helper and Chrome extension files. Research uses your ChatGPT Pro subscription.",
			);
		};
		let version = components::version(version);
		let (status, help) = match self.connected {
			// A closed setup tab also leaves the connection unconfirmed.
			None => (
				"Connection unconfirmed",
				"If the extension is missing, turn on Developer mode in Chrome Extensions, choose Load unpacked and select the extension folder. Then choose Connect.",
			),
			Some(ConnectionState::SignInRequired) => (
				"Sign-in required",
				"Sign in to ChatGPT in the research tab, then refresh the component status.",
			),
			Some(ConnectionState::VerificationRequired) => (
				"Verification required",
				"Complete verification in the research tab, then refresh the component status.",
			),
			Some(ConnectionState::AttentionRequired) => (
				"Check the research tab",
				"Open ChatGPT to finish setup, then refresh the component status.",
			),
			Some(ConnectionState::Connected) => match self.tools {
				Some(true) =>
					return (
						version,
						"Agent tools are enabled. Decodex checks the model for each answer.",
					),
				Some(false) => (
					"Agent tools disabled",
					"Chrome is connected. Enable the research tools for your Agents.",
				),
				None => (
					"Tool status unknown",
					"Chrome is connected. Refresh the component status to check the research tools.",
				),
			},
		};

		(format!("{version} ({status})"), help)
	}
}

pub(super) fn panel(checks: &mut Checks) -> AnyElement {
	let expanded = prelude::signal(false);
	let request = Request::new();
	let run = move |op| {
		let progress = match op {
			Action::Inspect => CHECKING,
			Action::Connect => "Opening ChatGPT…",
			Action::Remove => "Uninstalling research tools and keeping results…",
			_ => "Preparing research tools…",
		};

		request.run(progress, settings::worker(move || apply(op)));
	};
	let status = checks.register(request, || true, move || run(Action::Inspect));

	run(Action::Inspect);

	let detail = move || {
		request.data.with(|result| match result {
			None => String::new(),
			Some(state) => state.description().0,
		})
	};
	let entry = prelude::computed(move || {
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
	let heading =
		components::header("Decodex Pro Research", detail, Some(status), expanded, move || {
			entry.get().map(|(label, op)| {
				settings::action(label, move || run(op)).disabled(move || request.active())
			})
		});

	prelude::view()
		.child(heading)
		.child(motion::disclosure(prelude::computed(move || expanded.get()), None, move || {
			prelude::view().pl(prelude::px(18.)).pb(prelude::px(6.)).child(prelude::dynamic(
				move || {
					let Some(state) = request.data.get() else { return prelude::view() };
					let busy = request.active();
					let trigger = move |label, operation| {
						settings::action(label, move || run(operation)).disabled(busy)
					};
					let mut body = prelude::view()
						.child(settings::note(state.description().1).py(prelude::px(6.)));

					if state.version.is_some() {
						body = body
							.child(
								settings::actions()
									.py(prelude::px(6.))
									.child(trigger("Chrome extension", Action::Extension))
									.child(trigger("Show folder", Action::Folder))
									.when(state.connected.is_some(), |v| {
										v.child(trigger("Close setup", Action::Disconnect))
									})
									.when(state.tools == Some(false), |v| {
										v.child(trigger("Enable Agent tools", Action::EnableTools))
									}),
							)
							.child(settings::row(
								"Installation",
								"Uninstall keeps your research results.",
								settings::actions()
									.child(trigger("Update", Action::Update))
									.child(trigger("Reinstall", Action::Reinstall))
									.child(trigger("Uninstall", Action::Remove)),
							));
					}

					body
				},
			))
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
	let runtime = Handle::current();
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

#[test]
fn the_heading_distinguishes_setup_requirements_from_an_unconfirmed_connection() {
	let mut status = Status { version: Some("v1".into()), ..Default::default() };

	for (connected, label) in [
		(None, "Connection unconfirmed"),
		(Some(ConnectionState::SignInRequired), "Sign-in required"),
		(Some(ConnectionState::VerificationRequired), "Verification required"),
		(Some(ConnectionState::AttentionRequired), "Check the research tab"),
		(Some(ConnectionState::Connected), "Tool status unknown"),
	] {
		status.connected = connected;

		assert_eq!(status.description().0, format!("v1 ({label})"));
	}

	status.tools = Some(false);

	assert_eq!(status.description().0, "v1 (Agent tools disabled)");

	status.tools = Some(true);

	assert_eq!(status.description().0, "v1");
}
