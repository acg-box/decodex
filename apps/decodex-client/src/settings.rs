//! Desktop settings. The Mac owns presentation preferences, Codex owns execution defaults,
//! and the service confirms Assistant and Guardian changes through its snapshot.
mod agents;
mod appearance;
mod cursor;
mod shortcuts;

pub(crate) use appearance::{
	accent, accent_fill, canvas, code_font_family, code_font_size, font_family, ink, muted,
	reduced_motion,
};
pub(crate) use cursor::composer_input;
pub(crate) use shortcuts::{shortcut, shortcut_label};
mod components;
mod connections;
mod general;
mod memory;
mod research;
mod updates;
mod visibility;

use std::future::Future;

use decodex_protocol::PermissionMode;
use nsh_base::{ButtonElement, button, switch};
use nsh_core::prelude::{
	AccessibilityRole, AccessibilityState, Accessible, AnyElement, ComponentBuilder, Element,
	FluentBuilder, FontWeight, Interactive, IntoElement, Owner, ParentElement, PressEvent, Signal,
	SignalEquals, Styled, Text, View, batch, dynamic, element_ref, global, next_frame, on_key, px,
	rgb, rgba, scroll, signal, signal_with, spawn, text, untracked, view,
};
use objc2_foundation::{NSString, NSUserDefaults};

use crate::Client;

#[derive(Clone, Copy, Default, PartialEq)]
enum Tab {
	#[default]
	General,
	Agents,
	Appearance,
	Accounts,
	Components,
	Connections,
}

impl Tab {
	const ALL: [Self; 6] = [
		Self::General,
		Self::Agents,
		Self::Appearance,
		Self::Accounts,
		Self::Components,
		Self::Connections,
	];

	fn name(self) -> &'static str {
		match self {
			Self::General => "General",
			Self::Agents => "Agents",
			Self::Appearance => "Appearance",
			Self::Accounts => "Accounts",
			Self::Components => "Components",
			Self::Connections => "Connections",
		}
	}
}

#[derive(Clone, Default)]
struct HiddenMenuBar(bool);

const GLASS: [(&str, &str); 3] = [
	("Clear window glass", "DecodexGlassClear"),
	("Clear overlay glass", "DecodexPopoverGlassClear"),
	("Clear menu bar glass", "DecodexMenuBarGlassClear"),
];

#[derive(Clone, Copy, Default)]
struct ClearGlass([bool; GLASS.len()]);

pub(crate) fn clear_glass() -> bool {
	global::<ClearGlass>().get().0[0]
}

pub(crate) fn overlay_clear_glass() -> bool {
	global::<ClearGlass>().get().0[1]
}

pub(crate) fn menu_clear_glass() -> bool {
	global::<ClearGlass>().get().0[2]
}

pub(crate) fn open_general(client: Client) {
	global::<Tab>().set(Tab::General);
	client.section.set(crate::Section::Settings);
}

pub(crate) fn accounts_visible(client: Client) -> bool {
	match client.section.get() {
		crate::Section::Accounts => true,
		crate::Section::Settings => global::<Tab>().get() == Tab::Accounts,
		_ => false,
	}
}

pub(crate) fn open_components(client: Client) {
	global::<Tab>().set(Tab::Components);
	client.section.set(crate::Section::Settings);
}

pub(crate) fn open_connections(client: Client) {
	global::<Tab>().set(Tab::Connections);
	client.section.set(crate::Section::Settings);
}

pub(crate) fn open_assistant_speed(client: Client) {
	global::<Tab>().set(Tab::Agents);
	client.section.set(crate::Section::Settings);
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Material {
	#[default]
	LiquidGlass,
	Thin,
	ClassicGlass,
}

impl Material {
	fn saved(self) -> &'static str {
		match self {
			Self::LiquidGlass => "liquid-glass",
			Self::Thin => "thin",
			Self::ClassicGlass => "classic-glass",
		}
	}
}

#[derive(Clone, Copy, Default)]
struct Materials([Material; SURFACES.len()]);

const MENU_MATERIAL: &str = "decodex.operator.panelCardMaterial";

const SURFACES: [(&str, &str); 4] = [
	("Window material", "windowMaterial"),
	("Input bar material", "inputBarMaterial"),
	("Overlay material", "popoverMaterial"),
	("Menu bar card material", MENU_MATERIAL),
];

pub(crate) fn window_material() -> Material {
	global::<Materials>().get().0[0]
}
pub(crate) fn input_material() -> Material {
	global::<Materials>().get().0[1]
}
pub(crate) fn overlay_material() -> Material {
	global::<Materials>().get().0[2]
}

pub(crate) fn menu_material() -> Material {
	global::<Materials>().get().0[3]
}

pub(crate) fn restore() {
	global::<Materials>().set(Materials(SURFACES.map(|(_, key)| {
		match preference(key, None).as_deref() {
			Some("liquid-glass") => Material::LiquidGlass,
			_ if key == MENU_MATERIAL => Material::Thin,
			Some("thin") => Material::Thin,
			Some("classic-glass") => Material::ClassicGlass,
			_ => Material::LiquidGlass,
		}
	})));
	if !isolated() {
		let prefs = NSUserDefaults::standardUserDefaults();
		global::<ClearGlass>()
			.set(ClearGlass(GLASS.map(|(_, key)| prefs.boolForKey(&NSString::from_str(key)))));
	}
	global::<HiddenMenuBar>()
		.set(HiddenMenuBar(preference("DecodexMenuBarVisible", None).as_deref() == Some("hidden")));
	appearance::restore();
	general::apply_appearance();
	updates::start();
}

pub(crate) fn menu_bar_visible() -> bool {
	!global::<HiddenMenuBar>().get().0
}

pub(crate) fn preference(key: &str, value: Option<&str>) -> Option<String> {
	if isolated() {
		// An explicitly selected test profile must leave the installed app's preferences alone.
		thread_local! {
			static LOCAL: std::cell::RefCell<std::collections::HashMap<String,String>> = std::cell::RefCell::default();
		}
		return LOCAL.with_borrow_mut(|values| {
			if let Some(value) = value {
				values.insert(key.to_owned(), value.to_owned());
			}
			values.get(key).cloned()
		});
	}
	let store = NSUserDefaults::standardUserDefaults();
	let key = NSString::from_str(key);
	if let Some(value) = value {
		// SAFETY: NSString is a property-list object. NSUserDefaults copies it.
		unsafe { store.setObject_forKey(Some(&NSString::from_str(value)), &key) };
	}
	store.stringForKey(&key).map(|s| s.to_string())
}

pub(crate) fn permissions() -> PermissionMode {
	agents::defaults()
		.get("permissions")
		.and_then(|p| serde_json::from_value(p.clone()).ok())
		.unwrap_or_default()
}

pub(crate) fn panel(client: Client) -> impl IntoElement {
	let tab = global::<Tab>();
	let first = element_ref();
	if client.section.get_untracked() == crate::Section::Accounts {
		tab.set(Tab::Accounts);
	}
	let current = tab.get_untracked();
	on_key("escape", move |_| {
		if !shortcuts::cancel() && !client.search.get_untracked() && !crate::islands::dismiss() {
			client.section.set(crate::Section::Chat);
		}
	});
	spawn(async move {
		next_frame().await;
		first.focus();
	});
	view()
		.flex_1()
		.min_w(px(0.))
		.min_h(px(0.))
		.gap(px(8.))
		.child(
			view()
				.px(px(16.))
				.pt(px(14.))
				.gap(px(10.))
				.child(
					text("Settings")
						.font_weight(FontWeight::SEMIBOLD)
						.text_size(px(18.))
						.text_color(|| rgb(ink())),
				)
				.child(actions().role(AccessibilityRole::Group).label("Settings").children(
					Tab::ALL.map(|choice| {
						view()
							.role(AccessibilityRole::Button)
							.label(choice.name())
							.focusable(true)
							.when(choice == current, |v| v.element_ref(&first))
							.accessibility_state(move || AccessibilityState {
								selected: tab.get() == choice,
								..Default::default()
							})
							.cursor_pointer()
							.min_h(px(28.))
							.px(px(8.))
							.py(px(4.))
							.rounded(px(6.))
							.justify_center()
							.bg(move || {
								rgba(if tab.get() == choice { accent_fill(0x38) } else { tint() })
							})
							.hover(|s| s.bg(rgba(accent_fill(0x30))))
							.focus_visible(|s| s.bg(rgba(accent_fill(0x50))))
							.active(|s| s.opacity(0.7))
							.on_press(move |_: &PressEvent| {
								if tab.get_untracked() != choice {
									tab.set(choice);
									// Re-arm Accounts entry points if navigation started there.
									if client.section.get_untracked() == crate::Section::Accounts {
										client.section.set(crate::Section::Settings);
									}
								}
							})
							.child(body(choice.name()))
					}),
				)),
		)
		.child(dynamic(move || {
			let selected = tab.get();
			if selected == Tab::Accounts {
				return crate::accounts::panel(client.profile.get()).into_element();
			}
			let content = match selected {
				Tab::General => general::panel(client),
				Tab::Agents => agents::panel(client),
				Tab::Appearance => untracked(general::appearance),
				Tab::Components => components::panel(client),
				Tab::Connections => connections::panel(client),
				Tab::Accounts => unreachable!(),
			};
			scroll()
				.flex_1()
				.min_h(px(0.))
				.child(
					view()
						.w_full()
						.px(px(18.))
						.py(px(16.))
						.items_center()
						.child(content.w_full().max_w(px(620.))),
				)
				.into_element()
		}))
}

fn tint() -> u32 {
	if crate::dark() { 0xffffff14 } else { 0x2619300e }
}

fn column() -> View {
	view().w_full().min_w(px(0.)).gap(px(16.))
}

fn actions() -> View {
	view().flex_row().flex_wrap().items_center().gap(px(6.))
}

fn body(title: impl Into<String>) -> Text {
	text(title.into())
		.font_family(font_family)
		.text_size(px(12.5))
		.line_height(px(18.))
		.text_color(|| rgb(ink()))
}

fn note(detail: impl Into<String>) -> Text {
	text(detail.into())
		.font_family(font_family)
		.text_size(px(11.5))
		.line_height(px(16.5))
		.text_color(|| rgb(muted()))
}

fn group(title: impl Into<String>, content: impl IntoElement) -> View {
	view()
		.w_full()
		.min_w(px(0.))
		.gap(px(6.))
		.child(body(title).font_weight(FontWeight::MEDIUM).text_color(|| rgb(muted())).px(px(12.)))
		.child(
			view()
				.w_full()
				.min_w(px(0.))
				.px(px(12.))
				.rounded(px(8.))
				.border(px(0.5))
				.border_color(|| rgba(tint()))
				.bg(|| rgba(if crate::dark() { 0xffffff07 } else { 0x26193004 }))
				.child(content),
		)
}

fn divided(rows: Vec<AnyElement>) -> View {
	view().w_full().children(rows.into_iter().enumerate().map(|(i, item)| {
		view().when(i > 0, |row| row.border_t(px(0.5)).border_color(|| rgba(tint()))).child(item)
	}))
}

fn label(title: impl Into<String>, description: impl Into<String>) -> View {
	let description = description.into();
	view()
		.flex_1()
		.min_w(px(110.))
		.gap(px(2.))
		.child(body(title))
		.when(!description.is_empty(), |v| v.child(note(description)))
}

fn row(
	title: impl Into<String>,
	description: impl Into<String>,
	control: impl IntoElement,
) -> View {
	actions()
		.w_full()
		.min_h(px(40.))
		.py(px(7.))
		.justify_between()
		.child(label(title, description))
		.child(control)
}

fn choice_button(
	label: impl Into<String>,
	name: impl Into<String>,
	selected: bool,
	press: impl Fn() + 'static,
) -> ButtonElement {
	button()
		.accessibility_label(name.into())
		.selected(selected)
		.cursor_pointer()
		.min_h(px(28.))
		.px(px(9.))
		.py(px(4.))
		.rounded(px(6.))
		.justify_center()
		.bg(rgba(if selected { accent_fill(0x38) } else { tint() }))
		.hover(|s| s.bg(rgba(accent_fill(0x30))))
		.focus_visible(|s| s.bg(rgba(accent_fill(0x50))))
		.active(|s| s.opacity(0.7))
		.disabled_style(|s| s.opacity(0.48))
		.child(body(label).when(selected, |label| label.font_weight(FontWeight::MEDIUM)))
		.on_press(press)
}

fn action(title: &'static str, press: impl Fn() + 'static) -> ButtonElement {
	choice_button(title, title, false, press)
}

fn toggle(
	title: impl Into<String>,
	description: impl Into<String>,
	value: bool,
	enabled: bool,
	change: impl Fn(bool) + 'static,
) -> View {
	let title = title.into();
	row(
		title.clone(),
		description,
		switch()
			.accessibility_label(title)
			.checked(value)
			.disabled(!enabled)
			.cursor_pointer()
			.opacity(if enabled { 1. } else { 0.5 })
			.track_class("w-8 h-[19px] p-[2px] rounded-full bg-zinc-400 checked:bg-blue-500")
			.thumb_class(
				"w-[15px] h-[15px] rounded-full bg-white checked:translate-x-[13px] transition-transform",
			)
			.focus_visible(|s| s.bg(rgba(accent_fill(0x50))))
			.on_change(move |v: &bool| change(*v)),
	)
}

/// Bind work to the page rather than its individual button. The button is replaced
/// by progress feedback before the request finishes.
struct Request<T: 'static> {
	owner: Owner,
	data: Signal<Option<T>>,
	busy: Signal<Option<&'static str>>,
	error: Signal<Option<String>>,
}

impl<T> Copy for Request<T> {}
impl<T> Clone for Request<T> {
	fn clone(&self) -> Self {
		*self
	}
}

impl<T> Request<T> {
	fn new() -> Self {
		Self {
			owner: Owner::current(),
			data: signal_with(None, SignalEquals::Never),
			busy: signal(None),
			error: signal(None),
		}
	}

	fn active(self) -> bool {
		self.busy.get().is_some()
	}

	fn feedback(self) -> View {
		view().children(self.busy.get().map(|s| note(s).py(px(6.)))).children(self.error.get().map(
			|message| {
				note(message).py(px(6.)).text_color(rgb(if crate::dark() {
					0xffa199
				} else {
					0xb23727
				}))
			},
		))
	}

	fn run(
		self,
		message: &'static str,
		operation: impl Future<Output = Result<T, String>> + 'static,
	) {
		if self.busy.get_untracked().is_some() {
			return;
		}
		self.busy.set(Some(message));
		self.error.set(None);
		self.owner.run(move || {
			spawn(async move {
				let result = operation.await;
				batch(|| {
					match result {
						Ok(data) => self.data.set(Some(data)),
						Err(message) => self.error.set(Some(message)),
					}
					self.busy.set(None);
				});
			});
		});
	}
}

async fn worker<T: Send + 'static>(
	work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
	crate::background(async move {
		tokio::task::spawn_blocking(work).await.map_err(|_| {
			"The settings operation stopped. Check its status before trying again.".to_owned()
		})?
	})
	.await?
}

fn isolated() -> bool {
	cfg!(test) || std::env::var_os("DECODEX_CLIENT_PROFILE").is_some()
}
