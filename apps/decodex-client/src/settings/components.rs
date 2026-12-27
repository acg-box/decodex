//! Explicit maintenance requests use the same pinned component store as startup.
use std::{env, path::PathBuf};

use decodex_components::{
	ComponentStore, NativePlugins, PluginAction, RuntimeLock, archify_installation, egm_component,
	install_archify,
};
use nsh_core::{
	AccessibilityValue,
	prelude::{
		AnyElement, ComponentBuilder, Element, FluentBuilder, IntoElement, ParentElement, Signal,
		Styled, View, dynamic, open_url, px, rgba, signal, view,
	},
};

use super::{
	Client, Request, action, actions, column, isolated, memory, note, research, row, worker,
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
				"Decodex verifies the OpenAI signature and updates Codex with the app.",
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
	let mut rows = Vec::new();
	for package in [Package::Codex, Package::Egm, Package::Archify] {
		if isolated() {
			let version = if matches!(package, Package::Codex) {
				RuntimeLock::embedded().ok().map(|lock| format!("Requires {}", lock.version))
			} else {
				None
			};
			rows.push(connected(package.title(), version, package.details().0));
		} else {
			rows.push(required(package));
		}
	}
	if isolated() {
		rows.push(connected(
			"Decodex Pro Research",
			None,
			"The optional Chrome helper connects research tools to your ChatGPT Pro account.",
		));
		rows.push(connected(
			"RAGFlow",
			None,
			"Optional Assistant Memory runs on this Mac and requires Docker Compose.",
		));
	} else {
		rows.push(research::panel());
		rows.push(memory::panel(client));
	}
	column().child(super::card(super::divided(rows)))
}

// A connection profile can inspect this build, but does not manage the local component store.
fn connected(title: &'static str, version: Option<String>, help: &'static str) -> AnyElement {
	let expanded = signal(false);
	let status = version.unwrap_or_else(|| "Not checked".to_owned());
	view()
		.child(header(title, status, false, expanded, view()))
		.child(crate::motion::disclosure(
			nsh_core::prelude::computed(move || expanded.get()),
			None,
			move || {
				view()
					.pl(px(18.))
					.pb(px(8.))
					.gap(px(4.))
					.child(note(help))
					.child(note("Use the default profile to check or manage local components."))
			},
		))
		.into_element()
}

pub(super) fn header(
	title: &'static str,
	detail: String,
	installed: bool,
	expanded: Signal<bool>,
	control: impl IntoElement,
) -> View {
	let detail = if detail.is_empty() { "Not checked".into() } else { detail };
	actions()
		.py(px(8.))
		.justify_between()
		.child(
			nsh_base::button()
				.accessibility_label(title)
				.accessibility_value(Some(AccessibilityValue {
					text: Some(detail.clone().into()),
					..Default::default()
				}))
				.expanded(move || expanded.get())
				.cursor_pointer()
				.flex_1()
				.min_w(px(160.))
				.flex_row()
				.items_center()
				.gap(px(7.))
				.rounded(px(5.))
				.py(px(0.))
				.hover(|s| s.bg(rgba(super::tint())))
				.focus_visible(|s| s.bg(rgba(0xe49a7030)))
				.on_press(move || expanded.update(|v| *v = !*v))
				.child(
					view()
						.transition_transform()
						.duration(|| if super::reduced_motion() { 0. } else { 160_f32 })
						.rotate(move || {
							nsh_core::prelude::deg(if expanded.get() { 90. } else { 0. })
						})
						.child(crate::icon("chevron-right", 11., super::muted)),
				)
				.child(
					view()
						.flex_1()
						.min_w(px(0.))
						.gap(px(1.5))
						.child(
							view()
								.flex_row()
								.items_center()
								.gap(px(6.))
								.child(super::body(title))
								.child(view().size(px(6.)).rounded(px(3.)).bg(
									nsh_core::prelude::rgb(if installed {
										0x71ad86
									} else {
										super::muted()
									}),
								)),
						)
						.child(note(detail).selectable(true)),
				),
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
			.child(header(package.title(), status, installed, expanded, entry.disabled(busy)))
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

#[test]
fn collapsed_component_exposes_its_visible_version_to_macos() {
	use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};

	struct Installed;
	impl Component for Installed {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let version = RuntimeLock::embedded().expect("pinned Codex").version;
			header(
				Package::Codex.title(),
				format!("Version {version}"),
				true,
				signal(false),
				view(),
			)
		}
	}

	let mut core = Core::new(ApproxTextEngine, size(px(400.), px(100.)));
	core.mount_root(&Root::new::<Installed>(|| ()));
	let batch = core.commit().expect("component header");
	let value = batch.items.iter().find_map(|item| match item {
		MountItem::ViewProps { props, .. }
			if props.accessibility.label.as_deref() == Some(Package::Codex.title()) =>
			props.accessibility.value.as_ref()?.text.as_deref(),
		_ => None,
	});
	let value = value.expect("the component button must expose its version");
	assert!(
		batch
			.items
			.iter()
			.any(|item| { matches!(item, MountItem::Text { text, .. } if text.text == value) })
	);
}
