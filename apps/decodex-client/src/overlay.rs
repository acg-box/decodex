//! Decodex owns the visual hierarchy. NSH owns the material, placement and interaction.
use std::cell::Cell;

use nsh_base::{MenuElement, PopoverElement, PopoverEvent, SelectElement, TooltipElement};
use nsh_core::{
	element::{StyleRefinement, desktop},
	prelude::{
		self, Align, Element as _, IntoReactive, MacOsBackdrop, MacOsBackdropMaterial,
		MacOsViewProps, ParentElement as _, Placement, SharedString, Signal, Styled, View, view,
	},
};

use crate::{
	islands,
	settings::{self, Material},
	workspace,
};

// A selected row behind the glass can look like the focused choice. Indicate
// the keyboard target inside its bounds, without moving the label or checkmark.
const FOCUS_FILL: u8 = 0x35;
const FOCUS_EDGE: u8 = 0x99;

#[derive(Clone, Copy)]
pub(crate) enum Overlay {
	Dialog,
	Panel,
	Menu,
}
impl Overlay {
	pub(crate) const fn radius(self) -> f32 {
		match self {
			Self::Dialog => 22.,
			Self::Panel => 16.,
			Self::Menu => 12.,
		}
	}

	fn shadow<S>(self, surface: S) -> S
	where
		S: Styled,
	{
		match self {
			Self::Dialog => surface.shadow_lg(),
			Self::Panel => surface.shadow_md(),
			Self::Menu => surface.shadow_sm(),
		}
	}

	pub(crate) fn frame<S>(self, surface: S) -> S
	where
		S: Styled,
	{
		self.shadow(surface.rounded(prelude::px(self.radius())))
	}

	// The shadow stays outside the clip. Replacing the backdrop must not remount
	// a focused editor or make the text translucent in Soft Classic Glass.
	pub(crate) fn view(self) -> View {
		self.frame(view()).child(prelude::dynamic(move || {
			backdrop(view().absolute().inset_0().rounded(prelude::px(self.radius())))
		}))
	}
}

// A keyboard shortcut opens a modal without an outside press. NSH routes
// Escape to that modal, so release older anchored surfaces before it appears.
#[derive(Clone, Copy, Default)]
struct DialogOpened;

pub(crate) fn backdrop(surface: View) -> View {
	crate::material(surface, settings::overlay_material(), settings::overlay_clear_glass())
}

// Docked sidebars and collapsed activity pills share their window's elevation.
pub(crate) fn floating_panel(raised: impl Fn() -> bool + 'static) -> View {
	view().state_inline_style(move || {
		if raised() {
			Overlay::Panel.shadow(StyleRefinement::default()).into()
		} else {
			Default::default()
		}
	})
}

pub(crate) fn dismiss_on_window_blur(close: impl Fn() + 'static) {
	desktop::current_window().on_focus_change(move |focused| {
		if !focused && !desktop::window_state().is_some_and(|s| s.visible && s.focused) {
			close();
		}
	});
}

pub(crate) fn opening_dialog() {
	prelude::global::<DialogOpened>().set(DialogOpened);
	islands::dismiss();
}

pub(crate) fn dismiss_on_dialog<T>(open: Signal<T>)
where
	T: Default + 'static,
{
	let opened = prelude::global::<DialogOpened>();
	let listening = Cell::new(false);

	prelude::effect(move || {
		opened.get();

		if listening.replace(true) {
			open.set(T::default());
		}
	});
}

pub(crate) fn popover(open: Signal<bool>) -> PopoverElement {
	controlled_popover(open).open(move || Some(open.get())).on_open_change(
		move |event: &PopoverEvent| {
			if let PopoverEvent::OpenChange(value, _) = event {
				open.set(*value);
			}
		},
	)
}

pub(crate) fn controlled_popover<T>(open: Signal<T>) -> PopoverElement
where
	T: Default + 'static,
{
	dismiss_on_dialog(open);

	nsh_base::popover()
		.placement(Placement::Bottom)
		.align(Align::End)
		.margin(prelude::px(8.))
		.offset(prelude::px(4.))
		.popup_class(transition)
		.popup_starting_class(fade)
		.popup_ending_class(fade)
}

// NSH Select owns its popup. Use its public style and macOS props so typeahead,
// focus return and scrolling stay native, including after a preference change.
pub(crate) fn select(width: f32) -> SelectElement {
	nsh_base::select()
		.cover(false)
		.placement(Placement::Bottom)
		.align(Align::End)
		.offset(prelude::px(4.))
		.margin(prelude::px(8.))
		.popup_style(move |s| {
			Overlay::Menu.frame(s).min_w(prelude::px(width)).p(prelude::px(6.)).gap(prelude::px(6.))
		})
		.popup_macos(menu_backdrop)
		.popup_class(menu_class)
		.popup_starting_class(fade)
		.popup_ending_class(fade)
}

pub(crate) fn menu(open: Signal<bool>) -> MenuElement {
	dismiss_on_dialog(open);

	nsh_base::menu()
		.open(move || Some(open.get()))
		.on_open_change(move |event: &nsh_base::MenuEvent| {
			if let nsh_base::MenuEvent::OpenChange(value, _) = event {
				open.set(*value);
			}
		})
		.placement(Placement::Bottom)
		.align(Align::End)
		.offset(prelude::px(4.))
		.margin(prelude::px(8.))
		.popup_style(|s| Overlay::Menu.frame(s).p(prelude::px(6.)))
		.popup_macos(menu_backdrop)
		.popup_class(menu_class)
		.popup_starting_class(fade)
		.popup_ending_class(fade)
}

pub(crate) fn focus_choice(style: StyleRefinement) -> StyleRefinement {
	style
		.bg(|| prelude::rgba(settings::accent_fill(FOCUS_FILL)))
		.inset_ring(prelude::px(1.))
		.inset_ring_color(|| prelude::rgba(settings::accent_fill(FOCUS_EDGE)))
}

// NSH Command and Select style their active item through the focus variant.
pub(crate) fn choice_class() -> String {
	format!(
		"focus:bg-[#{:08x}] focus:inset-ring focus:inset-ring-[#{:08x}]",
		settings::accent_fill(FOCUS_FILL),
		settings::accent_fill(FOCUS_EDGE)
	)
}

pub(crate) fn trigger_hint(
	label: impl IntoReactive<SharedString>,
	suppressed: impl Fn() -> bool + 'static,
) -> TooltipElement {
	// Disabling clears NSH's hover state. Overriding open only masks it
	// and can restore a stale hint after the action or menu changes.
	nsh_base::tooltip().disabled(suppressed).child(hint(label))
}

pub(crate) fn hint(label: impl IntoReactive<SharedString>) -> View {
	Overlay::Menu.view().max_w(prelude::px(360.)).px(prelude::px(8.)).py(prelude::px(5.)).child(
		prelude::text(label)
			.text_size(prelude::px(12.))
			.line_height(prelude::px(17.))
			.text_color(|| prelude::rgb(settings::ink())),
	)
}

fn transition() -> Option<SharedString> {
	(!settings::reduced_motion()).then(|| "transition-opacity duration-[160ms] ease-out".into())
}

fn fade() -> Option<SharedString> {
	(!settings::reduced_motion()).then(|| "opacity-0".into())
}

fn menu_backdrop() -> MacOsViewProps {
	let mut backdrop = MacOsBackdrop::default();

	match settings::overlay_material() {
		Material::LiquidGlass => return MacOsViewProps::default(),
		Material::Thin => backdrop.material = MacOsBackdropMaterial::Sidebar,
		Material::ClassicGlass => backdrop = workspace::classic_backdrop(2),
	}

	MacOsViewProps::default().backdrop(backdrop)
}

fn menu_class() -> Option<SharedString> {
	let motion = transition();

	if settings::overlay_material() != Material::LiquidGlass {
		return motion;
	}

	let glass = if settings::overlay_clear_glass() { "glass-clear" } else { "glass" };

	Some(format!("{glass} backdrop-blur-[20px] {}", motion.as_deref().unwrap_or("")).into())
}
