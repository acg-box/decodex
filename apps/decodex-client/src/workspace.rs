//! The workspace is one retained NSH window. Geometry changes clip the existing sidebar.
#[cfg(feature = "desktop-benchmark")] pub(crate) mod benchmark;

mod panes;

use std::env;

use nsh_core::{
	GlassEffect, MacOsBackdropState, ModalAnimation,
	desktop::{Backdrop, CloseReason, TitleBarOptions, TitleBarStyle, WindowAttributes},
	element::{self, desktop},
	keymap::{OverFocused, When},
	prelude::{
		self, AccessibilityRole, AccessibilityState, Accessible, Bounds, Interactive, IntoElement,
		KeyOptions, MacOsBackdrop, MacOsBackdropBlending, MacOsBackdropMaterial, Memo, MouseEvent,
		ParentElement, Points, Rgba, Signal, Styled, View, view,
	},
};

use crate::{
	Client, Section,
	cloudlet::Arrival,
	composer::{self, voice},
	islands::{self, status},
	menu,
	motion::HOVER_DELAY,
	overlay::{self, Overlay},
	prompt, requests,
	settings::{self, Material},
	sidebar::{self, RAIL},
	tabs, timeline,
	work::{self, keep, overview},
};
use panes::{Pane, Panels};

// The command field, two section headers and nine complete results.
pub(crate) const SEARCH_HEIGHT: f32 = 52. + 16. + 2. * 26. + 9. * 36.;

const MOTION: u64 = 200;

#[derive(Clone, Default)]
struct NarrowPreview(bool);

#[derive(Clone, Copy)]
pub(crate) enum Dialog {
	Settings,
	Report,
	Catalog,
	Search(Memo<f32>),
	Form,
	Notice,
}

pub(crate) fn material(surface: View, kind: Material, clear: bool) -> View {
	if kind == Material::ClassicGlass {
		return surface.overflow_hidden().child(classic(2));
	}

	let mut fallback = MacOsBackdrop::default();

	fallback.material = match kind {
		Material::Thin => MacOsBackdropMaterial::Sidebar,
		_ => MacOsBackdropMaterial::Popover,
	};

	// Explicit macOS backdrops take precedence over NSGlassEffectView in NSH.
	match kind {
		Material::LiquidGlass => surface.backdrop_blur(prelude::px(20.)).glass_effect(if clear {
			GlassEffect::Clear
		} else {
			GlassEffect::Regular
		}),
		_ => surface.macos_backdrop(Some(fallback)),
	}
}

// Tint only the material. Text, selection, and controls keep their normal opacity.
pub(crate) fn classic_backdrop(surface: usize) -> MacOsBackdrop {
	let mut backdrop = MacOsBackdrop::default();

	backdrop.material = if surface == 0 {
		MacOsBackdropMaterial::UnderWindowBackground
	} else {
		MacOsBackdropMaterial::Popover
	};
	backdrop.blending = MacOsBackdropBlending::BehindWindow;
	backdrop.state = MacOsBackdropState::Active;

	backdrop
}

pub(crate) fn classic(surface: usize) -> View {
	view()
		.absolute()
		.inset_0()
		.macos_backdrop(Some(classic_backdrop(surface)))
		.opacity(move || settings::frost_opacity(surface))
}

pub(crate) fn window(client: Client) -> impl IntoElement {
	desktop::window()
		.id("workspace")
		.title("Decodex".to_owned())
		.default_size(prelude::size(prelude::px(1_280.), prelude::px(850.)))
		.restore_bounds(env::var_os("DECODEX_CLIENT_PROFILE").is_none())
		.attributes(|| window_attributes(settings::window_material(), settings::clear_glass()))
		.open(client.visible)
		.on_close_press(move |reason| {
			if reason == CloseReason::Shortcut && is_settings(client.section.get_untracked()) {
				close_settings(client)
			} else {
				voice::stop(client);

				client.visible.set(false);
				client.window.replace(None);
			}
		})
		.on_open_change(move |e| {
			client.visible.set(e.open);

			if !e.open {
				voice::stop(client);

				client.window.replace(None);
			}
		})
		.content(move || {
			client.window.replace(Some(desktop::current_window()));

			shell(client)
		})
}

pub(crate) fn apply_panel_defaults(sidebar: u16, dock: u16) {
	prelude::global::<Panels>().update(|p| {
		p.left = f32::from(sidebar.clamp(160, 480));
		p.right = p.left;
		p.bottom = f32::from(dock.clamp(120, 480));
	});
}

pub(crate) fn inspecting_agents(client: Client) -> bool {
	let panels = prelude::global::<Panels>().get();

	match client.surface.get() {
		Section::Work => true,
		Section::Chat =>
			!panels.expanded
				&& (panels.show_right || panels.show_bottom || client.browser.is_browsing()),
		_ => false,
	}
}

pub(crate) fn chat_expanded() -> bool {
	prelude::global::<Panels>().get().expanded
}

pub(crate) fn toggle_chat_expansion(client: Client) {
	if client.section.get_untracked() == Section::Chat {
		prelude::global::<Panels>().update(|p| {
			p.expanded = !p.expanded;
			p.dock_expanded = false;
			p.focused = None;
		})
	}
}

pub(crate) fn toggle_sidebar(client: Client) {
	if prelude::global::<Panels>().get_untracked().expanded {
		prelude::global::<Panels>().update(|p| p.expanded = false);

		client.collapsed.set(false);

		return;
	}
	if client.window.get().and_then(|w| w.state()).is_some_and(|s| {
		prelude::global::<Panels>().get_untracked().narrow(
			s.content_bounds.size.width.0,
			matches!(client.surface.get_untracked(), Section::Chat | Section::Work),
		)
	}) {
		prelude::global::<NarrowPreview>().update(|v| v.0 = !v.0);
	} else {
		client.collapsed.update(|value| *value = !*value);
	}
}

pub(crate) fn close_settings(client: Client) {
	if is_settings(client.section.get_untracked()) {
		client.section.set(client.surface.get_untracked());
	}
}

pub(crate) fn dialog(
	title: &'static str,
	size: Dialog,
	close: impl Fn() + Copy + 'static,
	content: impl IntoElement,
) -> impl IntoElement {
	overlay::opening_dialog();

	// The workspace binds Escape for its floating panes. A dialog without a focused
	// input must take precedence too. Settings handles its own nested shortcuts.
	let surface = match size {
		Dialog::Search(_) => {
			// The focused NSH Command normally spends the first Escape clearing the
			// query. Here the panel owns Escape for its entire lifetime.
			prelude::on_key_with(
				"escape",
				KeyOptions {
					when: When::Always,
					over_focused: OverFocused::Always,
					..Default::default()
				},
				move |_| close(),
			);

			Overlay::Panel
		},
		Dialog::Settings => Overlay::Dialog,
		_ => {
			prelude::on_key("escape", move |_| close());

			Overlay::Dialog
		},
	};
	let width = match size {
		Dialog::Search(_) => 560.,
		Dialog::Form | Dialog::Notice => 544.,
		_ => 1_000.,
	};
	// Reserve the full search area so the field stays still while results filter.
	let available = move || {
		let h = element::window().height.0;

		(h - 72.)
			.min(match size {
				Dialog::Settings | Dialog::Report => 720.,
				Dialog::Catalog => (h * 0.62).clamp(352., 480.),
				Dialog::Search(_) => SEARCH_HEIGHT,
				Dialog::Form => 420.,
				Dialog::Notice => 200.,
			})
			.max(0.)
	};
	let search = match size {
		Dialog::Search(height) => Some(crate::motion::extent(move || height.get(), 130.)),
		_ => None,
	};

	element::modal()
		.animation(|| if reduced() { ModalAnimation::None } else { ModalAnimation::Fade })
		.label(title)
		.close_on_escape(!matches!(size, Dialog::Settings))
		.on_cancel(close)
		.child(
			view()
				.size_full()
				.items_center()
				.pt(move || prelude::px((element::window().height.0 - available()) * 0.5))
				.child(
					view()
						.absolute()
						.inset_0()
						.bg(|| prelude::rgba(if prelude::dark() { 0x00000026 } else { 0x00000014 }))
						.on_press(close),
				)
				.child(
					surface
						.view()
						.w(move || prelude::px((element::window().width.0 - 48.).min(width)))
						.h(move || {
							prelude::px(search.map_or_else(available, |h| available().min(h.get())))
						})
						.child(
							view()
								.size_full()
								.rounded(prelude::px(surface.radius()))
								.overflow_hidden()
								.child(content),
						),
				),
		)
}

pub(crate) fn dock_visible(client: Client) -> bool {
	let state = prelude::global::<Panels>().get();

	state.show_bottom
		&& !state.expanded
		&& match client.surface.get() {
			Section::Work => true,
			Section::Chat => !client.browser.reading(),
			_ => false,
		}
}

pub(crate) fn backdrop() -> View {
	view().absolute().inset_0().child(prelude::dynamic(|| {
		let base = view().absolute().inset_0();
		let kind = settings::window_material();

		if kind == Material::LiquidGlass {
			// Keep the tint on the material plane. AppKit interprets a glass tint
			// semantically, so its alpha is not the opacity of the selected theme.
			return material(base, kind, settings::clear_glass())
				.child(view().absolute().inset_0().bg(settings::window_tint));
		}

		let colors = settings::palette();
		let tint = prelude::rgba(colors.shell_material);

		if kind == Material::Thin {
			let mut backdrop = MacOsBackdrop::default();

			backdrop.material = MacOsBackdropMaterial::Sidebar;
			backdrop.blending = MacOsBackdropBlending::BehindWindow;

			return base
				.macos_backdrop(Some(backdrop))
				.child(view().absolute().inset_0().bg(prelude::rgb(colors.canvas).blend(tint)));
		}

		base.child(classic(0)).child(view().absolute().inset_0().bg(
			if prelude::dark() && colors.canvas == 0x141a24 {
				prelude::rgba(0x1b2231b0)
			} else if prelude::dark() {
				tint.alpha(0.69)
			} else {
				tint.alpha(0.35)
			},
		))
	}))
}

pub(crate) fn toolbar_menu(label: &'static str, open: Signal<bool>) -> View {
	toolbar_icon(label, move || open.get())
		.tooltip(overlay::trigger_hint(label, move || open.get()))
}

pub(crate) fn toolbar_button(
	label: &'static str,
	selected: impl Fn() -> bool + Copy + 'static,
) -> View {
	toolbar_icon(label, selected).tooltip(overlay::hint(label))
}

pub(crate) fn tile(
	name: &'static str,
	label: &'static str,
	selected: impl Fn() -> bool + Copy + 'static,
	click: impl Fn() + 'static,
) -> View {
	let size = match name {
		"sidebar" | "graph" | "agents" => 20.,
		"bell-quiet" | "bell-quiet-on" => 18.,
		_ => 16.,
	};

	toolbar_button(label, selected)
		.child(crate::icon(name, size, move || {
			if selected() { settings::accent() } else { settings::muted() }
		}))
		.on_press(click)
}

pub(crate) fn panel_surface(client: Client) {
	if client.surface.get_untracked() != Section::Work {
		client.section.set(Section::Chat);
	} else {
		client.section.set(Section::Work);
	}
}

pub(crate) fn reveal_work() {
	prelude::global::<Panels>().update(|p| p.dock_expanded = false);
}

/// A floating inspector must not cover the request the user just opened.
pub(crate) fn reveal_body(width: f32) {
	prelude::global::<NarrowPreview>().set(NarrowPreview(false));

	prelude::global::<Panels>().update(|p| {
		p.expanded = false;
		p.dock_expanded = false;

		if p.right_slot(width, false) == 0. {
			p.show_right = false;
		}
	});
}

pub(crate) fn reveal_request(client: Client, chat: String) {
	let width = element::window().width.0;

	prelude::batch(|| {
		client.open(chat);

		panes::select_surface(false);

		reveal_body(width);
	});
}

pub(crate) fn reveal_pending(in_work: bool, width: f32) {
	panes::select_surface(in_work);
	work::reset_inspector();

	if in_work {
		// Work shows pending items in the list. Chats use the inspector.
		reveal_body(width);
	} else {
		reveal_work();
		examine_graph();
	}
}

pub(crate) fn toggle_overview(client: Client) {
	panel_surface(client);

	prelude::global::<Panels>().update(|p| {
		p.expanded = false;

		p.show_right = !p.show_right
	})
}

pub(crate) fn dock_expanded() -> bool {
	prelude::global::<Panels>().get().dock_expanded
}

pub(crate) fn expand_dock() {
	prelude::global::<Panels>().update(|p| {
		p.expanded = false;
		p.show_bottom = true;
		p.dock_expanded = !p.dock_expanded;
	})
}

pub(crate) fn show_graph(client: Client) {
	panel_surface(client);

	prelude::global::<NarrowPreview>().set(NarrowPreview(false));

	prelude::global::<Panels>().update(|p| {
		p.expanded = false;
		p.show_bottom = true;
		p.dock_expanded = true;
	});
}

pub(crate) fn examine_graph() {
	prelude::global::<NarrowPreview>().set(NarrowPreview(false));

	prelude::global::<Panels>().update(|p| {
		p.expanded = false;
		p.show_right = true;
	})
}

pub(crate) fn toggle_dock(client: Client) {
	panel_surface(client);

	prelude::global::<Panels>().update(|p| {
		p.expanded = false;
		p.dock_expanded = false;

		p.show_bottom = !p.show_bottom
	})
}

fn reduced() -> bool {
	settings::reduced_motion()
}

fn motion() -> f32 {
	if reduced() { 0. } else { MOTION as f32 }
}

fn window_attributes(kind: Material, clear: bool) -> WindowAttributes {
	let mut title = TitleBarOptions::default();

	title.style = TitleBarStyle::Hidden;
	title.height = Some(prelude::px(40.));
	title.controls_offset = Some(prelude::point(prelude::px(13.), prelude::px(13.)));

	let mut attributes = WindowAttributes::default();

	attributes.title_bar = Some(title);
	attributes.min_size = Some(Some(prelude::size(prelude::px(480.), prelude::px(360.))));
	// Clear must sample the desktop directly. A second material can turn it opaque.
	// Regular diffuses content behind the window to keep background text unreadable.
	attributes.transparent = Some(true);
	attributes.backdrop = Some(if kind == Material::LiquidGlass && !clear {
		Backdrop::Sidebar
	} else {
		Backdrop::None
	});
	attributes.close_on_press = Some(false);

	attributes
}

fn is_settings(section: Section) -> bool {
	matches!(section, Section::Settings | Section::Accounts)
}

fn settings_dialog(client: Client) -> impl IntoElement {
	settings::mount_grok();

	prelude::when(
		move || is_settings(client.section.get()),
		move || {
			dialog(
				"Settings",
				Dialog::Settings,
				move || close_settings(client),
				settings::panel(client),
			)
		},
	)
}

fn bind_preview(
	client: Client,
	preview: Signal<bool>,
	hovering: Signal<bool>,
	docked: Memo<bool>,
	expanded: Memo<bool>,
) {
	let pinned = prelude::global::<NarrowPreview>();

	prelude::on_key("escape", move |_| {
		if !is_settings(client.section.get_untracked()) && !islands::dismiss() {
			if expanded.get_untracked() {
				toggle_chat_expansion(client);
			}

			pinned.set(NarrowPreview(false));
			preview.set(false);
		}
	});

	prelude::effect(move || {
		let collapsed = client.collapsed.get();

		settings::preference("SidebarCollapsed", Some(if collapsed { "true" } else { "false" }));
	});

	prelude::effect(move || {
		// Entering the full sidebar must not count as hovering the rail that
		// replaces it when an inspector opens in a tiled window.
		docked.get();
		client.collapsed.get();
		pinned.set(NarrowPreview(false));
		preview.set(false);
		hovering.set(false);
	});
	prelude::effect(move || {
		if hovering.get() && !docked.get() {
			prelude::set_timeout(HOVER_DELAY, move || {
				if hovering.get_untracked() && !docked.get_untracked() {
					preview.set(true)
				}
			});
		} else {
			preview.set(false)
		}
	});
}

// Closing releases the layout slot immediately. Keep the glass finish until the
// visible panel reaches its resting edge, including during a reversed transition.
fn floating_finish(
	open: Memo<bool>,
	floating: impl Fn() -> bool + 'static,
	width: Signal<f32>,
	base: f32,
) -> Signal<bool> {
	let finish = prelude::signal(false);

	prelude::effect(move || {
		if open.get() {
			finish.set(floating());
		} else if width.get() <= base {
			finish.set(false);
		}
	});

	finish
}

fn navigation(
	client: Client,
	sidebar_width: Signal<f32>,
	finish: Signal<bool>,
	hovering: Signal<bool>,
	left: impl Fn() -> f32 + Copy + 'static,
) -> View {
	overlay::floating_panel(move || finish.get())
		.absolute()
		.top(prelude::px(4.))
		.bottom(prelude::px(8.))
		.left(prelude::px(8.))
		.rounded(prelude::px(Overlay::Panel.radius()))
		.w(move || prelude::px(sidebar_width.get()))
		.overflow_hidden()
		.on_mouse_up(|_: &MouseEvent| panes::focus(Some(Pane::Navigation)))
		.on_mouse_enter(move |_: &MouseEvent| hovering.set(true))
		.on_mouse_leave(move |_: &MouseEvent| hovering.set(false))
		.child(prelude::dynamic(move || {
			let v = view().absolute().inset_0().rounded(prelude::px(Overlay::Panel.radius()));

			if finish.get() {
				overlay::backdrop(v)
			} else {
				v.bg(prelude::rgba(if prelude::dark() { 0xffffff07 } else { 0x38405109 }))
			}
		}))
		.child(view().h_full().w(move || prelude::px(left())).child(sidebar::panel(
			client,
			prelude::computed(move || {
				((sidebar_width.get() - RAIL) / (left() - RAIL)).clamp(0., 1.)
			}),
		)))
}

fn shell(client: Client) -> View {
	bind_shell(client);

	let preview = prelude::signal(false);
	let hovering = prelude::signal(false);
	let panels = prelude::global::<Panels>();
	let width = move || element::window().width.0;
	let left = move || panels.get().left.min(width() - 16.);
	let has_panels =
		prelude::computed(move || matches!(client.surface.get(), Section::Chat | Section::Work));
	let narrow = prelude::computed(move || panels.get().narrow(width(), has_panels.get()));
	let expanded =
		prelude::computed(move || client.surface.get() == Section::Chat && chat_expanded());
	let pinned = prelude::global::<NarrowPreview>();
	let docked = prelude::computed(move || !client.collapsed.get() && !narrow.get());
	let right = prelude::computed(move || {
		let forced = narrow.get() && pinned.get().0 && !preview.get();

		!expanded.get()
			&& has_panels.get()
			&& panels.get().show_right
			&& !(forced && panels.get().right_slot(width(), docked.get()) == 0.)
	});

	timeline::install_outline();
	overview::install(client, right);

	let right_slot = prelude::computed(move || {
		if right.get() { panels.get().right_slot(width(), docked.get()) } else { 0. }
	});
	let floating = prelude::computed(move || preview.get() || (narrow.get() && pinned.get().0));
	let open = prelude::computed(move || docked.get() || floating.get());

	bind_preview(client, preview, hovering, docked, expanded);

	let sidebar_width = panes::extent(move || {
		if expanded.get() {
			0.
		} else if open.get() {
			left()
		} else {
			RAIL
		}
	});
	let left_slot = panes::extent(move || {
		if expanded.get() {
			8.
		} else if docked.get() {
			left() + 16.
		} else {
			RAIL + 16.
		}
	});
	let right_width =
		panes::extent(move || if right.get() { panels.get().overview_width(width()) } else { 0. });
	let right_reserve = panes::extent(move || right_slot.get() + 8.);
	let slots =
		prelude::computed(move || panes::reserved(width(), left_slot.get(), right_reserve.get()));
	let left_space = prelude::computed(move || slots.get().0);
	let right_space = prelude::computed(move || slots.get().1);
	let compact = prelude::computed(move || !open.get() && sidebar_width.get() <= RAIL);

	prelude::effect(move || client.compact.set(compact.get()));

	let toggle = move || toggle_sidebar(client);
	let finish =
		floating_finish(open, move || floating.get() && !docked.get(), sidebar_width, RAIL);
	let panel = navigation(client, sidebar_width, finish, hovering, left);
	let arrival = Arrival::new(true, move || {
		client.snapshot.with(Option::is_none)
			&& (client.connecting.get() || client.connected.get())
			&& client.connection_error.with(Option::is_none)
			&& client.workspace_issue.with(Option::is_none)
	});
	let content = destination(client, left_space, right_space);
	let collaboration = inspector(client, right, right_slot, right_width);

	view()
		.size_full()
		.font_family(settings::font_family)
		.text_size(prelude::px(12.5))
		.line_height(prelude::px(19.))
		.text_color(|| prelude::rgb(settings::ink()))
		.relative()
		.overflow_hidden()
		.child(backdrop())
		.child(
			arrival.reveal(
				view().flex_1().min_h_0().child(header(client, toggle)).child(
					view()
						.flex_row()
						.flex_1()
						.min_h_0()
						.relative()
						.child(content)
						.child(collaboration)
						.child(prelude::when(
							move || right.get(),
							move || panes::divider(Pane::Collaboration, right_width),
						))
						.child(panel)
						.child(prelude::when(
							move || !expanded.get() && docked.get(),
							move || panes::divider(Pane::Navigation, sidebar_width),
						)),
				),
			),
		)
		.child(arrival.feedback())
		.child(settings_dialog(client))
		.child(sidebar::search(client))
		.child(keep::dialog(client))
}

fn bind_shell(client: Client) {
	islands::install(client);
	panes::bind(client);
	menu::search_keys(client);
	prelude::on_key("mod+2", move |_| {
		client.search.set(false);

		client.section.set(Section::Chat)
	});
	settings::observe_recaps(client);

	prelude::effect(move || {
		let selected = client.section.get();

		if !is_settings(selected) && client.surface.get_untracked() != selected {
			client.surface.set(selected);
		}
	});
}

fn destination(client: Client, left_space: Memo<f32>, right_space: Memo<f32>) -> View {
	view()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.ml(move || prelude::px(left_space.get()))
		.mr(move || prelude::px(right_space.get()))
		.child(prelude::when(
			move || client.surface.get() != Section::Chat && voice::in_background(client),
			move || voice::background_controls(client),
		))
		.child(prelude::dynamic(move || {
			let section = client.surface.get();

			if section == Section::Chat
				&& let Some(reader) = client.browser.reader(client)
			{
				return reader;
			}

			prelude::untracked(move || match section {
				Section::Chat | Section::Work =>
					split(client, section, left_space, right_space).into_element(),
				section => work::panel(client, section).into_element(),
			})
		}))
}

fn inspector(
	client: Client,
	right: Memo<bool>,
	right_slot: Memo<f32>,
	right_width: Signal<f32>,
) -> View {
	let panels = prelude::global::<Panels>();
	let width = move || element::window().width.0;
	let finish = floating_finish(right, move || right_slot.get() == 0., right_width, 0.);

	overlay::floating_panel(move || finish.get())
		.absolute()
		.top(prelude::px(4.))
		.bottom(prelude::px(8.))
		.right(prelude::px(8.))
		.w(move || prelude::px(right_width.get()))
		.rounded(prelude::px(Overlay::Panel.radius()))
		.overflow_hidden()
		.child(prelude::when(
			move || right.get() || right_width.get() > 0.,
			move || {
				view()
					.h_full()
					.w(move || prelude::px(panels.get().overview_width(width())))
					.child(prelude::dynamic(move || {
						let surface = view()
							.absolute()
							.inset_0()
							.rounded(prelude::px(Overlay::Panel.radius()));

						if finish.get() {
							overlay::backdrop(surface)
						} else {
							surface.bg(prelude::rgba(if prelude::dark() {
								0xffffff09
							} else {
								0x38405109
							}))
						}
					}))
					.on_mouse_up(|_: &MouseEvent| panes::focus(Some(Pane::Collaboration)))
					.child(work::inspector(client))
			},
		))
}

fn work_progress(
	client: Client,
	progress: Signal<f32>,
	progress_height: Signal<f32>,
) -> impl IntoElement {
	// Opening the graph unmounts the panel, but does not change the user's choice.
	let progress_expanded = prelude::signal(false);

	prelude::when(
		move || progress.get() > 0.,
		move || {
			view()
				.flex_none()
				.overflow_hidden()
				.max_h(move || {
					if progress.get() < 1. {
						prelude::px(progress_height.get() * progress.get())
					} else {
						element::window().height
					}
				})
				.child(
					view()
						.flex_none()
						.items_center()
						.px(prelude::px(16.))
						.on_layout(move |b: &Bounds<Points>| progress_height.set(b.size.height.0))
						.child(islands::progress(client, progress_expanded)),
				)
		},
	)
}

fn start_space(client: Client, empty: Memo<bool>, docked: Memo<bool>) -> Signal<f32> {
	// Share one native editor between the start screen and the conversation.
	// A flexible spacer yields to a long draft, the Dock and the first reply.
	panes::extent(move || {
		if empty.get()
			&& !docked.get()
			&& client.connection_error.with(Option::is_none)
			&& client.task_reply.with(Option::is_none)
		{
			1.
		} else {
			0.
		}
	})
}

fn split(client: Client, section: Section, left: Memo<f32>, right: Memo<f32>) -> View {
	let panels = prelude::global::<Panels>();
	let docked = prelude::computed(move || dock_visible(client));
	let clearance = prelude::signal(if section == Section::Work { 0. } else { 108_f32 });
	let progress_height = prelude::signal(0_f32);
	let request_height = prelude::signal(0_f32);
	let bottom = move || {
		panes::dock_height(
			element::window().height.0,
			panels.get().bottom,
			clearance.get()
				+ if docked.get() { 0. } else { progress_height.get() }
				+ request_height.get(),
		)
	};
	let available = prelude::signal(0_f32);
	let full = prelude::computed(move || docked.get() && dock_expanded());
	let dock_size = move || {
		if full.get() {
			(available.get() - clearance.get() - request_height.get()).max(0.)
		} else {
			bottom()
		}
	};
	let dock_height = panes::extent(move || if docked.get() { dock_size() } else { 0. });
	let frame = view()
		.flex_1()
		.min_w_0()
		.min_h_0()
		.rounded(prelude::px(16.))
		.overflow_hidden()
		.bg(split_background)
		.on_layout(move |bounds: &Bounds<Points>| available.set(bounds.size.height.0))
		.child(
			view()
				.flex_none()
				.relative()
				.overflow_hidden()
				.h(move || prelude::px(dock_height.get()))
				.child(prelude::when(
					move || docked.get() || dock_height.get() > 0.,
					move || {
						view()
							.w_full()
							.flex_none()
							.h(move || prelude::px(dock_size()))
							.pt(prelude::px(4.))
							.pb(move || prelude::px(if full.get() { 0. } else { 4. }))
							.on_mouse_up(|_: &MouseEvent| panes::focus(Some(Pane::Dock)))
							.child(work::dock(client))
					},
				))
				.child(prelude::when(
					move || !full.get(),
					move || panes::divider(Pane::Dock, dock_height),
				)),
		);
	let reader = view()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.overflow_hidden()
		.accessibility_elements_hidden(full)
		.on_mouse_up(|_: &MouseEvent| panes::focus(None));

	if section == Section::Work {
		return frame.child(reader.child(work::panel(client, section)));
	}

	let offset = prelude::computed(move || {
		panes::column_inset(element::window().width.0, left.get(), right.get())
	});
	let empty = prelude::computed(move || composer::empty(client));
	let start_space = start_space(client, empty, docked);
	// Clip progress as the Dock opens. Hiding it first would briefly grow the
	// list, putting a reader near the end back into automatic end following.
	let progress = panes::extent(move || if docked.get() { 0. } else { 1. });
	let column = move || {
		view()
			.min_w_0()
			.mr(move || prelude::px(offset.get().max(0.)))
			.ml(move || prelude::px((-offset.get()).max(0.)))
	};

	frame
		.child(
			reader.child(tabs::panel(client)).child(
				view().flex_1().min_h_0().overflow_hidden().child(
					prelude::when(
						move || empty.get(),
						move || column().flex_1().child(composer::welcome(client)),
					)
					.otherwise(move || timeline::panel(client, offset)),
				),
			),
		)
		.child(
			column()
				.flex_none()
				.on_mouse_up(|_: &MouseEvent| panes::focus(None))
				.child(
					view()
						.flex_none()
						.on_layout(move |b: &Bounds<Points>| request_height.set(b.size.height.0))
						.child(requests::panel(client))
						.child(prompt::panel(client)),
				)
				.child(work_progress(client, progress, progress_height))
				.child(
					view()
						.flex_none()
						.on_layout(move |b: &Bounds<Points>| clearance.set(b.size.height.0))
						.child(composer::panel(client)),
				),
		)
		.child(view().h(prelude::px(0.)).flex_grow(move || start_space.get()))
}

fn split_background() -> Rgba {
	let colors = settings::palette();

	match settings::window_material() {
		Material::Thin if prelude::dark() && colors.canvas == 0x141a24 =>
			prelude::rgba(colors.content_material),
		Material::Thin if prelude::dark() => prelude::rgba(0xffffff06),
		Material::Thin => prelude::rgba(colors.surface_overlay_material).alpha(0.69),
		Material::LiquidGlass => prelude::rgba(0),
		Material::ClassicGlass => prelude::rgba(colors.agent_chat_overlay).alpha(14. / 255.),
	}
}

fn toolbar_icon(label: &'static str, selected: impl Fn() -> bool + Copy + 'static) -> View {
	view()
		.flex_none()
		.size(prelude::px(24.))
		.items_center()
		.justify_center()
		.role(AccessibilityRole::Button)
		.label(label)
		.focusable(true)
		.cursor_pointer()
		.rounded(prelude::px(5.))
		.transition_colors()
		.duration(motion)
		.ease_out()
		.bg(move || prelude::rgba(if selected() { settings::accent_fill(0x24) } else { 0 }))
		.hover(|s| {
			s.bg(move || {
				prelude::rgba(if selected() {
					settings::accent_fill(0x38)
				} else {
					settings::palette().pressed_fill()
				})
			})
		})
		.active(|s| s.bg(|| prelude::rgba(settings::accent_fill(0x4a))))
		.focus_visible(|s| s.bg(|| prelude::rgba(settings::accent_fill(0x48))))
}

fn group() -> View {
	view()
		.h(prelude::px(28.))
		.flex_none()
		.flex_row()
		.items_center()
		.px(prelude::px(5.))
		.gap(prelude::px(4.))
}

fn new_chat_button(client: Client) -> impl IntoElement {
	prelude::dynamic(move || {
		let key = settings::shortcut_label("mod+n");
		let hint = if key.is_empty() { "New chat".into() } else { format!("New chat ({key})") };

		toolbar_icon("New chat", || false)
			.test_id("navigation-create-chat")
			.tooltip(overlay::hint(hint))
			.child(crate::icon("new-chat", 16., settings::muted))
			.on_press(move || client.new_chat_here())
	})
}

fn header(client: Client, toggle: impl Fn() + 'static) -> View {
	let enabled = |can: Signal<bool>| move || if can.get() { 1. } else { 0.25_f32 };
	let status = prelude::signal(false);
	let panels = prelude::global::<Panels>();
	let navigation = move || !chat_expanded() && !client.compact.get();
	let graph = move || !chat_expanded() && panels.get().show_bottom;
	let collaboration = move || !chat_expanded() && panels.get().show_right;

	view()
		.h(prelude::px(40.))
		.flex_none()
		.flex_row()
		.items_center()
		.pl(prelude::px(4.))
		.pr(prelude::px(8.))
		.window_drag(true)
		.z_index(20)
		.child(
			group()
				.pl(prelude::px(79.))
				.gap(prelude::px(0.))
				.child(
					tile("sidebar", "Toggle sidebar", navigation, toggle)
						.mr(prelude::px(6.))
						.accessibility_state(move || AccessibilityState {
							expanded: Some(navigation()),
							..Default::default()
						}),
				)
				.child(
					tile("back", "Back", || false, move || client.travel(false))
						.opacity(move || if client.back_available() { 1. } else { 0.25_f32 }),
				)
				.child(
					tile("forward", "Forward", || false, move || client.travel(true))
						.opacity(enabled(client.can_forward))
						.mr(prelude::px(6.)),
				)
				.child(new_chat_button(client)),
		)
		.child(
			// Measure the slot in the full-width title bar, including asymmetric controls.
			islands::title(client)
				.ml(prelude::px(12.))
				.mr(|| prelude::px((element::window().width.0 - 508.).clamp(12., 77.))),
		)
		.child(
			group()
				.child(
					tile("graph", "Toggle Agents Dock (⌘J)", graph, move || toggle_dock(client))
						.accessibility_state(move || AccessibilityState {
							expanded: Some(graph()),
							..Default::default()
						}),
				)
				.child(
					tile("agents", "Toggle overview (⌘B)", collaboration, move || {
						toggle_overview(client)
					})
					.accessibility_state(move || AccessibilityState {
						expanded: Some(collaboration()),
						..Default::default()
					}),
				)
				.child(
					view()
						.w(prelude::px(1.))
						.h(prelude::px(12.))
						.bg(|| prelude::rgba(settings::ink() << 8 | 0x29)),
				)
				.child(status::panel(client, status))
				.child(tile(
					"settings",
					"Open settings",
					move || is_settings(client.section.get()),
					move || {
						if is_settings(client.section.get_untracked()) {
							close_settings(client)
						} else {
							settings::open_general(client)
						}
					},
				)),
		)
}

#[cfg(test)]
mod tests {
	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		desktop::Backdrop,
		element::Root,
		prelude::{self, Component, IntoElement, NoEvent, ParentElement as _, Scope},
	};

	use crate::{settings::Material, workspace};

	struct ToolbarFixture;
	impl Component for ToolbarFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			workspace::group()
				.child(workspace::toolbar_button("Back", || false))
				.child(workspace::toolbar_button("Dock", || true))
		}
	}

	#[test]
	fn toolbar_groups_leave_the_window_visible_behind_unselected_buttons() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(480.), prelude::px(40.)));

		core.mount_root(&Root::new::<ToolbarFixture>(|| ()));

		let frame = core.commit().expect("toolbar");
		let fills = frame
			.items
			.iter()
			.filter_map(|item| match item {
				MountItem::ViewStyle { style, .. } if style.background_color.0 & 0xff != 0 =>
					Some(style.background_color.0),
				_ => None,
			})
			.collect::<Vec<_>>();

		assert_eq!(fills.len(), 1, "Only the selected button has a background.");
		assert!(fills[0] & 0xff < 0xff);
	}

	#[test]
	fn only_regular_glass_adds_a_diffusing_backdrop() {
		for kind in [Material::LiquidGlass, Material::ClassicGlass, Material::Thin] {
			let attributes = workspace::window_attributes(kind, false);

			assert_eq!(attributes.transparent, Some(true));
			assert_eq!(
				attributes.backdrop,
				Some(if kind == Material::LiquidGlass {
					Backdrop::Sidebar
				} else {
					Backdrop::None
				})
			);

			let clear = workspace::window_attributes(kind, true);

			assert_eq!(clear.transparent, Some(true));
			assert_eq!(clear.backdrop, Some(Backdrop::None));
		}
	}
}
