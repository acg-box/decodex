//! Desktop settings. The Mac owns presentation preferences, Codex owns execution defaults,
//! and the service confirms Assistant and Guardian changes through its snapshot.
pub(crate) mod colors;
pub(crate) mod reasoning;

mod agents;
mod appearance;
mod components;
mod connections;
mod cursor;
mod diagnostics;
mod general;
mod memory;
mod models;
mod recaps;
mod research;
mod shortcuts;
mod updates;
mod visibility;

pub(crate) use self::{
	appearance::{
		accent, accent_fill, canvas, choice_label, choices, code_block_size, code_font_family,
		code_font_size, font_family, ink, muted, palette, reduced_motion, smooth_wheel,
	},
	connections::{ConversationSource, selected_source},
	cursor::composer_input,
	models::{grok_account, mount_grok},
	recaps::{observe_recaps, record_recap},
	shortcuts::{CYCLE_REASONING, CYCLE_SPEED, account_step, shortcut, shortcut_label},
};

use std::{collections::HashMap, env, future::Future, time::Duration};

use nsh_base::{ButtonElement, SelectEntry, SelectItem, SelectValue, SliderElement};
use nsh_core::{
	AccessibilityValue, Checked, element,
	keymap::When,
	prelude::{
		self, AccessibilityRole, AccessibilityState, Accessible, AdaptiveColor, AnyElement, Bounds,
		ComponentBuilder, Element, ElementRef, FluentBuilder, FontWeight, Interactive, IntoElement,
		KeyEvent, KeyOptions, Memo, Owner, ParentElement, PointerEvents, Points, PressEvent,
		ResponderEvent, RevealOptions, ScrollAlignment, SharedString, Signal, SignalEquals, Stored,
		Styled, Text, TouchClaim, View,
	},
};
use objc2_foundation::{NSString, NSUserDefaults};
use tokio::task;

use crate::{
	Client, Section, accounts, accounts::service::Surface, islands, menu, motion, overlay,
	workspace,
};

const FROST_KEYS: [&str; 3] =
	["DecodexWindowClassicSoft", "DecodexInputBarClassicSoft", "DecodexPopoverClassicSoft"];
const GLASS: [(&str, &str); 3] = [
	("Window style", "DecodexGlassClear"),
	("Overlay style", "DecodexPopoverGlassClear"),
	("Menu bar style", "DecodexMenuBarGlassClear"),
];
const WINDOW_TINT: &str = "DecodexWindowTintPercent";
const MENU_MATERIAL: &str = "decodex.operator.panelCardMaterial";
const SURFACES: [(&str, &str); 4] = [
	("Window material", "windowMaterial"),
	("Input bar material", "inputBarMaterial"),
	("Overlay material", "popoverMaterial"),
	("Menu bar material", MENU_MATERIAL),
];
// Keep both halves of the 14-point thumb inside NSH's track hit area at either end.
const SLIDER_INSET: f32 = 8.;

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

#[derive(Clone, Copy, Default, PartialEq)]
enum Tab {
	#[default]
	General,
	Accounts,
	Models,
	Agents,
	Appearance,
	Shortcuts,
	Components,
	Diagnostics,
}
impl Tab {
	const ALL: [Self; 8] = [
		Self::General,
		Self::Accounts,
		Self::Models,
		Self::Agents,
		Self::Appearance,
		Self::Shortcuts,
		Self::Components,
		Self::Diagnostics,
	];

	fn label(self) -> (&'static str, &'static str) {
		match self {
			Self::General => ("General", "settings"),
			Self::Accounts => ("Accounts", "team-members"),
			Self::Models => ("Models", "navigation-assistant"),
			Self::Agents => ("Agents", "agents"),
			Self::Appearance => ("Appearance", "eye"),
			Self::Shortcuts => ("Shortcuts", "keyboard"),
			Self::Components => ("Components", "graph"),
			Self::Diagnostics => ("Diagnostics", "waveform"),
		}
	}
}

#[derive(Clone, Default)]
struct HiddenMenuBar(bool);

#[derive(Clone, Copy, Default)]
struct SoftFrost([bool; FROST_KEYS.len()]);

#[derive(Clone, Copy, PartialEq)]
struct WindowTint(u8);
impl WindowTint {
	fn read() -> Self {
		Self(
			preference(WINDOW_TINT, None)
				.and_then(|s| s.parse::<u8>().ok())
				.filter(|v| *v <= 100)
				.unwrap_or(Self::default().0),
		)
	}

	fn save(self) {
		preference(WINDOW_TINT, Some(&self.0.to_string()));
	}
}

impl Default for WindowTint {
	fn default() -> Self {
		Self(70)
	}
}

#[derive(Clone, Copy, Default)]
struct ClearGlass([bool; GLASS.len()]);

#[derive(Clone, Copy, Default)]
struct Materials([Material; SURFACES.len()]);

// A preferences change rebuilds its row. Retain movement for that control until its page closes.
#[derive(Clone, Copy)]
struct Controls {
	owner: Owner,
	positions: Stored<HashMap<String, Position>>,
}

#[derive(Clone, Copy)]
struct Position {
	target: Signal<f32>,
	visible: Signal<f32>,
}

#[derive(Clone, Copy, PartialEq)]
struct Segment {
	left: f32,
	width: f32,
}
impl Segment {
	fn center(self) -> f32 {
		self.left + self.width / 2.
	}
}

#[derive(Clone, Copy, PartialEq)]
struct SegmentDrag {
	start: f32,
	origin: usize,
	value: f32,
	moved: bool,
}
impl SegmentDrag {
	fn new(start: f32, index: usize) -> Self {
		Self { start, origin: index, value: index as f32, moved: false }
	}

	fn place(&mut self, x: f32, cells: &[Segment]) {
		let delta = x - self.start;

		self.moved |= delta.abs() >= 3.;

		if self.moved {
			let center = cells[self.origin].center() + delta;
			let i = cells.partition_point(|cell| cell.center() <= center).saturating_sub(1);
			let start = cells[i].center();

			self.value = i as f32
				+ cells
					.get(i + 1)
					.map_or(0., |next| ((center - start) / (next.center() - start)).clamp(0., 1.));
		}
	}
}

/// Bind work to the page rather than its individual button. The button is replaced
/// by progress feedback before the request finishes.
struct Request<T>
where
	T: 'static,
{
	owner: Owner,
	data: Signal<Option<T>>,
	busy: Signal<Option<&'static str>>,
	error: Signal<Option<String>>,
}
impl<T> Request<T> {
	fn new() -> Self {
		Self {
			owner: Owner::current(),
			data: prelude::signal_with(None, SignalEquals::Never),
			busy: prelude::signal(None),
			error: prelude::signal(None),
		}
	}

	fn active(self) -> bool {
		self.busy.get().is_some()
	}

	fn feedback(self) -> View {
		prelude::view().children(self.busy.get().map(|s| note(s).py(prelude::px(6.)))).children(
			self.error.get().map(|message| {
				note(message)
					.selectable(true)
					.py(prelude::px(6.))
					.text_color(prelude::rgb(if crate::dark() { 0xffa199 } else { 0xb23727 }))
			}),
		)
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
			prelude::spawn(async move {
				let result = operation.await;

				prelude::batch(|| {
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

impl<T> Copy for Request<T> {}

impl<T> Clone for Request<T> {
	fn clone(&self) -> Self {
		*self
	}
}

pub(crate) fn frost_opacity(surface: usize) -> f32 {
	if prelude::global::<SoftFrost>().get().0[surface] { 0.7 } else { 1. }
}

pub(crate) fn window_tint() -> AdaptiveColor {
	let amount = prelude::global::<WindowTint>().get().0;

	prelude::rgb(canvas()).alpha(f32::from(amount) / 100.).into()
}

pub(crate) fn clear_glass() -> bool {
	prelude::global::<ClearGlass>().get().0[0]
}

pub(crate) fn overlay_clear_glass() -> bool {
	prelude::global::<ClearGlass>().get().0[1]
}

pub(crate) fn menu_clear_glass() -> bool {
	prelude::global::<ClearGlass>().get().0[2]
}

pub(crate) fn open_general(client: Client) {
	prelude::global::<Tab>().set(Tab::General);

	client.section.set(Section::Settings);
}

pub(crate) fn accounts_visible(client: Client) -> bool {
	match client.section.get() {
		Section::Accounts => true,
		Section::Settings => prelude::global::<Tab>().get() == Tab::Accounts,
		_ => false,
	}
}

pub(crate) fn open_diagnostics(client: Client) {
	prelude::global::<Tab>().set(Tab::Diagnostics);

	client.section.set(Section::Settings);
}

pub(crate) fn open_components(client: Client) {
	prelude::global::<Tab>().set(Tab::Components);

	client.section.set(Section::Settings);
}

pub(crate) fn conversation_connections(client: Client) -> View {
	connections::panel(client)
}

pub(crate) fn open_assistant_speed(client: Client) {
	prelude::global::<Tab>().set(Tab::Agents);

	client.section.set(Section::Settings);
}

pub(crate) fn window_material() -> Material {
	prelude::global::<Materials>().get().0[0]
}

pub(crate) fn input_material() -> Material {
	prelude::global::<Materials>().get().0[1]
}

pub(crate) fn overlay_material() -> Material {
	prelude::global::<Materials>().get().0[2]
}

pub(crate) fn menu_material() -> Material {
	prelude::global::<Materials>().get().0[3]
}

pub(crate) fn restore() {
	prelude::global::<WindowTint>().set(WindowTint::read());
	prelude::global::<Materials>().set(Materials(SURFACES.map(|(_, key)| {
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

		prelude::global::<SoftFrost>()
			.set(SoftFrost(FROST_KEYS.map(|key| prefs.boolForKey(&NSString::from_str(key)))));
		prelude::global::<ClearGlass>()
			.set(ClearGlass(GLASS.map(|(_, key)| prefs.boolForKey(&NSString::from_str(key)))));
	}

	prelude::global::<HiddenMenuBar>()
		.set(HiddenMenuBar(preference("DecodexMenuBarVisible", None).as_deref() == Some("hidden")));
	reasoning::restore();
	appearance::restore();
	general::apply_appearance();
	updates::start();
}

pub(crate) fn menu_bar_visible() -> bool {
	!prelude::global::<HiddenMenuBar>().get().0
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

pub(crate) fn panel(client: Client) -> impl IntoElement {
	let tab = prelude::global::<Tab>();
	let targets = Tab::ALL.map(|_| prelude::element_ref());
	let opened = prelude::stored(false);
	let select_account = move || {
		if client.section.get() == Section::Accounts && tab.get_untracked() != Tab::Accounts {
			tab.set(Tab::Accounts);
		}
	};

	prelude::untracked(select_account);
	prelude::effect(select_account);

	let first = targets[tab.get_untracked() as usize];

	prelude::on_key_with(
		"escape",
		KeyOptions { when: When::Always, ..KeyOptions::default() },
		move |_| {
			if !shortcuts::cancel()
				&& !client.search.get_untracked()
				&& !islands::dismiss()
				&& !menu::active_accounts().is_some_and(|c| c.cancel_card(Surface::Settings))
			{
				workspace::close_settings(client);
			}
		},
	);
	prelude::spawn(async move {
		prelude::next_frame().await;

		first.focus();
	});

	let position =
		motion::extent(move || tab.get() as usize as f32 * (control_size(30.) + 3.), 200.);

	prelude::view()
		.flex_row()
		.w_full()
		.h_full()
		.min_w(prelude::px(0.))
		.min_h(prelude::px(0.))
		.child(
			motion::scroll()
				.flex_none()
				.h_full()
				.w(|| {
					prelude::px(
						(176. + 85. * (prelude::font_scale() - 1.).max(0.))
							.min(element::window().width.0 * 0.36),
					)
				})
				.border_r(prelude::px(1.))
				.border_color(|| prelude::rgba(tint()))
				.child(
					prelude::view().w_full().p(prelude::px(16.)).child(
						prelude::view()
							.role(AccessibilityRole::Group)
							.label("Settings")
							.relative()
							.gap(prelude::px(3.))
							.child(
								prelude::view()
									.absolute()
									.left(prelude::px(0.))
									.top(move || prelude::px(position.get()))
									.w_full()
									.h(|| prelude::px(control_size(30.)))
									.rounded(prelude::px(6.))
									.bg(move || {
										prelude::rgba(if tab.get() == Tab::Accounts {
											(menu::menu_accent() << 8) | 0x26
										} else {
											palette().selection_fill
										})
									})
									.pointer_events(PointerEvents::None),
							)
							.children(
								Tab::ALL.map(|choice| category(client, tab, choice, targets)),
							),
					),
				),
		)
		.child(prelude::dynamic(move || {
			let selected = tab.get();

			prelude::untracked(move || page(client, selected, opened.replace(true)))
		}))
}

/// Larger text grows the control and its hit area together. Reducing the
/// text size must not shrink the original pointer target.
pub(crate) fn control_size(base: f32) -> f32 {
	base * prelude::font_scale().max(1.)
}

pub(crate) fn retain_controls() {
	prelude::provide_context(Controls {
		owner: Owner::current(),
		positions: prelude::stored(Default::default()),
	});
}

pub(crate) fn tint() -> u32 {
	if crate::dark() { 0xffffff10 } else { 0x2619300e }
}

pub(crate) fn slider() -> SliderElement {
	nsh_base::slider()
		.track_class(format!("h-[28px] px-[{SLIDER_INSET}px] justify-center cursor-pointer"))
		.indicator_class(format!("h-[4px] rounded-full bg-[#{:08x}]", tint()))
		.range_class(format!("rounded-full bg-[#{:06x}]", accent()))
		.thumb_class(format!(
			"size-[14px] rounded-full bg-white shadow-sm focus-visible:ring-2 focus-visible:ring-[#{:06x}]",
			accent()
		))
}

pub(crate) fn refresh_button(
	title: String,
	spin: impl Fn() -> bool + Copy + 'static,
	press: impl Fn() + 'static,
) -> ButtonElement {
	nsh_base::button()
		.accessibility_label(title.clone())
		.accessibility_value(move || {
			spin().then(|| AccessibilityValue {
				text: Some("Refreshing".into()),
				..Default::default()
			})
		})
		.tooltip(overlay::hint(title))
		.cursor_pointer()
		.size(prelude::px(24.))
		.items_center()
		.justify_center()
		.rounded(prelude::px(5.))
		.hover(|s| s.bg(|| prelude::rgba(tint())))
		.focus_visible(crate::overlay::focus_choice)
		.on_press(press)
		.child(prelude::dynamic(move || {
			let active = spin();
			let color = if active { accent } else { muted };
			let icon = prelude::view().size(prelude::px(14.)).child(crate::icon(
				"reset-cards",
				14.,
				color,
			));

			if active && !reduced_motion() { icon.animate_spin() } else { icon }
		}))
}

pub(crate) fn divided(rows: Vec<AnyElement>) -> View {
	prelude::view().w_full().children(rows.into_iter().enumerate().map(|(i, item)| {
		prelude::view()
			.when(i > 0, |row| row.border_t(prelude::px(1.)).border_color(|| prelude::rgba(tint())))
			.child(item)
	}))
}

pub(crate) fn row(
	title: impl Into<String>,
	description: impl Into<String>,
	control: impl IntoElement,
) -> View {
	actions()
		.w_full()
		.min_h(prelude::px(40.))
		.py(prelude::px(6.))
		.gap_x(prelude::px(16.))
		.content_center()
		.justify_between()
		.child(label(title, description))
		.child(control)
}

pub(crate) fn primary_button(name: impl Into<String>, press: impl Fn() + 'static) -> ButtonElement {
	nsh_base::button()
		.accessibility_label(name.into())
		.cursor_pointer()
		.items_center()
		.justify_center()
		.bg(|| prelude::rgb(palette().primary_fill))
		.transition_colors()
		.duration(hover_duration)
		.ease_out()
		.hover(|s| s.bg(|| prelude::rgb(palette().primary_hover())))
		.focus_visible(|s| {
			s.inset_ring(prelude::px(1.)).inset_ring_color(|| prelude::rgb(palette().on_primary))
		})
		.active(|s| s.opacity(0.88))
		.disabled_style(|s| s.opacity(0.48))
		.on_press(press)
}

pub(crate) fn primary_action(
	label: impl Into<String>,
	name: impl Into<String>,
	press: impl Fn() + 'static,
) -> ButtonElement {
	primary_button(name, press)
		.min_h(prelude::px(24.))
		.px(prelude::px(8.))
		.py(prelude::px(3.))
		.rounded(prelude::px(5.))
		.child(
			prelude::text(label.into())
				.font_family(font_family)
				.text_size(prelude::px(11.5))
				.line_height(prelude::px(16.))
				.number_of_lines(1)
				.font_weight(FontWeight::MEDIUM)
				.text_color(|| prelude::rgb(palette().on_primary)),
		)
}

pub(crate) fn choice_button(
	label: impl Into<String>,
	name: impl Into<String>,
	selected: bool,
	press: impl Fn() + 'static,
) -> ButtonElement {
	nsh_base::button()
		.accessibility_label(name.into())
		.selected(selected)
		.cursor_pointer()
		.min_h(prelude::px(24.))
		.px(prelude::px(8.))
		.py(prelude::px(3.))
		.rounded(prelude::px(5.))
		.border(prelude::px(0.5))
		.border_color(|| prelude::rgba(tint()))
		.transition_colors()
		.duration(hover_duration)
		.ease_out()
		.justify_center()
		.bg(prelude::rgba(if selected {
			accent_fill(0x38)
		} else if crate::dark() {
			0xffffff08
		} else {
			0xffffff80
		}))
		.hover(|s| s.bg(prelude::rgba(accent_fill(0x30))))
		.focus_visible(|s| s.bg(prelude::rgba(accent_fill(0x50))))
		.active(|s| s.opacity(0.7))
		.disabled_style(|s| s.opacity(0.48))
		.child(
			body(label)
				.number_of_lines(1)
				.line_height(prelude::px(16.))
				.when(selected, |label| label.font_weight(FontWeight::MEDIUM)),
		)
		.on_press(press)
}

pub(crate) fn action(title: &'static str, press: impl Fn() + 'static) -> ButtonElement {
	choice_button(title, title, false, press)
}

pub(crate) fn segmented<T>(
	title: &'static str,
	options: &[(T, &'static str)],
	current: T,
	fixed_width: Option<f32>,
	change: impl Fn(T, &'static str) + Copy + 'static,
) -> View
where
	T: Copy + PartialEq + 'static,
{
	if options.is_empty() {
		return prelude::view();
	}

	let face = format!("{}px {}", 11.5 * prelude::font_scale(), font_family());
	let labels: Vec<_> =
		options.iter().map(|(_, label)| prelude::measure_text(&face, label).0.ceil()).collect();
	let slot = fixed_width
		.map(control_size)
		.unwrap_or_else(|| labels.iter().map(|&w| w + 16.).fold(44., f32::max));
	let cells = segment_layout(&labels, slot);
	// Use the actual row width. The available space also changes with the
	// navigation column, text size and the number of choices.
	let natural = (cells.iter().map(|c| c.width).sum::<f32>() + 6.).round();
	let cells = prelude::stored(cells);
	let compact = prelude::signal(false);
	let options = options.to_vec();

	prelude::view()
		.flex_none()
		.w(prelude::px(natural))
		.max_w_full()
		.on_layout(move |bounds: &Bounds<Points>| {
			compact.set(bounds.size.width.0 + 0.5 < natural);
		})
		.child(prelude::dynamic(move || {
			if compact.get() {
				compact_choices(title, &options, current, change)
			} else {
				segments(title, &options, current, cells, change)
			}
		}))
}

pub(crate) fn toggle(
	title: impl Into<String>,
	description: impl Into<String>,
	value: bool,
	enabled: bool,
	change: impl Fn(bool) + 'static,
) -> View {
	let title = title.into();
	let control = switch(&title, value, enabled, change);

	row(title, description, control)
}

pub(crate) fn switch(
	title: &str,
	value: bool,
	enabled: bool,
	change: impl Fn(bool) + 'static,
) -> View {
	let slide = position(title, if value { 1. } else { 0. });

	prelude::view()
		.role(AccessibilityRole::Switch)
		.label(title.to_owned())
		.accessibility_state(AccessibilityState {
			checked: Some(if value { Checked::True } else { Checked::False }),
			..Default::default()
		})
		.disabled(!enabled)
		.focusable(enabled)
		.cursor_pointer()
		.flex_none()
		.w(prelude::px(34.))
		.h(prelude::px(24.))
		.rounded(prelude::px(5.))
		.items_center()
		.justify_center()
		.opacity(if enabled { 1. } else { 0.45 })
		.focus_visible(|s| s.bg(prelude::rgba(accent_fill(0x50))))
		.on_press(move |_: &PressEvent| change(!value))
		.child(
			prelude::view()
				.relative()
				.w(prelude::px(30.))
				.h(prelude::px(18.))
				.rounded(prelude::px(9.))
				.bg(|| prelude::rgb(palette().switch_track(false)))
				.child(
					prelude::view()
						.absolute()
						.left(prelude::px(0.))
						.top(prelude::px(0.))
						.w_full()
						.h_full()
						.rounded(prelude::px(9.))
						.bg(|| prelude::rgb(palette().switch_track(true)))
						.opacity(move || slide.get()),
				)
				.child(
					prelude::view()
						.absolute()
						.top(prelude::px(2.))
						.left(move || prelude::px(2. + slide.get() * 12.))
						.size(prelude::px(14.))
						.rounded(prelude::px(7.))
						.bg(prelude::rgb(0xffffff))
						.child(
							prelude::view()
								.size_full()
								.rounded(prelude::px(7.))
								.bg(|| {
									prelude::rgb(if crate::dark() { canvas() } else { 0xffffff })
								})
								.opacity(move || slide.get()),
						),
				),
		)
}

fn hover_duration() -> f32 {
	if reduced_motion() { 0. } else { 150. }
}

fn category(
	client: Client,
	tab: Signal<Tab>,
	choice: Tab,
	targets: [ElementRef; Tab::ALL.len()],
) -> View {
	let (name, icon) = choice.label();
	let target = targets[choice as usize];
	// AppKit can send more than one key before the next control receives focus.
	let cursor = prelude::stored(choice as usize);
	let select = move |selected: Tab| {
		// Accessibility presses do not move AppKit keyboard focus by themselves.
		let next = targets[selected as usize];

		next.focus();
		next.reveal(RevealOptions::default().vertical(ScrollAlignment::Nearest).animated(false));

		if tab.get_untracked() != selected {
			tab.set(selected);

			// Re-arm Accounts entry points if navigation started there.
			if client.section.get_untracked() == Section::Accounts {
				client.section.set(Section::Settings);
			}
		}
	};

	prelude::view()
		.element_ref(&target)
		.role(AccessibilityRole::Button)
		.label(name)
		.focusable(true)
		.accessibility_state(move || AccessibilityState {
			selected: tab.get() == choice,
			..Default::default()
		})
		.cursor_pointer()
		.h(|| prelude::px(control_size(30.)))
		.px(prelude::px(8.))
		.rounded(prelude::px(6.))
		.flex_row()
		.items_center()
		.gap(prelude::px(8.))
		.transition_colors()
		.duration(hover_duration)
		.ease_out()
		.hover(|s| s.bg(prelude::rgba(tint())))
		.focus_visible(|s| {
			s.bg(move || prelude::rgba(if tab.get() == choice { 0 } else { accent_fill(0x38) }))
		})
		.active(|s| s.opacity(0.7))
		.on_press(move |_: &PressEvent| select(choice))
		.on_focus(move || {
			cursor.replace(choice as usize);
		})
		.on_key_down(move |event: &KeyEvent| {
			if event.modifiers != Default::default() {
				return;
			}

			let index = cursor.with(|at| *at);
			let last = Tab::ALL.len() - 1;
			let next = match event.key.as_str() {
				"ArrowUp" => index.saturating_sub(1),
				"ArrowDown" => (index + 1).min(last),
				"Home" => 0,
				"End" => last,
				_ => return,
			};

			cursor.replace(next);

			select(Tab::ALL[next]);
		})
		.child(prelude::dynamic(move || crate::icon(icon, 13., ink)))
		.child(body(name).number_of_lines(1).min_w_0())
}

fn page_title(selected: Tab) -> Text {
	body(selected.label().0)
		.text_size(prelude::px(14.))
		.line_height(prelude::px(20.))
		.font_weight(FontWeight::MEDIUM)
}

fn page(client: Client, selected: Tab, animate: bool) -> View {
	retain_controls();

	let target = prelude::signal(if animate && !reduced_motion() { 0.4 } else { 1. });
	let opacity = motion::extent(move || target.get(), 200.);

	if animate {
		prelude::spawn(async move {
			prelude::next_frame().await;

			target.set(1.);
		});
	}

	let page = prelude::view()
		.flex_1()
		.min_h(prelude::px(0.))
		.min_w(prelude::px(0.))
		.h_full()
		.overflow_hidden()
		.opacity(move || opacity.get());
	let titled = |body: View| column().child(page_title(selected)).child(body);
	let content = match selected {
		Tab::General => titled(general::panel(client)),
		Tab::Accounts =>
			return page
				.px(|| prelude::px(if element::window().width.0 < 520. { 12. } else { 24. }))
				.child(
					prelude::view().w_full().flex_none().pt(prelude::px(16.)).items_center().child(
						prelude::view()
							.w_full()
							.max_w(prelude::px(620.))
							.child(page_title(selected)),
					),
				)
				.child(accounts::panel(client)),
		Tab::Models => titled(models::panel(client)),
		Tab::Agents => titled(agents::panel(client)),
		Tab::Appearance => titled(general::appearance()),
		Tab::Shortcuts => titled(shortcuts::panel()),
		Tab::Components => components::panel(client),
		Tab::Diagnostics => return page.child(diagnostics::panel(client)),
	};

	page.child(
		motion::scroll().flex_1().min_h(prelude::px(0.)).child(
			prelude::view()
				.w_full()
				.px(prelude::px(24.))
				.pt(prelude::px(16.))
				.pb(prelude::px(24.))
				.items_center()
				.child(content.max_w(prelude::px(620.))),
		),
	)
}

fn position(key: &str, target: f32) -> Signal<f32> {
	let Some(controls) = prelude::use_context::<Controls>() else {
		return prelude::signal(target);
	};
	let position = controls.positions.with(|positions| {
		*positions.entry(key.to_owned()).or_insert_with(|| {
			controls.owner.run(|| {
				let target = prelude::signal(target);

				Position { target, visible: motion::extent(move || target.get(), 200.) }
			})
		})
	});

	position.target.set(target);

	position.visible
}

// Passive checks can finish within a frame. A user-initiated refresh acknowledges the press
// immediately. The effect owns the timer, so a completed check cannot start a late animation.
fn delayed_progress(pending: Memo<bool>) -> Signal<bool> {
	let visible = prelude::signal(false);

	prelude::effect(move || {
		if pending.get() {
			prelude::set_timeout(Duration::from_millis(350), move || visible.set(true));
		} else {
			visible.set(false);
		}
	});

	visible
}

fn page_refresh(
	title: &'static str,
	pending: Memo<bool>,
	press: impl Fn() + 'static,
) -> ButtonElement {
	let visible = delayed_progress(pending);

	refresh_button(
		title.into(),
		move || visible.get(),
		move || {
			if !pending.get_untracked() {
				press();

				visible.set(pending.get_untracked());
			}
		},
	)
	.disabled(move || pending.get())
}

fn column() -> View {
	prelude::view().w_full().min_w(prelude::px(0.)).gap(prelude::px(16.))
}

fn actions() -> View {
	prelude::view().flex_row().flex_wrap().items_center().gap(prelude::px(6.))
}

fn body(title: impl Into<String>) -> Text {
	prelude::text(title.into())
		.font_family(font_family)
		.text_size(prelude::px(11.5))
		.line_height(prelude::px(18.))
		.translate_y(prelude::px(0.5))
		.text_color(|| prelude::rgb(ink()))
}

fn note(detail: impl Into<String>) -> Text {
	prelude::text(detail.into())
		.font_family(font_family)
		.text_size(prelude::px(10.5))
		.line_height(prelude::px(16.5))
		.text_color(|| prelude::rgb(muted()))
}

fn group(title: impl Into<String>, content: impl IntoElement) -> View {
	prelude::view()
		.w_full()
		.min_w(prelude::px(0.))
		.gap(prelude::px(8.))
		.child(
			body(title)
				.text_size(prelude::px(12.))
				.text_color(|| prelude::rgb(muted()))
				.px(prelude::px(12.)),
		)
		.child(card(content))
}

fn card(content: impl IntoElement) -> View {
	prelude::view()
		.w_full()
		.min_w(prelude::px(0.))
		.px(prelude::px(12.))
		.rounded(prelude::px(8.))
		.border(prelude::px(0.5))
		.border_color(|| prelude::rgba(tint()))
		.bg(|| prelude::rgba(if crate::dark() { 0xffffff08 } else { 0x26193008 }))
		.child(content)
}

fn label(title: impl Into<String>, description: impl Into<String>) -> View {
	let description = description.into();

	prelude::view()
		.flex_1()
		.min_w(prelude::px(110.))
		// NSH rounds the help line up to 17 points. Keep the original 36.5-point label stack.
		.gap(prelude::px(1.5))
		.child(body(title))
		.when(!description.is_empty(), |v| v.child(note(description)))
}

// Keep equal targets when the labels fit. Otherwise share the spare space between
// the labels so a short choice cannot crowd longer neighbors out of their padding.
fn segment_layout(labels: &[f32], slot: f32) -> Vec<Segment> {
	let count = labels.len() as f32;
	let minimum = |width: f32| (width + 12.).max(40.);
	let equal = labels.iter().all(|&w| minimum(w) <= slot);
	let needed = labels.iter().map(|&w| minimum(w)).sum::<f32>();
	let spare = (slot * count - needed).max(0.) / count;
	let mut left = 0.;

	labels
		.iter()
		.map(|&label| {
			let width = if equal { slot } else { minimum(label) + spare };
			let cell = Segment { left, width };

			left += width;

			cell
		})
		.collect()
}

fn segment_at(cells: &[Segment], index: f32) -> Segment {
	let i = (index as usize).min(cells.len() - 1);
	let from = cells[i];
	let Some(to) = cells.get(i + 1) else { return from };
	let t = index - i as f32;

	Segment {
		left: from.left + (to.left - from.left) * t,
		width: from.width + (to.width - from.width) * t,
	}
}

fn compact_choices<T>(
	title: &'static str,
	options: &[(T, &'static str)],
	current: T,
	change: impl Fn(T, &'static str) + Copy + 'static,
) -> View
where
	T: Copy + PartialEq + 'static,
{
	let open = prelude::signal(false);
	let name = options.iter().find(|(value, _)| *value == current).map_or("", |(_, label)| *label);
	let label = move || format!("{title} ({name})");
	let trigger = appearance::trigger(label, open)
		.w_full()
		.child(body(name).min_w_0().flex_1().truncate())
		.child(crate::icon("chevron-down", 10., muted));
	let entries =
		options.iter().map(|(_, label)| SelectItem::new(*label, *label)).collect::<Vec<_>>();
	let options = options.to_vec();

	prelude::view().w_full().child(
		choices(open, trigger, 184.)
			.accessibility_label(move || Some(SharedString::from(label())))
			.items(entries)
			.value(SelectValue::from(name))
			.render_item(move |entry: &SelectEntry| {
				choice_label(entry.title.to_string(), entry.value == name)
			})
			.on_change(move |value: &Option<SharedString>| {
				if open.get_untracked()
					&& let Some(&(next, label)) =
						options.iter().find(|(_, label)| Some(*label) == value.as_deref())
					&& next != current
				{
					change(next, label);
				}
			}),
	)
}

fn segments<T>(
	title: &'static str,
	options: &[(T, &'static str)],
	current: T,
	cells: Stored<Vec<Segment>>,
	change: impl Fn(T, &'static str) + Copy + 'static,
) -> View
where
	T: Copy + PartialEq + 'static,
{
	let selected = options.iter().position(|(option, _)| current == *option).unwrap_or_default();
	let height = control_size(20.);
	let slide = position(title, selected as f32);
	let drag = prelude::signal(None::<SegmentDrag>);
	let index = prelude::computed(move || {
		drag.get().filter(|s| s.moved).map_or_else(|| slide.get(), |s| s.value)
	});
	let indicator = prelude::computed(move || cells.with(|cells| segment_at(cells, index.get())));
	let choices = prelude::stored(options.to_vec());
	let last = options.len().saturating_sub(1);
	let choose = move |i: usize| {
		if let Some((option, name)) = choices.with(|v| v.get(i).copied())
			&& current != option
		{
			change(option, name);
		}
	};
	let skip_click = prelude::stored(false);

	prelude::view()
		.flex_row()
		.relative()
		.flex_none()
		.p(prelude::px(2.))
		.rounded(prelude::px(7.))
		.border(prelude::px(1.))
		.border_color(|| prelude::rgba(tint()))
		.bg(|| prelude::rgba(if crate::dark() { 0xffffff08 } else { 0x26193008 }))
		.child(
			prelude::view()
				.absolute()
				.left(move || prelude::px(2. + indicator.get().left))
				.top(prelude::px(2.))
				.w(move || prelude::px(indicator.get().width))
				.h(prelude::px(height))
				.rounded(prelude::px(4.))
				.bg(|| prelude::rgb(palette().primary_fill))
				.pointer_events(PointerEvents::None),
		)
		.children(options.iter().enumerate().map(|(index, &(option, name))| {
			prelude::view()
				.role(AccessibilityRole::Button)
				.label(format!("{title} ({name})"))
				.accessibility_state(AccessibilityState {
					selected: current == option,
					..Default::default()
				})
				.focusable(true)
				.cursor_pointer()
				.w(prelude::px(cells.with(|c| c[index].width)))
				.h(prelude::px(height))
				.rounded(prelude::px(4.))
				.items_center()
				.justify_center()
				.transition_colors()
				.duration(hover_duration)
				.ease_out()
				.hover(|s| s.bg(prelude::rgba(tint())))
				.focus_visible(|s| s.bg(prelude::rgba(accent_fill(0x50))))
				.claim_touches(TouchClaim::on_start())
				.keep_touches(true)
				.on_responder_grant(move |event: &ResponderEvent| {
					skip_click.replace(false);
					drag.set(Some(SegmentDrag::new(event.page.x.0, index)));
				})
				.on_responder_move(move |event: &ResponderEvent| {
					if let Some(mut gesture) = drag.get_untracked() {
						cells.with(|c| gesture.place(event.page.x.0, c));
						drag.set(Some(gesture));
					}
				})
				.on_responder_terminate(move |_: &ResponderEvent| drag.set(None))
				.on_responder_release(move |event: &ResponderEvent| {
					if let Some(mut gesture) = drag.get_untracked() {
						drag.set(None);
						cells.with(|c| gesture.place(event.page.x.0, c));

						if gesture.moved {
							skip_click.replace(true);

							choose(gesture.value.round() as usize);
						}
					}
				})
				.on_press(move |event: &PressEvent| {
					if event.clicks == 0 || !skip_click.replace(false) {
						choose(index);
					}
				})
				.on_key_down(move |event: &KeyEvent| match event.key.as_str() {
					"ArrowLeft" => choose(selected.saturating_sub(1)),
					"ArrowRight" => choose((selected + 1).min(last)),
					"Home" => choose(0),
					"End" => choose(last),
					"Escape" => {
						skip_click.replace(true);
						drag.set(None);
					},
					_ => {},
				})
				.child(body(name).number_of_lines(1).text_color(move || {
					let mark = indicator.get();
					let center = cells.with(|c| c[index].center());

					prelude::rgb(if (mark.left..mark.left + mark.width).contains(&center) {
						palette().on_primary
					} else {
						ink()
					})
				}))
		}))
}

fn isolated() -> bool {
	cfg!(test) || env::var_os("DECODEX_CLIENT_PROFILE").is_some()
}

async fn worker<T>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String>
where
	T: Send + 'static,
{
	crate::background(async move {
		task::spawn_blocking(work).await.map_err(|_| {
			"The settings operation stopped. Check its status before trying again.".to_owned()
		})?
	})
	.await?
}

#[cfg(test)]
mod tests {
	use crate::settings::{self, SegmentDrag, WINDOW_TINT, WindowTint};

	#[test]
	fn window_tint_preserves_valid_percentages_and_ignores_invalid_preferences() {
		assert_eq!(WindowTint::default().0, 70);

		for invalid in ["", "invalid", "-1", "101", "256"] {
			settings::preference(WINDOW_TINT, Some(invalid));

			assert_eq!(WindowTint::read().0, WindowTint::default().0);
		}
		for percent in [1, 35, 100, 0] {
			WindowTint(percent).save();

			assert_eq!(WindowTint::read().0, percent);
		}
	}

	#[test]
	fn segment_drag_follows_the_initial_choice_after_the_pointer_moves_three_points() {
		let cells = settings::segment_layout(&[28.; 3], 48.);
		let mut drag = SegmentDrag::new(112., 1);

		drag.place(114., &cells);

		assert!(!drag.moved);
		assert_eq!(drag.value, 1.);

		drag.place(128., &cells);

		assert!(drag.moved);
		assert!((drag.value - 4. / 3.).abs() < 0.001);

		drag.place(240., &cells);

		assert_eq!(drag.value, 2.);

		drag.place(-1., &cells);

		assert_eq!(drag.value, 0.);
	}

	#[test]
	fn speed_choices_share_space_and_track_the_actual_label_centers() {
		let labels = [50., 23., 47.];
		let cells = settings::segment_layout(&labels, 56.);

		assert!((cells.iter().map(|s| s.width).sum::<f32>() - 168.).abs() < 0.001);
		assert!(cells[1].width < cells[0].width && cells[1].width < cells[2].width);

		for (i, cell) in cells.iter().enumerate() {
			assert!(cell.width >= labels[i] + 12.);

			let mut drag = SegmentDrag::new(cell.center(), i);

			for (j, target) in cells.iter().enumerate() {
				drag.place(target.center(), &cells);

				assert_eq!(drag.value.round() as usize, j);

				let mark = settings::segment_at(&cells, drag.value);

				assert!((mark.center() - target.center()).abs() < 0.001);
				assert!((mark.width - target.width).abs() < 0.001);
			}
		}
	}
}
#[cfg(test)] mod overlay_tests;
