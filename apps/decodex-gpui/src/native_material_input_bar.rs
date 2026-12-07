//! Mount the composer renderer and its material in the workspace view hierarchy.

use std::ptr;

use gpui::{Bounds, Pixels, Window};
use objc2::{MainThreadMarker, msg_send, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{
	NSAutoresizingMaskOptions, NSResponder, NSView, NSVisualEffectBlendingMode, NSVisualEffectView,
	NSWindow, NSWindowTabbingMode,
};
use objc2_foundation::{NSPoint, NSRect};

use super::{
	MaterialRegistration, OwnedMaterial, apply_classic_blur, apply_glass_style, create_surface,
	has_material_owner, native, panel_rect, set_surface_content, view,
};
use crate::ui_theme::{
	COMPOSER_RADIUS,
	material::{Material, Surface},
};

/// The parked GPUI window owns the renderer. Only this view hierarchy presents it.
pub(crate) struct InlineInputBar {
	carrier: Retained<NSWindow>,
	parent: Retained<NSView>,
	clip: Retained<NSView>,
	material_view: Retained<NSView>,
	editor_host: Retained<NSView>,
	foreground: Retained<NSView>,
	material: Material,
	_registration: MaterialRegistration,
}

impl InlineInputBar {
	pub(crate) fn install(parent: &Window, renderer: &Window) -> Option<Self> {
		let main = MainThreadMarker::new()?;
		let parent = view(parent)?;
		let container = unsafe { parent.superview()? };
		let carrier = native(renderer)?;
		let foreground = view(renderer)?;
		let material = Surface::InputBar.material();
		let material_view = input_material(material)?;

		carrier.setExcludedFromWindowsMenu(true);
		carrier.setTabbingMode(NSWindowTabbingMode::Disallowed);

		let clip = NSView::new(main);
		clip.setClipsToBounds(true);
		clip.setHidden(true);

		let editor_host = NSView::new(main);
		editor_host.setAutoresizingMask(
			NSAutoresizingMaskOptions::ViewWidthSizable
				| NSAutoresizingMaskOptions::ViewHeightSizable,
		);
		foreground.removeFromSuperview();
		foreground.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
		editor_host.addSubview(&foreground);
		set_surface_content(&material_view, material, &editor_host, true);
		clip.addSubview(&material_view);
		unsafe {
			let _: () = msg_send![&*container, addSubview: &*clip, positioned: 1_isize, relativeTo: &*parent];
		}

		let input = Self {
			carrier,
			parent,
			clip,
			material_view,
			editor_host,
			foreground,
			material,
			_registration: MaterialRegistration::new(renderer, OwnedMaterial::InlineInput),
		};
		input.apply_appearance();
		Some(input)
	}

	pub(crate) fn place(
		&self,
		bounds: Bounds<Pixels>,
		uncovered: Bounds<Pixels>,
		opacity: f32,
	) -> bool {
		let local = panel_rect(bounds, self.parent.bounds(), self.parent.isFlipped());
		let parent = unsafe { self.clip.superview() };
		let full = self.parent.convertRect_toView(local, parent.as_deref());
		let cropped = panel_rect(uncovered, NSRect::new(NSPoint::ZERO, full.size), false);
		let visible = opacity > 0.001 && cropped.size.width > 0. && cropped.size.height > 0.;
		if !visible {
			self.hide();
			return false;
		}

		// Clip the material and editor together. The material contour, hit
		// coordinates and Metal viewport retain their original local size.
		let frame = NSRect::new(
			NSPoint::new(full.origin.x + cropped.origin.x, full.origin.y + cropped.origin.y),
			cropped.size,
		);
		if self.clip.frame() != frame {
			self.clip.setFrame(frame);
		}
		if self.clip.bounds() != cropped {
			self.clip.setBounds(cropped);
		}

		let surface = NSRect::new(NSPoint::ZERO, full.size);
		let resize = self.material_view.frame() != surface;
		if resize {
			let mut backing = self.carrier.frame();
			backing.size = full.size;
			self.carrier.setFrame_display(backing, false);
			self.material_view.setFrame(surface);
			self.editor_host.setFrame(surface);
			self.foreground.setFrameSize(full.size);
			// AppKit does not always update the frame of an adopted Metal
			// backing layer when GPUI resizes its drawable.
			unsafe {
				let layer: Option<Retained<AnyObject>> = msg_send![&*self.foreground, layer];
				if let Some(layer) = layer {
					let _: () = msg_send![&*layer, setFrame: surface];
				}
			}
		}

		let opacity = f64::from(opacity);
		if self.clip.alphaValue() != opacity {
			self.clip.setAlphaValue(opacity);
		}
		let reveal = self.clip.isHidden();
		if reveal {
			self.clip.setHidden(false);
		}
		if reveal || resize {
			self.request_frame();
		}
		resize
	}

	pub(crate) fn hide(&self) {
		if !self.clip.isHidden() {
			if has_focus(&self.foreground)
				&& let Some(host) = self.parent.window()
			{
				host.makeFirstResponder(Some(&self.parent));
			}
			self.clip.setHidden(true);
		}
	}

	pub(crate) fn focus_text(&self) {
		if let Some(host) = self.foreground.window() {
			host.makeKeyWindow();
			host.makeFirstResponder(Some(&self.foreground));
			self.apply_appearance();
			self.request_frame();
		}
	}

	pub(crate) fn refresh_material(&mut self) {
		let material = Surface::InputBar.material();
		if self.material != material
			&& let Some(replacement) = input_material(material)
		{
			let focused = has_focus(&self.foreground);
			replacement.setFrame(self.material_view.frame());
			set_surface_content(&self.material_view, self.material, &self.editor_host, false);
			set_surface_content(&replacement, material, &self.editor_host, true);
			self.clip.addSubview(&replacement);
			self.material_view.removeFromSuperview();
			self.material = material;
			self.material_view = replacement;
			if focused && let Some(host) = self.foreground.window() {
				host.makeFirstResponder(Some(&self.foreground));
			}
			self.request_frame();
		}
		self.apply_appearance();
	}

	fn apply_appearance(&self) {
		match self.material {
			Material::ClassicGlass => apply_classic_blur(&self.material_view, Surface::InputBar),
			Material::LiquidGlass => {
				apply_glass_style(
					&self.material_view,
					Surface::InputBar,
					has_focus(&self.foreground),
				);
			},
			Material::Thin => {},
		}
	}

	pub(crate) fn request_frame(&self) {
		request_frame(&self.foreground);
	}
}

impl Drop for InlineInputBar {
	fn drop(&mut self) {
		self.clip.removeFromSuperview();
	}
}

fn input_material(material: Material) -> Option<Retained<NSView>> {
	let surface = create_surface(Surface::InputBar, material, f64::from(COMPOSER_RADIUS))?;
	surface.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
	if let Some(effect) = surface.downcast_ref::<NSVisualEffectView>() {
		effect.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
	}
	Some(surface)
}

fn has_focus(view: &NSView) -> bool {
	view.window().is_some_and(|host| {
		host.isKeyWindow()
			&& host
				.firstResponder()
				.is_some_and(|responder| ptr::eq::<NSResponder>(&*responder, view.as_ref()))
	})
}

pub(crate) fn inline_input_has_focus(window: &Window) -> bool {
	has_material_owner(window, OwnedMaterial::InlineInput)
		&& view(window).as_deref().is_some_and(has_focus)
}

pub(crate) fn request_inline_input_frame(window: &Window) {
	if has_material_owner(window, OwnedMaterial::InlineInput)
		&& let Some(view) = view(window).filter(|view| has_focus(view))
	{
		request_frame(&view);
	}
}

fn request_frame(view: &NSView) {
	unsafe {
		let layer: Option<Retained<AnyObject>> = msg_send![view, layer];
		if let Some(layer) = layer {
			let _: () = msg_send![&*layer, setNeedsDisplay];
		}
	}
}
