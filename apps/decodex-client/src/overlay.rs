//! Decodex owns the visual hierarchy. NSH owns the material, placement and interaction.
use nsh_base::{PopoverElement, PopoverEvent, SelectElement, TooltipElement};
use nsh_core::{
	element::StyleRefinement,
	prelude::{
		Align, Element, IntoReactive, MacOsBackdrop, MacOsBackdropMaterial, MacOsViewProps,
		ParentElement, Placement, SharedString, Signal, Styled, View, dynamic, effect, global, px,
		rgb, rgba, text, view,
	},
};

use crate::{
	material,
	settings::{self, Material},
};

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

	fn shadow<S: Styled>(self, surface: S) -> S {
		match self {
			Self::Dialog => surface.shadow_lg(),
			Self::Panel => surface.shadow_md(),
			Self::Menu => surface.shadow_sm(),
		}
	}

	pub(crate) fn frame<S: Styled>(self, surface: S) -> S {
		self.shadow(surface.rounded(px(self.radius())))
	}

	// The shadow stays outside the clip. Replacing the backdrop must not remount
	// a focused editor or make the text translucent in Soft Classic Glass.
	pub(crate) fn view(self) -> View {
		self.frame(view()).child(dynamic(move || {
			backdrop(view().absolute().inset_0().rounded(px(self.radius())))
		}))
	}
}

pub(crate) fn backdrop(surface: View) -> View {
	material(surface, settings::overlay_material(), settings::overlay_clear_glass())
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

fn transition() -> Option<SharedString> {
	(!settings::reduced_motion()).then(|| "transition-opacity duration-[160ms] ease-out".into())
}

fn fade() -> Option<SharedString> {
	(!settings::reduced_motion()).then(|| "opacity-0".into())
}

// A keyboard shortcut opens a modal without an outside press. NSH routes
// Escape to that modal, so release older anchored surfaces before it appears.
#[derive(Default, Clone, Copy)]
struct DialogOpened;

pub(crate) fn dismiss_on_window_blur(close: impl Fn() + 'static) {
	use nsh_core::element::desktop;
	desktop::current_window().on_focus_change(move |focused| {
		if !focused && !desktop::window_state().is_some_and(|s| s.visible && s.focused) {
			close();
		}
	});
}

pub(crate) fn opening_dialog() {
	global::<DialogOpened>().set(DialogOpened);
	crate::islands::dismiss();
}

pub(crate) fn dismiss_on_dialog<T: Default + 'static>(open: Signal<T>) {
	let opened = global::<DialogOpened>();
	let listening = std::cell::Cell::new(false);
	effect(move || {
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

pub(crate) fn controlled_popover<T: Default + 'static>(open: Signal<T>) -> PopoverElement {
	dismiss_on_dialog(open);
	nsh_base::popover()
		.placement(Placement::Bottom)
		.align(Align::End)
		.margin(px(8.))
		.offset(px(4.))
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
		.offset(px(4.))
		.margin(px(8.))
		.popup_style(move |s| Overlay::Menu.frame(s).min_w(px(width)).p(px(6.)).gap(px(6.)))
		.popup_macos(menu_backdrop)
		.popup_class(menu_class)
		.popup_starting_class(fade)
		.popup_ending_class(fade)
}

fn menu_backdrop() -> MacOsViewProps {
	let mut backdrop = MacOsBackdrop::default();
	match settings::overlay_material() {
		Material::LiquidGlass => return MacOsViewProps::default(),
		Material::Thin => backdrop.material = MacOsBackdropMaterial::Sidebar,
		Material::ClassicGlass => backdrop = crate::workspace::classic_backdrop(2),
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

pub(crate) fn menu(open: Signal<bool>) -> nsh_base::MenuElement {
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
		.offset(px(4.))
		.margin(px(8.))
		.popup_style(|s| Overlay::Menu.frame(s).p(px(6.)))
		.popup_macos(menu_backdrop)
		.popup_class(menu_class)
		.popup_starting_class(fade)
		.popup_ending_class(fade)
}

// A selected row behind the glass can look like the focused choice. Indicate
// the keyboard target inside its bounds, without moving the label or checkmark.
const FOCUS_FILL: u8 = 0x35;
const FOCUS_EDGE: u8 = 0x99;

pub(crate) fn focus_choice(style: StyleRefinement) -> StyleRefinement {
	style
		.bg(|| rgba(settings::accent_fill(FOCUS_FILL)))
		.inset_ring(px(1.))
		.inset_ring_color(|| rgba(settings::accent_fill(FOCUS_EDGE)))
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
	Overlay::Menu.view().max_w(px(360.)).px(px(8.)).py(px(5.)).child(
		text(label).text_size(px(12.)).line_height(px(17.)).text_color(|| rgb(settings::ink())),
	)
}
