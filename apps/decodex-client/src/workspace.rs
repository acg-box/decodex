//! The workspace is one retained NSH window. Geometry changes clip the existing sidebar.
mod panes;
use panes::{Pane, Panels, divider, extent};
use std::time::Duration;

use nsh_core::{
	GlassEffect,
	desktop::{TitleBarOptions, TitleBarStyle, WindowAttributes},
	element::desktop,
	prelude::{
		AccessibilityRole, Accessible, Element, Interactive, IntoElement, MacOsBackdrop,
		MacOsBackdropBlending, MacOsBackdropMaterial, Memo, MouseEvent, ParentElement, Signal,
		Styled, View, computed, dark, dynamic, effect, global, on_key, px, rgb, rgba, set_timeout,
		signal, size, text, untracked, view, when,
	},
};

use crate::{
	Client, Section, composer, icon, islands, requests,
	settings::{self, Material},
	sidebar, startup, tabs, timeline, work,
};

const RAIL: f32 = 40.;

const MOTION: u64 = 200;

pub(crate) fn material(surface: View, kind: Material, clear: bool) -> View {
	let mut fallback = MacOsBackdrop::default();
	fallback.material = match kind {
		Material::Thin => MacOsBackdropMaterial::Sidebar,
		_ => MacOsBackdropMaterial::Popover,
	};
	// Explicit macOS backdrops take precedence over NSGlassEffectView in NSH.
	match kind {
		Material::LiquidGlass => surface.backdrop_blur(px(20.)).glass_effect(if clear {
			GlassEffect::Clear
		} else {
			GlassEffect::Regular
		}),
		_ => surface.macos_backdrop(Some(fallback)),
	}
}

fn reduced() -> bool {
	settings::reduced_motion()
}
fn motion() -> f32 {
	if reduced() { 0. } else { MOTION as f32 }
}

pub(crate) fn window(client: Client) -> impl IntoElement {
	let mut title = TitleBarOptions::default();
	title.style = TitleBarStyle::Hidden;
	title.height = Some(px(40.));
	let mut attributes = WindowAttributes::default();
	attributes.title_bar = Some(title);
	attributes.min_size = Some(Some(size(px(480.), px(360.))));
	attributes.transparent = Some(true);
	desktop::window()
		.id("workspace")
		.title("Decodex".to_owned())
		.default_size(size(px(1280.), px(850.)))
		.restore_bounds(std::env::var_os("DECODEX_CLIENT_PROFILE").is_none())
		.attributes(attributes)
		.open(client.visible)
		.on_open_change(move |e| {
			client.visible.set(e.open);
			if !e.open {
				composer::voice::stop(client);
				client.window.replace(None);
			}
		})
		.content(move || {
			client.window.replace(Some(desktop::current_window()));
			shell(client)
		})
}

#[derive(Clone, Default)]
struct NarrowPreview(bool);

pub(crate) fn apply_panel_defaults(sidebar: u16, dock: u16) {
	global::<Panels>().update(|p| {
		p.left = f32::from(sidebar.clamp(160, 480));
		p.right = p.left;
		p.bottom = f32::from(dock.clamp(120, 480));
	});
}

pub(crate) fn chat_expanded() -> bool {
	global::<Panels>().get().expanded
}

pub(crate) fn toggle_chat_expansion(client: Client) {
	if client.section.get_untracked() == Section::Chat {
		global::<Panels>().update(|p| p.expanded = !p.expanded)
	}
}

pub(crate) fn toggle_sidebar(client: Client) {
	if global::<Panels>().get_untracked().expanded {
		global::<Panels>().update(|p| p.expanded = false);
		client.collapsed.set(false);
		return;
	}
	if client
		.window
		.get()
		.and_then(|w| w.state())
		.is_some_and(|s| global::<Panels>().get_untracked().narrow(s.content_bounds.size.width.0))
	{
		global::<NarrowPreview>().update(|v| v.0 = !v.0);
	} else {
		client.collapsed.update(|value| *value = !*value);
	}
}

fn shell(client: Client) -> View {
	let preview = signal(false);
	let hovering = signal(false);
	let panels = global::<Panels>();
	let width = move || nsh_core::element::window().width.0;
	let left = move || panels.get().left.min(width() - 16.);
	let narrow = computed(move || panels.get().narrow(width()));
	let expanded = computed(move || client.section.get() == Section::Chat && chat_expanded());
	let right = computed(move || {
		!expanded.get() && client.section.get() == Section::Chat && panels.get().show_right
	});

	let docked = computed(move || !client.collapsed.get() && !narrow.get());
	let pinned = global::<NarrowPreview>();
	let right_slot =
		computed(
			move || if right.get() { panels.get().right_slot(width(), docked.get()) } else { 0. },
		);
	let floating = computed(move || preview.get() || (narrow.get() && pinned.get().0));
	let open = computed(move || docked.get() || floating.get());
	on_key("escape", move |_| {
		if !islands::dismiss() {
			if expanded.get_untracked() {
				toggle_chat_expansion(client);
			}
			pinned.set(NarrowPreview(false));
			preview.set(false);
		}
	});
	effect(move || {
		let collapsed = client.collapsed.get();
		settings::preference("SidebarCollapsed", Some(if collapsed { "true" } else { "false" }));
		preview.set(false);
		hovering.set(false);
	});
	effect(move || {
		if hovering.get() && !docked.get() {
			set_timeout(Duration::from_millis(80), move || {
				if hovering.get_untracked() && !docked.get_untracked() {
					preview.set(true)
				}
			});
		} else {
			preview.set(false)
		}
	});
	let sidebar_width = extent(move || {
		if expanded.get() {
			0.
		} else if open.get() {
			left()
		} else {
			RAIL
		}
	});
	let left_space = extent(move || {
		if expanded.get() {
			8.
		} else if docked.get() {
			left() + 16.
		} else {
			RAIL + 16.
		}
	});
	let right_width =
		extent(move || if right.get() { panels.get().right.min(width() - 16.) } else { 0. });
	let right_space = extent(move || right_slot.get() + 8.);
	let compact = computed(move || !open.get() && sidebar_width.get() <= RAIL);
	effect(move || client.compact.set(compact.get()));
	let toggle = move || toggle_sidebar(client);
	let panel = view()
		.absolute()
		.top(px(4.))
		.bottom(px(8.))
		.left(px(8.))
		.rounded(px(16.))
		.w(move || px(sidebar_width.get()))
		.overflow_hidden()
		.on_mouse_enter(move |_: &MouseEvent| hovering.set(true))
		.on_mouse_leave(move |_: &MouseEvent| hovering.set(false))
		.child(dynamic(move || {
			let overlay = floating.get() && !docked.get();
			let v = view().absolute().inset_0().rounded(px(16.));
			if overlay {
				material(v, settings::overlay_material(), settings::overlay_clear_glass())
			} else {
				v.bg(rgba(if dark() { 0x19212d90 } else { 0xf0f2f658 }))
			}
		}))
		.child(
			view()
				.h_full()
				.w(move || px(if client.compact.get() { RAIL } else { left() }))
				.child(sidebar::panel(client)),
		);

	let content = destination(client, left_space, right_space);
	let collaboration = inspector(client, right, right_slot, right_width);
	view()
		.size_full()
		.font_family(settings::font_family)
		.text_color(|| rgb(settings::ink()))
		.relative()
		.overflow_hidden()
		.on_mouse_move(panes::track_drag)
		.child(backdrop())
		.child(header(client, toggle))
		.child(
			view()
				.flex_row()
				.flex_1()
				.min_h_0()
				.relative()
				.child(content)
				.child(collaboration)
				.child(when(move || right.get(), || divider(Pane::Collaboration)))
				.child(panel)
				.child(when(move || !expanded.get() && docked.get(), || divider(Pane::Navigation))),
		)
		.child(sidebar::search(client))
}

fn destination(client: Client, left_space: Signal<f32>, right_space: Signal<f32>) -> View {
	view()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.ml(move || px(left_space.get()))
		.mr(move || px(right_space.get()))
		.child(alerts(client))
		.child(when(
			move || client.section.get() != Section::Chat && composer::voice::in_background(client),
			move || composer::voice::background_controls(client),
		))
		.child(dynamic(move || {
			let section = client.section.get();
			untracked(move || match section {
				Section::Chat => chat(client).into_element(),
				Section::Settings | Section::Accounts => settings::panel(client).into_element(),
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
	let panels = global::<Panels>();
	let width = move || nsh_core::element::window().width.0;
	view()
		.absolute()
		.top(px(4.))
		.bottom(px(8.))
		.right(px(8.))
		.w(move || px(right_width.get()))
		.rounded(px(16.))
		.overflow_hidden()
		.child(when(
			move || right.get() || right_width.get() > 0.,
			move || {
				view()
					.h_full()
					.w(move || px(panels.get().right.min(width() - 16.)))
					.child(dynamic(move || {
						let surface = view().absolute().inset_0().rounded(px(16.));
						if right_slot.get() == 0. {
							material(
								surface,
								settings::overlay_material(),
								settings::overlay_clear_glass(),
							)
						} else {
							surface.bg(rgba(if dark() { 0xffffff09 } else { 0x38405109 }))
						}
					}))
					.child(work::collaboration(client))
			},
		))
}

fn backdrop() -> View {
	view()
		.absolute()
		.inset_0()
		.child(dynamic(|| {
			let mut backdrop = MacOsBackdrop::default();
			backdrop.material = MacOsBackdropMaterial::WindowBackground;
			backdrop.blending = MacOsBackdropBlending::BehindWindow;
			let v = view().absolute().inset_0();
			match settings::window_material() {
				Material::LiquidGlass =>
					v.backdrop_blur(px(20.)).glass_effect(if settings::clear_glass() {
						GlassEffect::Clear
					} else {
						GlassEffect::Regular
					}),
				Material::Thin => {
					backdrop.material = MacOsBackdropMaterial::Sidebar;
					v.macos_backdrop(Some(backdrop))
				},
				Material::ClassicGlass => v.macos_backdrop(Some(backdrop)),
			}
		}))
		.child(view().absolute().inset_0().bg(|| {
			let color = match settings::canvas() {
				0x141a24 => 0x181e29,
				0xf6f7f9 | 0xf5f6f9 => 0xeef1f6,
				color => color,
			};
			let alpha = if dark() { 0xb0 } else { 0x59 };
			rgba(color << 8 | alpha)
		}))
}

fn chat(client: Client) -> View {
	let empty = computed(move || composer::empty(client));
	let panels = global::<Panels>();
	let docked = computed(move || panels.get().show_bottom && !chat_expanded());
	let bottom =
		move || panels.get().bottom.min((nsh_core::element::window().height.0 - 260.).max(96.));
	let dock_height = extent(move || if docked.get() { bottom() + 16. } else { 0. });
	view()
		.flex_1()
		.min_w_0()
		.min_h_0()
		.child(tabs::panel(client))
		.child(
			when(move || empty.get(), move || composer::welcome(client))
				.otherwise(move || timeline::panel(client)),
		)
		.child(requests::panel(client))
		.child(islands::progress(client))
		.child(composer::panel(client))
		.child(
			view()
				.flex_none()
				.relative()
				.overflow_hidden()
				.h(move || px(dock_height.get()))
				.child(when(
					move || docked.get() || dock_height.get() > 0.,
					move || {
						view()
							.w_full()
							.h(move || px(bottom()))
							.mt(px(8.))
							.rounded(px(16.))
							.bg(|| rgba(if dark() { 0xffffff09 } else { 0x38405109 }))
							.child(work::dock(client))
					},
				))
				.child(divider(Pane::Dock)),
		)
}

fn tile(name: &'static str, label: &'static str, click: impl Fn() + 'static) -> View {
	view()
		.w(px(24.))
		.h(px(24.))
		.items_center()
		.justify_center()
		.role(AccessibilityRole::Button)
		.label(label)
		.focusable(true)
		.tooltip(view().px(px(8.)).py(px(6.)).child(text(label).text_size(px(12.))))
		.cursor_pointer()
		.rounded(px(6.))
		.transition_colors()
		.duration(motion)
		.ease_out()
		.hover(|v| v.bg(rgba(0x8897ad35)))
		.focus_visible(|v| v.bg(rgba(0x719bdf60)))
		.child(dynamic(move || icon(name, 14., settings::muted())))
		.on_press(click)
}

fn group() -> View {
	view()
		.h(px(28.))
		.flex_none()
		.flex_row()
		.items_center()
		.px(px(4.))
		.gap(px(4.))
		.rounded(px(8.))
		.bg(|| rgba(if dark() { 0x1c2431ff } else { 0xf0f2f6ff }))
		.border(px(0.5))
		.border_color(rgba(0x80889830))
}

pub(crate) fn toggle_collaboration(client: Client) {
	client.section.set(Section::Chat);
	global::<Panels>().update(|p| {
		p.expanded = false;
		p.show_right = !p.show_right
	})
}

pub(crate) fn toggle_dock(client: Client) {
	client.section.set(Section::Chat);
	global::<Panels>().update(|p| {
		p.expanded = false;
		p.show_bottom = !p.show_bottom
	})
}

fn header(client: Client, toggle: impl Fn() + 'static) -> View {
	let enabled = |can: Signal<bool>| move || if can.get() { 1. } else { 0.35_f32 };
	let status = signal(false);
	view()
		.h(px(40.))
		.flex_none()
		.flex_row()
		.items_center()
		.pl(px(78.))
		.pr(px(10.))
		.window_drag(true)
		.z_index(20)
		.child(
			group()
				.child(tile("sidebar", "Toggle sidebar", toggle))
				.child(
					tile("back", "Back", move || client.travel(false))
						.opacity(move || if client.back_available() { 1. } else { 0.35_f32 }),
				)
				.child(
					tile("forward", "Forward", move || client.travel(true))
						.opacity(enabled(client.can_forward)),
				),
		)
		.child(islands::title(client))
		.child(
			group()
				.child(tile("graph", "Toggle Dock", move || toggle_dock(client)))
				.child(tile("agents", "Toggle collaboration", move || toggle_collaboration(client)))
				.child(view().w(px(1.)).h(px(12.)).bg(rgba(0x80889860)))
				.child(islands::status::panel(client, status))
				.child(tile("settings", "Open settings", move || {
					if matches!(
						client.section.get_untracked(),
						Section::Settings | Section::Accounts
					) {
						client.section.set(Section::Chat)
					} else {
						settings::open_general(client)
					}
				})),
		)
}

fn alerts(client: Client) -> impl IntoElement {
	dynamic(move || {
		let offline = client.connection_error.get();
		let Some(message) = offline.clone().or_else(|| client.alert.get()) else { return view() };
		let install = message.starts_with(startup::INSTALL_CODEX);
		let mut banner = view()
			.flex_none()
			.flex_row()
			.items_center()
			.gap(px(8.))
			.m(px(8.))
			.p(px(8.))
			.rounded(px(10.))
			.bg(rgba(0xf3894c23))
			.child(text(message).selectable(true).flex_1().text_size(px(12.)));
		if offline.is_some() {
			banner = banner.child(
				view()
					.role(AccessibilityRole::Button)
					.focusable(true)
					.cursor_pointer()
					.child(
						text(if install { startup::INSTALL_CODEX } else { "Retry" })
							.text_size(px(12.)),
					)
					.on_press(move || client.connect(install)),
			);
		} else {
			banner = banner.child(tile("close", "Dismiss error", move || client.alert.set(None)))
		}
		banner
	})
}
