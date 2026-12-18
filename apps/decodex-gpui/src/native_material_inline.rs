//! Mount a native material and its GPUI foreground in the workspace view hierarchy.

use std::{cell::Cell, ptr};

use gpui::{Bounds, Pixels, Window};
use objc2::{
	AnyThread as _, DefinedClass as _, MainThreadMarker, MainThreadOnly,
	rc::{Retained, Weak},
	runtime::{AnyClass, AnyObject, Bool},
};
use objc2_app_kit::{
	NSAutoresizingMaskOptions, NSColor, NSResponder, NSTrackingArea, NSTrackingAreaOptions, NSView,
	NSVisualEffectBlendingMode, NSVisualEffectView, NSWindow, NSWindowOrderingMode,
	NSWindowTabbingMode,
};
use objc2_foundation::{NSPoint, NSRect};

use crate::ui_theme::{
	self,
	material::{Material, Surface},
	native_material_panel::{self, MaterialRegistration, OwnedMaterial, PanelAppearance},
};

objc2::define_class!(
	#[unsafe(super = NSView)]
	#[thread_kind = MainThreadOnly]
	#[ivars = HitRegion]
	struct DecodexInlineMaterialClip;

	impl DecodexInlineMaterialClip {
		#[unsafe(method_id(hitTest:))]
		fn hit_test(&self, point: NSPoint) -> Option<Retained<NSView>> {
			self.routed_hit(point)
		}
	}
);

/// A parked GPUI window owns the renderer. The workspace alone presents its views.
pub(crate) struct InlineMaterial {
	carrier: Retained<NSWindow>,
	parent: Retained<NSView>,
	clip: Retained<DecodexInlineMaterialClip>,
	material_view: Retained<NSView>,
	foreground_host: Retained<NSView>,
	foreground: Retained<NSView>,
	foreground_mask: Option<Retained<AnyObject>>,
	canvas_tracking: Option<Retained<NSTrackingArea>>,
	surface: Surface,
	material: Material,
	appearance: Cell<Option<PanelAppearance>>,
	radius: f64,
	opacity: Cell<f32>,
	_registration: MaterialRegistration,
}
impl InlineMaterial {
	pub(crate) fn install(
		parent: &Window,
		renderer: &Window,
		surface: Surface,
		radius: f64,
	) -> Option<Self> {
		let main = MainThreadMarker::new()?;
		let parent = native_material_panel::view(parent)?;
		let container = unsafe { parent.superview()? };
		let carrier = native_material_panel::native(renderer)?;
		let foreground = native_material_panel::view(renderer)?;
		let material = material_for(surface);
		let material_view = inline_material(surface, material, radius)?;
		let allocated = DecodexInlineMaterialClip::alloc(main).set_ivars(HitRegion {
			contour: Cell::new(None),
			modal_background: Cell::new(false),
			foreground: Weak::new(&foreground),
		});
		let clip: Retained<DecodexInlineMaterialClip> =
			unsafe { objc2::msg_send![super(allocated), initWithFrame: NSRect::ZERO] };

		clip.setHidden(true);
		carrier.setExcludedFromWindowsMenu(true);
		carrier.setTabbingMode(NSWindowTabbingMode::Disallowed);

		let foreground_host = NSView::new(main);
		let foreground_mask =
			if surface == Surface::InputBar { None } else { Some(make_mask(&foreground_host)?) };
		let canvas_tracking = foreground_mask.as_ref().map(|_| track_canvas(&clip, &foreground));

		foreground.removeFromSuperview();
		foreground.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
		foreground_host.addSubview(&foreground);
		clip.addSubview(&material_view);

		if foreground_mask.is_some() {
			// The glass holder would resize the contents to the animated contour.
			// Keep a fixed renderer beside it and mask only the foreground pixels.
			clip.addSubview(&foreground_host);

			unsafe {
				let _: () = objc2::msg_send![&*foreground, gpuiSetFocusOnClick: Bool::NO];
			}
		} else {
			foreground_host.setAutoresizingMask(
				NSAutoresizingMaskOptions::ViewWidthSizable
					| NSAutoresizingMaskOptions::ViewHeightSizable,
			);

			native_material_panel::set_surface_content(
				&material_view,
				material,
				&foreground_host,
				true,
			);
		}

		container.addSubview_positioned_relativeTo(
			&clip,
			NSWindowOrderingMode::Above,
			Some(&parent),
		);

		let owner = if surface == Surface::InputBar {
			OwnedMaterial::InlineInput
		} else {
			OwnedMaterial::Popover
		};
		let inline = Self {
			carrier,
			parent,
			clip,
			material_view,
			foreground_host,
			foreground,
			foreground_mask,
			canvas_tracking,
			surface,
			material,
			appearance: Cell::new(None),
			radius,
			opacity: Cell::new(1.),
			_registration: MaterialRegistration::new(renderer, owner),
		};

		inline.refresh_appearance();

		Some(inline)
	}

	pub(crate) fn set_radius(&mut self, radius: f64) {
		self.radius = radius;
	}

	/// Anchor the full renderer in its parent's GPUI coordinates. The contour
	/// and viewport clip use local GPUI coordinates within that full canvas.
	pub(crate) fn place(
		&self,
		bounds: Bounds<Pixels>,
		contour: Option<Bounds<Pixels>>,
		visible_region: Option<Bounds<Pixels>>,
		opacity: f32,
	) -> bool {
		let canvas = Bounds::new(Default::default(), bounds.size);
		let contour = contour.unwrap_or(canvas);
		let viewport = visible_region.unwrap_or(canvas).intersect(&canvas);
		let shown = contour.intersect(&viewport);

		if opacity <= 0.001 || shown.size.width <= gpui::px(0.) || shown.size.height <= gpui::px(0.)
		{
			self.hide();

			return false;
		}

		let parent = unsafe { self.clip.superview() };
		let local = native_material_panel::panel_rect(
			bounds,
			self.parent.bounds(),
			self.parent.isFlipped(),
		);
		let full = self.parent.convertRect_toView(local, parent.as_deref());
		let canvas = NSRect::new(NSPoint::ZERO, full.size);
		let viewport = native_material_panel::panel_rect(viewport, canvas, false);
		let contour = Contour {
			rect: native_material_panel::panel_rect(contour, canvas, false),
			radius: self.radius,
		};
		// The viewport owns the tracking area. Keep it stable during a
		// contour animation so AppKit does not replay enter and exit events.
		let clipped = viewport != canvas;
		let y = if parent.as_deref().is_some_and(NSView::isFlipped) {
			full.size.height - viewport.max().y
		} else {
			viewport.origin.y
		};
		let frame = NSRect::new(
			NSPoint::new(full.origin.x + viewport.origin.x, full.origin.y + y),
			viewport.size,
		);
		let resize = self.foreground_host.frame().size != full.size
			|| self.foreground.frame().size != full.size;
		let old_contour = self.clip.ivars().contour.get();
		let geometry_changed = resize
			|| old_contour != Some(contour)
			|| self.clip.frame() != frame
			|| self.clip.bounds() != viewport
			|| self.clip.clipsToBounds() != clipped;

		if geometry_changed {
			without_implicit_animations(|| {
				// Leave the native glass free to sample its surroundings. Clip
				// the compound view only when the viewport cuts off its contour.
				if self.clip.clipsToBounds() != clipped {
					self.clip.setClipsToBounds(clipped);
				}
				if self.clip.frame() != frame {
					self.clip.setFrame(frame);
				}
				if self.clip.bounds() != viewport {
					self.clip.setBounds(viewport);
				}
				if self.material_view.frame() != contour.rect {
					self.material_view.setFrame(contour.rect);
				}
				// AppKit may size the glass content with the material. Preserve
				// the renderer's original origin and full viewport.
				if resize {
					self.resize_foreground(canvas);
				}
				if old_contour.is_none_or(|old| old.radius != contour.radius) {
					native_material_panel::set_surface_radius(
						&self.material_view,
						self.material,
						contour.radius,
					);
				}

				if let Some(mask) = &self.foreground_mask
					&& old_contour != Some(contour)
				{
					unsafe {
						let _: () = objc2::msg_send![&**mask, setFrame: contour.rect];
						let _: () = objc2::msg_send![&**mask, setCornerRadius: contour.radius];
					}
				}

				self.clip.ivars().contour.set(Some(contour));
			});
		}

		self.opacity.set(opacity);
		self.apply_opacity();

		if self.clip.isHidden() {
			self.clip.setHidden(false);
		}

		resize
	}

	pub(crate) fn is_visible(&self) -> bool {
		!self.clip.isHidden()
	}

	/// The workspace scrim paints below these native views. Match its dimming
	/// here and let pointer hits reach the scrim while the child dialog is open.
	pub(crate) fn set_modal_background(&self, blocked: bool) {
		if self.clip.ivars().modal_background.replace(blocked) != blocked {
			// ActiveAlways tracking can deliver hover even when hitTest returns nil.
			if let Some(tracking) = &self.canvas_tracking {
				if blocked {
					self.clip.removeTrackingArea(tracking);
				} else {
					self.clip.addTrackingArea(tracking);
				}
			}

			if blocked {
				self.return_focus_to_parent();
			}

			self.apply_opacity();
		}
	}

	fn apply_opacity(&self) {
		let opacity = if self.clip.ivars().modal_background.get() {
			self.opacity.get() * (1. - ui_theme::workspace_overlay_scrim().a)
		} else {
			self.opacity.get()
		};
		let opacity = f64::from(opacity);

		if self.clip.alphaValue() != opacity {
			self.clip.setAlphaValue(opacity);
		}
	}

	fn resize_foreground(&self, canvas: NSRect) {
		let mut backing = self.carrier.frame();

		backing.size = canvas.size;

		self.carrier.setFrame_display(backing, false);
		self.foreground_host.setFrame(canvas);
		self.foreground.setFrameSize(canvas.size);

		// AppKit can leave the adopted Metal backing layer at its old size
		// even after GPUI has resized the drawable.
		unsafe {
			let layer: Option<Retained<AnyObject>> = objc2::msg_send![&*self.foreground, layer];

			if let Some(layer) = layer {
				let _: () = objc2::msg_send![&*layer, setFrame: canvas];
			}
		}
	}

	pub(crate) fn hide(&self) {
		if !self.clip.isHidden() {
			self.return_focus_to_parent();
			self.clip.setHidden(true);
		}
	}

	pub(crate) fn return_focus_to_parent(&self) -> bool {
		has_focus(&self.foreground)
			&& self.parent.window().is_some_and(|host| host.makeFirstResponder(Some(&self.parent)))
	}

	pub(crate) fn focus_text(&self) {
		if !self.clip.ivars().modal_background.get()
			&& let Some(host) = self.foreground.window()
		{
			host.makeKeyWindow();
			host.makeFirstResponder(Some(&self.foreground));
		}
	}

	pub(crate) fn refresh_material(&mut self) {
		let material = material_for(self.surface);

		if self.material != material
			&& let Some(replacement) = inline_material(self.surface, material, self.radius)
		{
			let focused = has_focus(&self.foreground);

			replacement.setFrame(self.material_view.frame());

			if self.foreground_mask.is_some() {
				self.clip.addSubview_positioned_relativeTo(
					&replacement,
					NSWindowOrderingMode::Below,
					Some(&self.foreground_host),
				);
			} else {
				native_material_panel::set_surface_content(
					&self.material_view,
					self.material,
					&self.foreground_host,
					false,
				);
				native_material_panel::set_surface_content(
					&replacement,
					material,
					&self.foreground_host,
					true,
				);

				self.clip.addSubview(&replacement);
			}

			self.material_view.removeFromSuperview();

			self.material = material;
			self.material_view = replacement;

			self.appearance.set(None);

			if focused && let Some(host) = self.foreground.window() {
				host.makeFirstResponder(Some(&self.foreground));
			}
		}

		self.refresh_appearance();
	}

	fn refresh_appearance(&self) {
		match (self.surface, self.material) {
			(Surface::InputBar, Material::ClassicGlass) =>
				native_material_panel::apply_classic_blur(&self.material_view, self.surface),
			// Let AppKit provide regular, adaptive glass for the editor.
			(Surface::InputBar, _) => {},
			_ => self.apply_appearance(PanelAppearance::resolve(self.material, true)),
		}
	}

	fn apply_appearance(&self, appearance: PanelAppearance) {
		if self.appearance.replace(Some(appearance)) != Some(appearance) {
			appearance.apply(&self.material_view);
		}
	}
}

impl Drop for InlineMaterial {
	fn drop(&mut self) {
		self.clip.removeFromSuperview();
	}
}

#[derive(Clone, Copy, PartialEq)]
struct Contour {
	rect: NSRect,
	radius: f64,
}
impl Contour {
	fn contains(self, point: NSPoint) -> bool {
		let x = point.x - self.rect.origin.x;
		let y = point.y - self.rect.origin.y;
		let width = self.rect.size.width;
		let height = self.rect.size.height;

		if x < 0. || x >= width || y < 0. || y >= height {
			return false;
		}

		let radius = self.radius.max(0.).min(width.min(height) / 2.);
		let dx = x - x.clamp(radius, width - radius);
		let dy = y - y.clamp(radius, height - radius);

		dx * dx + dy * dy <= radius * radius
	}
}

struct HitRegion {
	contour: Cell<Option<Contour>>,
	modal_background: Cell<bool>,
	foreground: Weak<NSView>,
}

impl DecodexInlineMaterialClip {
	fn routed_hit(&self, point: NSPoint) -> Option<Retained<NSView>> {
		if self.ivars().modal_background.get() {
			return None;
		}

		let contour = self.ivars().contour.get()?;
		let parent = unsafe { self.superview() };
		let local = self.convertPoint_fromView(point, parent.as_deref());

		if !contour.contains(local) {
			return None;
		}

		let hit: Option<Retained<NSView>> =
			unsafe { objc2::msg_send![super(self), hitTest: point] };
		let clip: &NSView = self;

		if hit.as_deref().is_some_and(|target| ptr::eq(target, clip)) {
			self.ivars().foreground.load()
		} else {
			hit
		}
	}
}

pub(crate) fn inline_input_has_focus(window: &Window) -> bool {
	native_material_panel::has_material_owner(window, OwnedMaterial::InlineInput)
		&& native_material_panel::view(window).as_deref().is_some_and(has_focus)
}

pub(super) fn material_container(foreground: &NSView) -> Option<Retained<NSView>> {
	let mut parent = unsafe { foreground.superview() };

	while let Some(view) = parent {
		if view.downcast_ref::<DecodexInlineMaterialClip>().is_some() {
			return Some(view);
		}

		parent = unsafe { view.superview() };
	}

	None
}

fn material_for(surface: Surface) -> Material {
	if surface == Surface::Popover {
		native_material_panel::popover_material()
	} else {
		surface.material()
	}
}

fn inline_material(surface: Surface, material: Material, radius: f64) -> Option<Retained<NSView>> {
	let view = native_material_panel::create_surface(surface, material, radius)?;

	view.setAutoresizingMask(NSAutoresizingMaskOptions::empty());

	if let Some(effect) = view.downcast_ref::<NSVisualEffectView>() {
		effect.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
	}

	Some(view)
}

fn make_mask(host: &NSView) -> Option<Retained<AnyObject>> {
	host.setWantsLayer(true);

	unsafe {
		let mask: Retained<AnyObject> = objc2::msg_send![AnyClass::get(c"CALayer")?, layer];
		let color = NSColor::whiteColor().CGColor();
		let _: () = objc2::msg_send![&*mask, setBackgroundColor: &*color];
		let layer: Retained<AnyObject> = objc2::msg_send![host, layer];
		let _: () = objc2::msg_send![&*layer, setMask: &*mask];

		Some(mask)
	}
}

fn track_canvas(clip: &NSView, foreground: &NSView) -> Retained<NSTrackingArea> {
	let pointer_events =
		NSTrackingAreaOptions::MouseEnteredAndExited | NSTrackingAreaOptions::MouseMoved;
	let owner: &AnyObject = foreground.as_ref();

	for area in foreground.trackingAreas().iter() {
		if area.options().intersects(pointer_events)
			&& area.owner().as_deref().is_some_and(|target| ptr::eq(target, owner))
		{
			foreground.removeTrackingArea(&area);
		}
	}

	// Track the stable viewport. GPUI evaluates hover against the live contour.
	let tracker = unsafe {
		NSTrackingArea::initWithRect_options_owner_userInfo(
			NSTrackingArea::alloc(),
			NSRect::ZERO,
			pointer_events
				| NSTrackingAreaOptions::ActiveAlways
				| NSTrackingAreaOptions::InVisibleRect,
			Some(owner),
			None,
		)
	};

	clip.addTrackingArea(&tracker);

	tracker
}

fn without_implicit_animations(action: impl FnOnce()) {
	let transaction = AnyClass::get(c"CATransaction").expect("QuartzCore");
	let disabled: Bool = unsafe { objc2::msg_send![transaction, disableActions] };
	// Use the host's pending frame transaction. Committing here would
	// synchronously run AppKit layout and cursor tracking during prepaint.
	let _: () = unsafe { objc2::msg_send![transaction, setDisableActions: Bool::YES] };

	action();

	let _: () = unsafe { objc2::msg_send![transaction, setDisableActions: disabled] };
}

fn has_focus(view: &NSView) -> bool {
	view.window().is_some_and(|host| {
		host.isKeyWindow()
			&& host
				.firstResponder()
				.is_some_and(|responder| ptr::eq::<NSResponder>(&*responder, view.as_ref()))
	})
}
