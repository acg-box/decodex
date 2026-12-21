//! Explicit maintenance requests use the same pinned component store as startup.
use std::{env, path::PathBuf};

use decodex_components::{
	ComponentStore, NativePlugins, PluginAction, RuntimeLock, archify_installation, egm_component,
	install_archify,
};
use nsh_core::prelude::{
	AnyElement, ComponentBuilder, FluentBuilder, IntoElement, ParentElement, Signal, Styled, View,
	dynamic, open_url, px, rgba, signal, view,
};

use super::{
	Client, Request, action, actions, column, group, isolated, memory, note, research, row, worker,
};

#[derive(Clone, Copy)]
enum Package {
	Codex,
	Egm,
	Archify,
}

impl Package {
	fn title(self) -> &'static str {
		match self {
			Self::Codex => "Codex App Server",
			Self::Egm => "Elephant–Goldfish (EGM)",
			Self::Archify => "Archify",
		}
	}

	fn details(self) -> (&'static str, &'static str, &'static str) {
		match self {
			Self::Codex => (
				"Decodex verifies the runtime and protocol for this build.",
				"OpenAI",
				"https://github.com/openai/codex",
			),
			Self::Egm => (
				"Use a new conversation after updating EGM to load its design and review skills.",
				"Google",
				"https://github.com/google/elephant-goldfish-model",
			),
			Self::Archify => (
				"Decodex selects the Archify version for this build.",
				"tt-a1i",
				"https://github.com/tt-a1i/archify",
			),
		}
	}
}

#[derive(Clone, Copy)]
enum Operation {
	Check,
	Install,
	Update,
	Reinstall,
}

pub(super) fn panel(client: Client) -> View {
	if isolated() {
		return column().child(group("Components", note("This profile only connects to a running service. Use the default profile to manage local components.").py(px(10.))));
	}
	column()
		.child(group(
			"Required components",
			super::divided(
				[Package::Codex, Package::Egm, Package::Archify]
					.map(|package| required(package).into_element())
					.into(),
			),
		))
		.child(group(
			"Optional components",
			super::divided(vec![
				research::panel().into_element(),
				memory::panel(client).into_element(),
			]),
		))
}

pub(super) fn header(
	title: &'static str,
	detail: String,
	expanded: Signal<bool>,
	control: impl IntoElement,
) -> View {
	let open = expanded.get();
	actions()
		.py(px(8.))
		.justify_between()
		.child(
			nsh_base::button()
				.accessibility_label(title)
				.expanded(open)
				.cursor_pointer()
				.flex_1()
				.min_w(px(160.))
				.flex_row()
				.items_center()
				.gap(px(7.))
				.rounded(px(5.))
				.py(px(2.))
				.hover(|s| s.bg(rgba(super::tint())))
				.focus_visible(|s| s.bg(rgba(0xe49a7030)))
				.on_press(move || expanded.update(|v| *v = !*v))
				.child(crate::icon(
					if open { "chevron-down" } else { "forward" },
					11.,
					super::muted(),
				))
				.child(super::label(title, detail)),
		)
		.child(control)
}

fn required(package: Package) -> AnyElement {
	let expanded = signal(false);
	let request = Request::new();
	let run = move |operation| {
		let message = match operation {
			Operation::Check => "Checking status…",
			Operation::Install => "Installing…",
			Operation::Update => "Updating…",
			Operation::Reinstall => "Reinstalling…",
		};
		request.run(message, worker(move || apply(package, operation)));
	};
	run(Operation::Check);
	dynamic(move || {
		let busy = request.active();
		let data = request.data.get();
		let installed = data.as_ref().is_some_and(Option::is_some);
		let status = match data {
			Some(Some(version)) => format!("Version {version}"),
			Some(None) => "Not installed".into(),
			None => String::new(),
		};
		let entry = if matches!(request.data.get(), Some(None)) {
			action("Install", move || run(Operation::Install))
		} else {
			action("Check status", move || run(Operation::Check))
		};
		let (help, publisher, link) = package.details();
		let mut v = view()
			.child(header(package.title(), status, expanded, entry.disabled(busy)))
			.child(request.feedback());
		if expanded.get() {
			v = v.child(row(
				format!("Source: {publisher}"),
				help,
				action("View source", move || {
					drop(open_url(link));
				}),
			));
			if (installed || request.error.get().is_some()) && !matches!(package, Package::Archify)
			{
				v = v.child(row(
					"Installation",
					"",
					actions()
						.when(matches!(package, Package::Egm) && installed, |v| {
							v.child(action("Update", move || run(Operation::Update)).disabled(busy))
						})
						.child(
							action("Reinstall", move || run(Operation::Reinstall)).disabled(busy),
						),
				));
			}
		}
		v
	})
}

fn apply(package: Package, operation: Operation) -> Result<Option<String>, String> {
	match package {
		Package::Codex => {
			let store = ComponentStore::for_user()?;
			let lock = RuntimeLock::embedded()?;
			let installed = match operation {
				Operation::Check => store.installed(&lock)?.is_some(),
				Operation::Install => {
					store.ensure(&lock, |_| {})?;
					true
				},
				Operation::Reinstall => {
					store.reinstall(&lock, |_| {})?;
					true
				},
				Operation::Update =>
					return Err("Update Decodex to change the Codex version.".into()),
			};
			Ok(installed.then_some(lock.version))
		},
		Package::Egm => {
			let plugin = NativePlugins::for_user()?;
			let action = match operation {
				Operation::Check => PluginAction::Refresh,
				Operation::Install | Operation::Reinstall => PluginAction::Reinstall,
				Operation::Update => PluginAction::Update,
			};
			Ok(plugin.apply(&egm_component(), action)?.filter(|p| p.enabled).map(|p| p.version))
		},
		Package::Archify => {
			let home = PathBuf::from(
				env::var_os("HOME").filter(|v| !v.is_empty()).ok_or("Home is unavailable.")?,
			)
			.join(".codex");
			if matches!(operation, Operation::Check) {
				Ok(archify_installation(&home))
			} else {
				install_archify(&home).map(Some)
			}
		},
	}
}
