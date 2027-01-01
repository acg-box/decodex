//! Explicit maintenance requests use the same pinned component store as startup.
use std::{env, path::PathBuf};

use nsh_base::ButtonElement;
use nsh_core::{
	AccessibilityValue,
	prelude::{
		AnyElement, ComponentBuilder as _, Element as _, FluentBuilder as _, FontWeight,
		IntoElement, Memo, ParentElement as _, Signal, Stored, Styled as _, View, view,
	},
};
#[cfg(test)]
use nsh_core::{
	ApproxTextEngine, Core, MountItem,
	element::Root,
	prelude::{self, Accessible as _, Component, EventKind, EventPayload, NoEvent, Scope},
};

use crate::{
	motion,
	settings::{self, Client, Request, Tab, memory, research},
};
use decodex_components::{ComponentStore, NativePlugins, PluginAction, RuntimeLock};

pub(super) const CHECKING: &str = "Checking status…";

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

/// The same read-only callback serves the page and the expanded component.
#[derive(Clone, Copy)]
pub(super) struct Status {
	busy: Signal<Option<&'static str>>,
	error: Signal<Option<String>>,
	reveal: Signal<f32>,
	inspect: Stored<Box<dyn Fn()>>,
	available: Memo<bool>,
	individual: Signal<bool>,
}
impl Status {
	fn refresh(self) {
		if self.available.get_untracked() && self.busy.get_untracked().is_none() {
			self.inspect.with(|inspect| inspect());
		}
	}
}

#[derive(Default)]
pub(super) struct Checks(Vec<Status>);
impl Checks {
	pub(super) fn register<T>(
		&mut self,
		request: Request<T>,
		available: impl Fn() -> bool + 'static,
		inspect: impl Fn() + 'static,
	) -> Status {
		let reveal = motion::extent(
			move || {
				if request.data.with(Option::is_some) || request.error.with(Option::is_some) {
					1.
				} else {
					0.
				}
			},
			160.,
		);
		let individual = nsh_core::prelude::signal(false);

		nsh_core::prelude::effect(move || {
			if request.busy.get() != Some(CHECKING) {
				individual.set(false);
			}
		});

		let status = Status {
			individual,
			busy: request.busy,
			error: request.error,
			reveal,
			inspect: nsh_core::prelude::stored(Box::new(inspect)),
			available: nsh_core::prelude::computed(available),
		};

		self.0.push(status);

		status
	}

	fn title(self) -> AnyElement {
		let label = super::page_title(Tab::Components);

		if self.0.is_empty() {
			return label.into_element();
		}

		let checks = nsh_core::prelude::stored(self.0);
		let pending = nsh_core::prelude::computed(move || {
			checks.with(|rows| {
				rows.iter()
					.any(|check| check.busy.get() == Some(CHECKING) && !check.individual.get())
			})
		});
		let refresh = settings::page_refresh("Refresh component status", pending, move || {
			checks.with(|rows| {
				for check in rows {
					check.refresh();
				}
			});
		});

		view()
			.w_full()
			.flex_row()
			.items_center()
			.justify_between()
			.child(label)
			.child(refresh)
			.into_element()
	}
}

#[cfg(test)]
struct InstalledFixture;
#[cfg(test)]
impl Component for InstalledFixture {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		let version = RuntimeLock::embedded().expect("pinned Codex").version;

		header(
			Package::Codex.title(),
			move || self::version(&version),
			None,
			nsh_core::prelude::signal(false),
			|| None,
		)
	}
}

#[cfg(test)]
struct ComponentsFixture;
#[cfg(test)]
impl Component for ComponentsFixture {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		let mut checks = Checks::default();
		let request = Request::new();

		request.data.set(Some("v1.0.0"));

		let status = checks.register(request, || true, move || request.busy.set(Some(CHECKING)));
		let editing = Request::<()>::new();

		checks.register(editing, || false, || panic!("must not interrupt editing"));

		let installing = Request::<()>::new();

		installing.busy.set(Some("Installing…"));
		checks.register(installing, || true, || panic!("must not interrupt installation"));

		let expanded = nsh_core::prelude::signal(false);

		settings::column()
			.child(checks.title())
			.child(header(
				"RAGFlow",
				move || request.data.get().unwrap_or_default().into(),
				Some(status),
				expanded,
				|| None,
			))
			.child(view().label("Next row").size(nsh_core::prelude::px(10.)))
	}
}

pub(super) fn version(value: &str) -> String {
	format!("v{}", value.strip_prefix('v').unwrap_or(value))
}

pub(super) fn panel(client: Client) -> View {
	let mut checks = Checks::default();
	let mut rows = Vec::new();

	for package in [Package::Codex, Package::Egm, Package::Archify] {
		if settings::isolated() {
			let version = if matches!(package, Package::Codex) {
				RuntimeLock::embedded().ok().map(|lock| format!("Requires {}", lock.version))
			} else {
				None
			};

			rows.push(connected(package.title(), version, package.details().0));
		} else {
			rows.push(required(package, &mut checks));
		}
	}

	if settings::isolated() {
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
		rows.push(research::panel(&mut checks));
		rows.push(memory::panel(client, &mut checks));
	}

	settings::column().child(checks.title()).child(super::card(super::divided(rows)))
}

pub(super) fn header(
	title: &'static str,
	detail: impl Fn() -> String + 'static,
	status: Option<Status>,
	expanded: Signal<bool>,
	control: impl Fn() -> Option<ButtonElement> + 'static,
) -> View {
	// Keep the disclosure button mounted when a check completes during a click.
	let detail = nsh_core::prelude::computed(detail);
	let value = move || {
		let detail = detail.get();
		let text = match status {
			Some(s) if let Some(message) = s.error.get() => message,
			Some(s) if let Some(message) = s.busy.get() =>
				if detail.is_empty() {
					message.to_string()
				} else {
					format!("{detail}. {message}")
				},
			_ => detail,
		};

		Some(AccessibilityValue { text: Some(text.into()), ..Default::default() })
	};
	let opacity = move || status.map_or(1., |s| s.reveal.get());
	let arrow = view()
		.transition_transform()
		.duration(|| if super::reduced_motion() { 0. } else { 160_f32 })
		.rotate(move || nsh_core::prelude::deg(if expanded.get() { 90. } else { 0. }))
		.child(crate::icon("chevron-right", 11., super::muted));
	let heading = nsh_base::button()
		.accessibility_label(title)
		.accessibility_value(value)
		.expanded(move || expanded.get())
		.cursor_pointer()
		.flex_1()
		.min_w(nsh_core::prelude::px(160.))
		.min_h(nsh_core::prelude::px(32.))
		.flex_row()
		.items_center()
		.gap(nsh_core::prelude::px(7.))
		.rounded(nsh_core::prelude::px(5.))
		.hover(|s| s.bg(nsh_core::prelude::rgba(super::tint())))
		.focus_visible(crate::overlay::focus_choice)
		.on_press(move || expanded.update(|v| *v = !*v))
		.child(arrow)
		.child(
			view()
				.flex_row()
				.items_center()
				.flex_wrap()
				.flex_1()
				.min_w_0()
				.gap_x(nsh_core::prelude::px(8.))
				.child(super::body(title).font_weight(FontWeight::MEDIUM))
				.child(nsh_core::prelude::dynamic(move || {
					let label = detail.get();

					(!label.is_empty()).then(|| {
						settings::note(label)
							.translate_y(nsh_core::prelude::px(0.5))
							.selectable(true)
							.opacity(opacity)
					})
				})),
		);
	let refresh = status.map(|state| {
		nsh_core::prelude::when(
			move || {
				(expanded.get() || state.error.with(Option::is_some) || state.individual.get())
					&& state.available.get()
			},
			move || {
				settings::refresh_button(
					format!("Refresh {title} status"),
					move || state.individual.get(),
					move || {
						state.refresh();
						state.individual.set(state.busy.get_untracked() == Some(CHECKING));
					},
				)
				.disabled(move || state.busy.get().is_some())
			},
		)
	});

	view()
		.w_full()
		.child(
			settings::actions()
				.min_h(nsh_core::prelude::px(44.))
				.py(nsh_core::prelude::px(6.))
				.justify_between()
				.child(heading)
				.children(refresh)
				.child(nsh_core::prelude::dynamic(move || {
					control().map(|button| view().opacity(opacity).child(button))
				})),
		)
		.child(nsh_core::prelude::dynamic(move || {
			let state = status?;

			if let Some(message) = state.error.get() {
				return Some(
					settings::note(message)
						.selectable(true)
						.pl(nsh_core::prelude::px(18.))
						.pb(nsh_core::prelude::px(8.))
						.text_color(|| nsh_core::prelude::rgb(super::palette().error)),
				);
			}

			state.busy.get().filter(|&s| s != CHECKING).map(|s| {
				settings::note(s).pl(nsh_core::prelude::px(18.)).pb(nsh_core::prelude::px(8.))
			})
		}))
}

// A connection profile can inspect this build, but does not manage the local component store.
fn connected(title: &'static str, version: Option<String>, help: &'static str) -> AnyElement {
	let expanded = nsh_core::prelude::signal(false);
	let status = version.unwrap_or_default();

	view()
		.child(header(title, move || status.clone(), None, expanded, || None))
		.child(motion::disclosure(
			nsh_core::prelude::computed(move || expanded.get()),
			None,
			move || {
				view()
					.pl(nsh_core::prelude::px(18.))
					.pb(nsh_core::prelude::px(8.))
					.gap(nsh_core::prelude::px(4.))
					.child(settings::note(help))
					.child(settings::note(
						"Use the default profile to check or manage local components.",
					))
			},
		))
		.into_element()
}

fn required(package: Package, checks: &mut Checks) -> AnyElement {
	let expanded = nsh_core::prelude::signal(false);
	let request = Request::new();
	let run = move |operation| {
		let message = match operation {
			Operation::Check => CHECKING,
			Operation::Install => "Installing…",
			Operation::Update => "Updating…",
			Operation::Reinstall => "Reinstalling…",
		};

		request.run(message, settings::worker(move || apply(package, operation)));
	};
	let status = checks.register(request, || true, move || run(Operation::Check));

	run(Operation::Check);

	let detail = move || {
		request.data.with(|data| match data {
			Some(Some(value)) => version(value),
			Some(None) => "Not installed".into(),
			None => String::new(),
		})
	};
	let missing =
		nsh_core::prelude::computed(move || request.data.with(|s| matches!(s, Some(None))));
	let heading = header(package.title(), detail, Some(status), expanded, move || {
		missing.get().then(|| {
			settings::action("Install", move || run(Operation::Install))
				.disabled(move || request.active())
		})
	});
	let (help, publisher, link) = package.details();

	view()
		.child(heading)
		.child(motion::disclosure(
			nsh_core::prelude::computed(move || expanded.get()),
			None,
			move || {
				view()
					.pl(nsh_core::prelude::px(18.))
					.pb(nsh_core::prelude::px(6.))
					.child(settings::row(
						format!("Source: {publisher}"),
						help,
						settings::action("View source", move || {
							drop(nsh_core::prelude::open_url(link));
						}),
					))
					.child(nsh_core::prelude::dynamic(move || {
						let installed = request.data.with(|value| matches!(value, Some(Some(_))));
						let busy = request.active();
						let mut details = view();

						if (installed || request.error.get().is_some())
							&& !matches!(package, Package::Archify)
						{
							details = details.child(settings::row(
								"Installation",
								"",
								settings::actions()
									.when(matches!(package, Package::Egm) && installed, |v| {
										v.child(
											settings::action("Update", move || {
												run(Operation::Update)
											})
											.disabled(busy),
										)
									})
									.child(
										settings::action("Reinstall", move || {
											run(Operation::Reinstall)
										})
										.disabled(busy),
									),
							));
						}

						details
					}))
			},
		))
		.into_element()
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

			Ok(plugin
				.apply(&decodex_components::egm_component(), action)?
				.filter(|p| p.enabled)
				.map(|p| p.version))
		},
		Package::Archify => {
			let home = PathBuf::from(
				env::var_os("HOME").filter(|v| !v.is_empty()).ok_or("Home is unavailable.")?,
			)
			.join(".codex");

			if matches!(operation, Operation::Check) {
				Ok(decodex_components::archify_installation(&home))
			} else {
				decodex_components::install_archify(&home).map(Some)
			}
		},
	}
}

#[test]
fn collapsed_component_exposes_its_visible_version_to_macos() {
	let mut core = Core::new(
		ApproxTextEngine,
		prelude::size(nsh_core::prelude::px(400.), nsh_core::prelude::px(100.)),
	);

	core.mount_root(&Root::new::<InstalledFixture>(|| ()));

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

#[test]
fn refresh_keeps_versions_visible_and_skips_components_in_use() {
	let mut core = Core::new(
		ApproxTextEngine,
		prelude::size(nsh_core::prelude::px(400.), nsh_core::prelude::px(200.)),
	);

	core.mount_root(&Root::new::<ComponentsFixture>(|| ()));

	let initial = core.commit().expect("component list");
	let find = |label: &str| {
		initial.items.iter().find_map(|item| match item {
			MountItem::ViewProps { id, props }
				if props.accessibility.label.as_deref() == Some(label) =>
				Some(*id),
			_ => None,
		})
	};

	assert!(find("Refresh RAGFlow status").is_none());

	let button = find("Refresh component status").expect("one page action");
	let next = find("Next row").unwrap();
	let heading = find("RAGFlow").unwrap();

	assert!(core.component_event(button, EventKind::Press, &EventPayload::None));

	let pending = core.commit().expect("refresh started");

	assert!(
		pending.items.iter().any(|item| match item {
			MountItem::ViewProps { id, props } if *id == heading =>
				props.accessibility.value.as_ref().and_then(|v| v.text.as_deref())
					== Some("v1.0.0. Checking status…"),
			_ => false,
		}),
		"the mounted disclosure must retain the last version"
	);
	assert!(core.component_event(heading, EventKind::Press, &EventPayload::None));

	for item in &pending.items {
		match item {
			MountItem::Text { text, .. } =>
				assert!(!matches!(text.text.as_ref(), "Check status" | CHECKING | "Not checked")),
			MountItem::Frame { id, .. } =>
				assert_ne!(*id, next, "checking must not move the next row"),
			_ => {},
		}
	}
}
