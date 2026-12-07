//! Appearance preferences for desktop and menu bar surfaces.
use std::{
	env,
	sync::atomic::{AtomicU8, Ordering},
};

use gpui::App;

use crate::{ui_preferences, ui_theme::window_material};

static MATERIALS: [AtomicU8; 4] = [const { AtomicU8::new(u8::MAX) }; 4];
static CLASSIC_BLURS: [AtomicU8; 4] = [const { AtomicU8::new(u8::MAX) }; 4];
static GLASS_STYLES: [AtomicU8; 3] = [const { AtomicU8::new(u8::MAX) }; 3];
const FOLLOW_WINDOW_MATERIAL: u8 = Material::ALL.len() as u8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Material {
	Thin,
	LiquidGlass,
	ClassicGlass,
}
impl Material {
	pub(crate) const ALL: [Self; 3] = [Self::Thin, Self::LiquidGlass, Self::ClassicGlass];

	pub(crate) const fn label(self) -> &'static str {
		match self {
			Self::Thin => "Thin",
			Self::LiquidGlass => "Liquid Glass",
			Self::ClassicGlass => "Classic Glass",
		}
	}

	pub(crate) const fn is_glass(self) -> bool {
		matches!(self, Self::LiquidGlass | Self::ClassicGlass)
	}

	fn preference(self) -> &'static str {
		match self {
			Self::Thin => "thin",
			Self::LiquidGlass => "liquid-glass",
			Self::ClassicGlass => "classic-glass",
		}
	}

	fn from_preference(value: &str) -> Option<Self> {
		match value {
			"thin" => Some(Self::Thin),
			"liquid-glass" => Some(Self::LiquidGlass),
			"classic-glass" => Some(Self::ClassicGlass),
			_ => None,
		}
	}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub(crate) enum Surface {
	Window,
	InputBar,
	Popover,
	MenuBar,
}

impl Surface {
	pub(crate) const fn label(self) -> &'static str {
		match self {
			Self::Window => "Window material",
			Self::InputBar => "Input bar material",
			Self::Popover => "Overlay material",
			Self::MenuBar => "Menu bar card material",
		}
	}

	fn key(self) -> &'static str {
		match self {
			Self::Window => "windowMaterial",
			Self::InputBar => "inputBarMaterial",
			Self::Popover => "popoverMaterial",
			Self::MenuBar => "decodex.operator.panelCardMaterial",
		}
	}

	pub(crate) fn material(self) -> Material {
		let cache = &MATERIALS[self as usize];
		let mut saved = cache.load(Ordering::Relaxed);
		if saved == u8::MAX {
			let preference = ui_preferences::string(self.key(), None);
			// Remember the unset overlay without freezing the current window material.
			saved = if self == Self::Popover && preference.is_none() {
				FOLLOW_WINDOW_MATERIAL
			} else {
				self.initial_material(preference.as_deref()) as u8
			};
			cache.store(saved, Ordering::Relaxed);
		}
		if saved == FOLLOW_WINDOW_MATERIAL {
			Self::Window.material()
		} else {
			Material::ALL[usize::from(saved)]
		}
	}

	fn initial_material(self, saved: Option<&str>) -> Material {
		match saved.and_then(Material::from_preference) {
			Some(material) => self.supported_material(material),
			None if self == Self::MenuBar => Material::Thin,
			None => Material::LiquidGlass,
		}
	}

	fn supported_material(self, material: Material) -> Material {
		match (self, material) {
			(Self::MenuBar, Material::ClassicGlass) => Material::Thin,
			_ => material,
		}
	}

	pub(crate) fn select(self, material: Material, cx: &mut App) {
		let material = self.supported_material(material);
		ui_preferences::string(self.key(), Some(material.preference()));

		MATERIALS[self as usize].store(material as u8, Ordering::Relaxed);

		refresh(self, cx);
	}

	fn classic_blur_key(self) -> Option<&'static str> {
		match self {
			Self::Window => Some("DecodexWindowClassicSoft"),
			Self::InputBar => Some("DecodexInputBarClassicSoft"),
			Self::Popover => Some("DecodexPopoverClassicSoft"),
			Self::MenuBar => None,
		}
	}

	pub(crate) fn classic_blur(self) -> ClassicBlur {
		let Some(key) = self.classic_blur_key() else { return ClassicBlur::default() };
		let cache = &CLASSIC_BLURS[self as usize];
		let mut saved = cache.load(Ordering::Relaxed);
		if saved == u8::MAX {
			// An unset overlay follows the window. Either saved choice is independent.
			saved = ui_preferences::optional_boolean(key).map_or(2, u8::from);
			cache.store(saved, Ordering::Relaxed);
		}
		match saved {
			1 => ClassicBlur::Soft,
			2 if self == Self::Popover => Self::Window.classic_blur(),
			_ => ClassicBlur::default(),
		}
	}

	pub(crate) fn select_classic_blur(self, blur: ClassicBlur, cx: &mut App) {
		let Some(key) = self.classic_blur_key() else { return };
		ui_preferences::boolean(
			key,
			&CLASSIC_BLURS[self as usize],
			Some(blur == ClassicBlur::Soft),
			false,
		);
		refresh(self, cx);
	}
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum ClassicBlur {
	Soft,
	#[default]
	Frosted,
}

impl ClassicBlur {
	pub(crate) const ALL: [Self; 2] = [Self::Soft, Self::Frosted];

	pub(crate) const fn label(self) -> &'static str {
		match self {
			Self::Soft => "Soft",
			Self::Frosted => "Frosted",
		}
	}
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum GlassStyle {
	#[default]
	Regular,
	Clear,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub(crate) enum GlassScope {
	Window,
	Popover,
	MenuBar,
}
impl GlassScope {
	pub(crate) const fn id(self) -> &'static str {
		match self {
			Self::Window => "window-glass",
			Self::Popover => "popover-glass",
			Self::MenuBar => "menu-bar-glass",
		}
	}

	pub(crate) const fn label(self) -> &'static str {
		match self {
			Self::Window => "Window glass style",
			Self::Popover => "Overlay glass style",
			Self::MenuBar => "Menu bar glass style",
		}
	}

	fn key(self) -> &'static str {
		match self {
			Self::Window => "DecodexGlassClear",
			Self::Popover => "DecodexPopoverGlassClear",
			Self::MenuBar => "DecodexMenuBarGlassClear",
		}
	}

	pub(crate) fn configured(self) -> GlassStyle {
		let cache = &GLASS_STYLES[self as usize];

		if self == Self::Window
			&& cache.load(Ordering::Relaxed) == u8::MAX
			&& let Ok(value) = env::var("DECODEX_GLASS_STYLE")
		{
			cache.store(u8::from(value == "clear"), Ordering::Relaxed);
		}
		if cache.load(Ordering::Relaxed) == u8::MAX {
			// Keep absence distinct from an explicit Regular choice. An unset
			// overlay follows later window-style changes without saving an override.
			cache.store(
				ui_preferences::optional_boolean(self.key()).map_or(2, u8::from),
				Ordering::Relaxed,
			);
		}
		let clear = match cache.load(Ordering::Relaxed) {
			0 => false,
			1 => true,
			_ => self == Self::Popover && Self::Window.configured() == GlassStyle::Clear,
		};
		if clear { GlassStyle::Clear } else { GlassStyle::Regular }
	}

	pub(crate) fn select(self, style: GlassStyle, cx: &mut App) {
		ui_preferences::boolean(
			self.key(),
			&GLASS_STYLES[self as usize],
			Some(style == GlassStyle::Clear),
			false,
		);

		refresh(
			match self {
				Self::Window | Self::Popover => Surface::Window,
				Self::MenuBar => Surface::MenuBar,
			},
			cx,
		);
	}
}

fn refresh(surface: Surface, cx: &mut App) {
	cx.defer(move |cx| {
		if surface == Surface::Window {
			for handle in cx.windows() {
				let _ = handle.update(cx, |_, window, _| window_material::configure(window));
			}
		}

		// Attached input bars and popup panels update their own native surfaces
		// during this refresh, keeping their existing editor and keyboard focus.
		cx.refresh_windows();
	});
}

#[cfg(test)]
mod tests {
	use crate::ui_theme::material::{ClassicBlur, GlassScope, GlassStyle, Material, Surface};

	#[test]
	fn material_names_round_trip_and_match_the_native_panel() {
		for (index, material) in Material::ALL.into_iter().enumerate() {
			assert_eq!(Material::from_preference(material.preference()), Some(material));
			assert_eq!(material as usize, index);
		}

		assert_eq!(Material::ClassicGlass.label(), "Classic Glass");
		assert_eq!(Material::ClassicGlass.preference(), "classic-glass");
		assert_eq!(Material::from_preference("plain"), None);
		for surface in [Surface::Window, Surface::InputBar, Surface::Popover] {
			assert_eq!(surface.initial_material(Some("classic-glass")), Material::ClassicGlass);
		}
	}

	#[test]
	fn menu_bar_reuses_the_native_card_choice_and_defaults_to_thin() {
		assert_eq!(Surface::MenuBar.key(), "decodex.operator.panelCardMaterial");
		assert_eq!(Surface::MenuBar.initial_material(None), Material::Thin);
		assert_eq!(Surface::MenuBar.initial_material(Some("unknown")), Material::Thin);
		assert_eq!(Surface::MenuBar.initial_material(Some("liquid-glass")), Material::LiquidGlass);
		assert_eq!(Surface::MenuBar.initial_material(Some("classic-glass")), Material::Thin);
	}

	#[gpui::test]
	fn classic_blur_follows_the_window_until_the_overlay_is_set(cx: &mut gpui::TestAppContext) {
		cx.update(|cx| {
			for cache in &super::CLASSIC_BLURS {
				cache.store(u8::MAX, std::sync::atomic::Ordering::Relaxed);
			}
			assert_eq!(Surface::Window.classic_blur(), ClassicBlur::Frosted);
			assert_eq!(Surface::InputBar.classic_blur(), ClassicBlur::Frosted);
			assert_eq!(Surface::Popover.classic_blur(), ClassicBlur::Frosted);

			Surface::Window.select_classic_blur(ClassicBlur::Soft, cx);
			assert_eq!(Surface::Popover.classic_blur(), ClassicBlur::Soft);
			assert_eq!(Surface::InputBar.classic_blur(), ClassicBlur::Frosted);

			Surface::Popover.select_classic_blur(ClassicBlur::Frosted, cx);
			Surface::InputBar.select_classic_blur(ClassicBlur::Soft, cx);
			assert_eq!(Surface::Popover.classic_blur(), ClassicBlur::Frosted);
			assert_eq!(Surface::Window.classic_blur(), ClassicBlur::Soft);
			assert_eq!(Surface::InputBar.classic_blur(), ClassicBlur::Soft);

			Surface::Window.select_classic_blur(ClassicBlur::Frosted, cx);
			assert_eq!(Surface::InputBar.classic_blur(), ClassicBlur::Soft);
			Surface::Popover.select_classic_blur(ClassicBlur::Soft, cx);
			assert_eq!(Surface::Popover.classic_blur(), ClassicBlur::Soft);
			Surface::MenuBar.select_classic_blur(ClassicBlur::Soft, cx);
			assert_eq!(Surface::MenuBar.classic_blur(), ClassicBlur::Frosted);
		});
	}

	#[gpui::test]
	fn unset_overlay_style_follows_window_and_retains_explicit_choices(
		cx: &mut gpui::TestAppContext,
	) {
		cx.update(|cx| {
			super::GLASS_STYLES[GlassScope::Popover as usize]
				.store(u8::MAX, std::sync::atomic::Ordering::Relaxed);
			GlassScope::Window.select(GlassStyle::Clear, cx);
			assert_eq!(GlassScope::Popover.configured(), GlassStyle::Clear);
			GlassScope::Window.select(GlassStyle::Regular, cx);
			assert_eq!(GlassScope::Popover.configured(), GlassStyle::Regular);
			GlassScope::Popover.select(GlassStyle::Clear, cx);
			assert_eq!(GlassScope::Popover.configured(), GlassStyle::Clear);
			GlassScope::Window.select(GlassStyle::Clear, cx);
			GlassScope::Popover.select(GlassStyle::Regular, cx);
			assert_eq!(GlassScope::Popover.configured(), GlassStyle::Regular);
		});
	}

	#[gpui::test]
	fn material_preferences_are_independent(cx: &mut gpui::TestAppContext) {
		cx.update(|cx| {
			let overlay = &super::MATERIALS[Surface::Popover as usize];
			overlay.store(u8::MAX, std::sync::atomic::Ordering::Relaxed);
			Surface::Window.select(Material::ClassicGlass, cx);
			assert_eq!(Surface::Popover.material(), Material::ClassicGlass);
			assert_eq!(
				overlay.load(std::sync::atomic::Ordering::Relaxed),
				super::FOLLOW_WINDOW_MATERIAL
			);
			Surface::Window.select(Material::Thin, cx);
			assert_eq!(Surface::Popover.material(), Material::Thin);

			Surface::InputBar.select(Material::ClassicGlass, cx);
			Surface::Popover.select(Material::LiquidGlass, cx);
			Surface::MenuBar.select(Material::LiquidGlass, cx);

			assert_eq!(Surface::Window.material(), Material::Thin);
			assert_eq!(Surface::InputBar.material(), Material::ClassicGlass);
			assert_eq!(Surface::Popover.material(), Material::LiquidGlass);
			assert_eq!(Surface::MenuBar.material(), Material::LiquidGlass);

			Surface::InputBar.select(Material::Thin, cx);

			assert_eq!(Surface::Window.material(), Material::Thin);

			Surface::Window.select(Material::ClassicGlass, cx);
			assert_eq!(Surface::Popover.material(), Material::LiquidGlass);
			Surface::Popover.select(Material::ClassicGlass, cx);

			assert_eq!(Surface::InputBar.material(), Material::Thin);
			assert_eq!(Surface::Popover.material(), Material::ClassicGlass);
			assert_eq!(Surface::Window.material(), Material::ClassicGlass);
			assert_eq!(Surface::MenuBar.material(), Material::LiquidGlass);

			Surface::Window.select(Material::LiquidGlass, cx);
			Surface::InputBar.select(Material::LiquidGlass, cx);
			Surface::Popover.select(Material::Thin, cx);
			Surface::MenuBar.select(Material::Thin, cx);
		});
	}

	#[gpui::test]
	fn window_and_popover_styles_do_not_change_each_other_or_the_input(
		cx: &mut gpui::TestAppContext,
	) {
		cx.update(|cx| {
			Surface::Window.select(Material::Thin, cx);
			Surface::InputBar.select(Material::Thin, cx);
			Surface::Popover.select(Material::LiquidGlass, cx);
			GlassScope::Window.select(GlassStyle::Regular, cx);
			GlassScope::Popover.select(GlassStyle::Clear, cx);
			assert_eq!(GlassScope::Window.configured(), GlassStyle::Regular);
			assert_eq!(GlassScope::Popover.configured(), GlassStyle::Clear);
			GlassScope::Window.select(GlassStyle::Clear, cx);
			GlassScope::Popover.select(GlassStyle::Regular, cx);
			assert_eq!(GlassScope::Window.configured(), GlassStyle::Clear);
			assert_eq!(GlassScope::Popover.configured(), GlassStyle::Regular);
			assert_eq!(Surface::Window.material(), Material::Thin);
			assert_eq!(Surface::InputBar.material(), Material::Thin);
			assert_eq!(Surface::Popover.material(), Material::LiquidGlass);
		});
	}
}
