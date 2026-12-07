//! Native material views and foreground-owning GPUI child windows.
//! GPUI owns UI state and navigation; AppKit composes surfaces and relays side buttons.
use std::{cell::Cell, env, ptr, rc::Rc, time::Instant};

use block2::RcBlock;
use gpui::{AnyWindowHandle, Bounds, Pixels, Window, WindowBackgroundAppearance};
use objc2::{
	self, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class,
	rc::{Allocated, Retained},
	runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel},
};
use objc2_app_kit::{
	NSApplication, NSAutoresizingMaskOptions, NSColor, NSEventMask, NSEventType, NSImage,
	NSRectFill, NSResponder, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial,
	NSVisualEffectState, NSVisualEffectView, NSWindow, NSWindowCollectionBehavior,
	NSWindowDidChangeOcclusionStateNotification, NSWindowDidChangeScreenNotification,
	NSWindowDidMoveNotification, NSWindowDidResizeNotification,
};
use objc2_core_foundation::CGAffineTransform;
use objc2_foundation::{
	NSArray, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol, NSPoint, NSRect,
	NSSize, NSString,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::Value;

use crate::ui_theme::{
	self,
	material::{ClassicBlur, GlassScope, GlassStyle, Material, Surface},
};

/// Resolve the screen's visible bounds in the parent's flipped GPUI coordinates.
pub(crate) fn hover_viewport(window: &Window) -> Option<Bounds<Pixels>> {
	let window = native(window)?;
	let content = window.contentView()?;
	let visible = window.convertRectFromScreen(window.screen()?.visibleFrame());
	Some(Bounds::new(
		gpui::point(
			gpui::px(visible.origin.x as f32),
			gpui::px(
				(content.bounds().size.height - visible.origin.y - visible.size.height) as f32,
			),
		),
		gpui::size(gpui::px(visible.size.width as f32), gpui::px(visible.size.height as f32)),
	))
}

/// Reduced transparency keeps selection menus readable with the flat material.
fn panel_material(surface: Surface) -> Material {
	let requested = surface.material();
	if surface == Surface::Popover && material_class(requested).is_none() {
		Material::Thin
	} else {
		requested
	}
}

thread_local! {
	// Non-owning handles; each MaterialPanel registers and removes its entry.
	static ATTACHED_WINDOWS: std::cell::RefCell<std::collections::HashMap<usize, AnyWindowHandle>> = Default::default();
}

#[derive(Default)]
struct PointerRegion {
	bounds: Cell<Option<NSRect>>,
	passive: Cell<bool>,
	ignores_events: Cell<Option<bool>>,
}
impl PointerRegion {
	fn apply(&self, window: &NSWindow) {
		let outside = self.bounds.get().is_some_and(|region| {
			let cursor = unsafe {
				objc2::msg_send![AnyClass::get(c"NSEvent").expect("AppKit"), mouseLocation]
			};
			let cursor: NSPoint = cursor;
			cursor.x < region.origin.x
				|| cursor.x >= region.origin.x + region.size.width
				|| cursor.y < region.origin.y
				|| cursor.y >= region.origin.y + region.size.height
		});
		let ignores_events = self.passive.get() || outside;
		if self.ignores_events.replace(Some(ignores_events)) != Some(ignores_events) {
			window.setIgnoresMouseEvents(ignores_events);
		}
	}

	fn move_to(&self, bounds: Option<NSRect>, window: &NSWindow) {
		self.bounds.set(bounds);
		self.apply(window);
	}
}

/// AppKit handles dynamic system appearance. These are Decodex's explicit overrides.
#[derive(Clone, Copy, PartialEq)]
enum PanelAppearance {
	Thin(Option<gpui::Rgba>),
	Classic(ClassicBlur),
	Liquid { style: GlassStyle, tint: Option<gpui::Rgba> },
	LiquidInput,
}
impl PanelAppearance {
	fn resolve(surface: Surface, material: Material, menu_tint: bool) -> Self {
		let menu_tint = surface == Surface::Popover && menu_tint;
		match material {
			Material::Thin => Self::Thin(
				menu_tint.then(|| ui_theme::popover_tint(material, GlassStyle::Regular)).flatten(),
			),
			Material::ClassicGlass => Self::Classic(surface.classic_blur()),
			Material::LiquidGlass if surface == Surface::InputBar => Self::LiquidInput,
			Material::LiquidGlass => {
				let style = GlassScope::Popover.configured();
				let tint = menu_tint.then(|| ui_theme::popover_tint(material, style)).flatten();
				Self::Liquid { style, tint }
			},
		}
	}

	fn apply(self, view: &NSView, window: &NSWindow) {
		match self {
			Self::Thin(tint) => set_surface_tint(view, tint),
			Self::Classic(blur) => set_classic_blur(view, blur),
			Self::Liquid { style, tint } => {
				set_glass_style(view, style == GlassStyle::Clear, false);
				set_surface_tint(view, tint);
			},
			Self::LiquidInput => {
				apply_glass_style(view, Surface::InputBar, window.isKeyWindow());
			},
		}
	}
}

define_class!(
	#[unsafe(super = NSObject)]
	#[thread_kind = MainThreadOnly]
	#[ivars = Box<dyn Fn()>]
	struct DecodexPanelGeometryObserver;

	unsafe impl NSObjectProtocol for DecodexPanelGeometryObserver {}

	impl DecodexPanelGeometryObserver {
		#[unsafe(method(geometryChanged:))]
		fn geometry_changed(&self, _: &NSNotification) {
			(self.ivars())();
		}
	}
);

/// Owns composition separately from the editor and its window lifecycle.
pub(crate) struct MaterialPanel {
	surface: Surface,
	material: Material,
	appearance: PanelAppearance,
	radius: f64,
	host: Retained<NSView>,
	material_view: Retained<NSView>,
	foreground: Retained<NSView>,
	native: Retained<NSWindow>,
	parent: Retained<NSWindow>,
	parent_view: Retained<NSView>,
	frame: Option<NSRect>,
	visible: bool,
	presented: bool,
	shadow_dirty: bool,
	opacity: Cell<f32>,
	window_observer: Retained<AnyObject>,
	geometry_observer: Option<Retained<DecodexPanelGeometryObserver>>,
	side_buttons: Retained<AnyObject>,
	hit_region: Rc<PointerRegion>,
	clip_mask: Option<Retained<AnyObject>>,
	occlusion_mask: Option<Retained<AnyObject>>,
	occlusion_frame: Option<NSRect>,
}
impl MaterialPanel {
	/// Hints must not intercept pointer movement or steal focus from their owner.
	pub(crate) fn set_passive(&mut self, passive: bool) {
		self.hit_region.passive.set(passive);
		self.hit_region.apply(&self.native);
	}

	pub(crate) fn install_input_bar(
		parent: &Window,
		window: &mut Window,
		radius: f64,
	) -> Option<Self> {
		Self::install_surface(parent, window, Surface::InputBar, radius)
	}

	pub(crate) fn install_popover(parent: &Window, window: &mut Window) -> Option<Self> {
		Self::install_surface(parent, window, Surface::Popover, f64::from(ui_theme::POPOVER_RADIUS))
	}

	pub(crate) fn set_radius(&mut self, radius: f64) {
		if self.radius == radius {
			return;
		}
		self.radius = radius;
		set_surface_radius(&self.material_view, self.material, radius);
		unsafe {
			if let Some(mask) = &self.clip_mask {
				let _: () = objc2::msg_send![&**mask, setCornerRadius: radius];
			}
		}
		if self.surface == Surface::Popover
			&& let Some(content) = self.native.contentView()
		{
			clip_rounded_view(&content, radius);
		}
		self.shadow_dirty = true;
	}

	fn install_surface(
		parent: &Window,
		window: &mut Window,
		surface: Surface,
		radius: f64,
	) -> Option<Self> {
		let material = panel_material(surface);
		let parent_view = view(parent)?;
		let parent = parent_view.window()?;
		let native = native(window)?;
		let gpu = view(window)?;
		let content = native.contentView()?;

		native.setCollectionBehavior(
			NSWindowCollectionBehavior::Transient
				| NSWindowCollectionBehavior::IgnoresCycle
				| NSWindowCollectionBehavior::FullScreenAuxiliary,
		);
		native.setTitle(&NSString::from_str(if surface == Surface::InputBar {
			"Decodex Composer"
		} else {
			"Decodex Popover"
		}));
		window.set_background_appearance(WindowBackgroundAppearance::Transparent);

		unsafe {
			let material_view = create_surface(surface, material, radius)?;
			// Transfer material ownership. A window backdrop under a Clear panel
			// would blur or tint the same pixels twice.
			ui_theme::window_material::remove_backdrop(window);
			// The attached material supplies the rounded shape and shadow itself.
			let clear: Retained<AnyObject> =
				objc2::msg_send![AnyClass::get(c"NSColor")?, clearColor];
			let _: () = objc2::msg_send![&*native, setBackgroundColor: &*clear];
			if surface == Surface::Popover {
				clip_rounded_view(&content, radius);
			}

			material_view.setFrame(content.bounds());

			let _: () = objc2::msg_send![&*material_view, setAutoresizingMask: 18_usize];

			gpu.removeFromSuperview();

			// GPUI owns Metal drawable sizing. Keep AppKit autoresizing off this
			// view; otherwise a parent resize can scale it a second time.
			let _: () = objc2::msg_send![&*gpu, setAutoresizingMask: 0_usize];
			// This child often stays non-key while history owns keyboard focus. Match
			// GPUI's popup tracking so hover, cursor and tooltips still receive movement.
			let tracking: Retained<AnyObject> = objc2::msg_send![
				objc2::msg_send![AnyClass::get(c"NSTrackingArea")?, alloc],
				initWithRect: NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.)),
				options: 0x283_usize,
				owner: &*gpu,
				userInfo: ptr::null::<AnyObject>()
			];
			let _: () = objc2::msg_send![&*gpu, addTrackingArea: &*tracking];
			let host: Retained<NSView> = objc2::msg_send![AnyClass::get(c"NSView")?, new];

			host.setFrame(content.bounds());

			let _: () = objc2::msg_send![&*host, setAutoresizingMask: 18_usize];

			host.addSubview(&gpu);

			// The material owns a plain host, while GPUI owns Metal sizing.
			set_surface_content(&material_view, material, &host, true);

			content.addSubview(&material_view);

			let _: () = objc2::msg_send![&*native, setStyleMask: 0_usize];
			if surface == Surface::Popover {
				let _: () = objc2::msg_send![&*native, setHasShadow: true];
			}
			let _: () = objc2::msg_send![&*native, setLevel: 0_isize];
			let _: () = objc2::msg_send![&*native, setMovable: false];
			let _: () = objc2::msg_send![&*native, setExcludedFromWindowsMenu: true];
			// Attachment precedes the owner's first placement. Start transparent so
			// native ordering cannot expose a frame before bounds and arrival are ready.
			let _: () = objc2::msg_send![&*native, setAlphaValue: 0.0_f64];
			let _: () = objc2::msg_send![&*parent, addChildWindow: &*native, ordered: 1_isize];
			let window_observer = observe_panel_window(&native, surface)?;
			let hit_region = Rc::new(PointerRegion::default());
			let side_buttons = route_side_buttons(&native, &gpu, hit_region.clone())?;

			ATTACHED_WINDOWS.with(|windows| {
				windows
					.borrow_mut()
					.insert(&*native as *const NSWindow as usize, Window::window_handle(window));
			});

			let appearance = PanelAppearance::resolve(surface, material, true);
			appearance.apply(&material_view, &native);

			Some(Self {
				surface,
				material,
				appearance,
				radius,
				host,
				material_view,
				foreground: gpu,
				native,
				parent,
				parent_view,
				frame: None,
				visible: false,
				presented: false,
				shadow_dirty: true,
				opacity: Cell::new(0.),
				window_observer,
				geometry_observer: None,
				side_buttons,
				hit_region,
				clip_mask: None,
				occlusion_mask: None,
				occlusion_frame: None,
			})
		}
	}

	/// Replace only the material host; the editor view and its focus stay intact.
	pub(crate) fn refresh_material(&mut self) {
		self.refresh_material_with_menu_tint(true);
	}

	/// A modal paints its palette in GPUI, above the native material.
	pub(crate) fn refresh_material_with_menu_tint(&mut self, menu_tint: bool) {
		let surface = self.surface;
		let material = panel_material(surface);
		let appearance = PanelAppearance::resolve(surface, material, menu_tint);

		if self.material == material {
			if self.appearance != appearance {
				appearance.apply(&self.material_view, &self.native);
				self.appearance = appearance;
				self.shadow_dirty = true;
			}
			return;
		}

		let Some(replacement) = create_surface(surface, material, self.radius) else { return };
		let Some(content) = self.native.contentView() else { return };

		replacement.setFrame(self.material_view.frame());
		replacement.setAlphaValue(self.material_view.alphaValue());

		let had_focus = self.native.firstResponder().is_some_and(|first| {
			ptr::eq(
				(&*first as *const NSResponder).cast::<AnyObject>(),
				(&*self.foreground as *const NSView).cast::<AnyObject>(),
			)
		});

		if self.clip_mask.is_none() {
			set_surface_content(&self.material_view, self.material, &self.host, false);
			set_surface_content(&replacement, material, &self.host, true);
		}

		content.addSubview(&replacement);
		if self.clip_mask.is_some() {
			self.host.removeFromSuperview();
			content.addSubview(&self.host);
		}
		self.material_view.removeFromSuperview();

		self.material_view = replacement;
		self.material = material;
		self.appearance = appearance;
		self.shadow_dirty = true;

		if had_focus {
			self.focus_text();
		}
		self.appearance.apply(&self.material_view, &self.native);
	}

	/// Observe both windows because AppKit can move an attached child after the parent settles.
	pub(crate) fn observe_geometry(&mut self, changed: impl Fn() + 'static) {
		let Some(main) = MainThreadMarker::new() else { return };
		let observer = DecodexPanelGeometryObserver::alloc(main).set_ivars(Box::new(changed));
		let observer: Retained<DecodexPanelGeometryObserver> =
			unsafe { objc2::msg_send![super(observer), init] };
		let center = NSNotificationCenter::defaultCenter();

		unsafe {
			for window in [&self.parent, &self.native] {
				for name in [
					NSWindowDidMoveNotification,
					NSWindowDidResizeNotification,
					NSWindowDidChangeScreenNotification,
				] {
					center.addObserver_selector_name_object(
						&observer,
						objc2::sel!(geometryChanged:),
						Some(name),
						Some(&**window),
					);
				}
			}
			center.addObserver_selector_name_object(
				&observer,
				objc2::sel!(geometryChanged:),
				Some(NSWindowDidChangeOcclusionStateNotification),
				Some(&*self.parent),
			);
		}
		self.geometry_observer = Some(observer);
	}

	/// Window managers can park an ordered window at the very edge of a display.
	pub(crate) fn parent_has_screen_area(&self) -> bool {
		self.parent.isVisible()
			&& !self.parent.isMiniaturized()
			&& self
				.parent
				.screen()
				.is_some_and(|screen| has_screen_area(self.parent.frame(), screen.frame()))
	}

	/// GPUI bounds are measured in the parent foreground view's logical points.
	pub(crate) fn place(&mut self, bounds: Bounds<Pixels>) -> bool {
		let local = panel_rect(bounds, self.parent_view.bounds(), self.parent_view.isFlipped());
		let frame =
			self.parent.convertRectToScreen(self.parent_view.convertRect_toView(local, None));
		let current = self.native.frame();
		let size_changed = panel_size_changed(current.size, frame.size);
		let origin_changed = panel_origin_changed(current.origin, frame.origin);
		let resize = size_changed
			|| self.frame.is_none_or(|prior| panel_size_changed(prior.size, frame.size));

		self.frame = Some(frame);

		if origin_changed || resize {
			let started = Instant::now();
			// A child normally follows its parent automatically. Compare the actual
			// frame to recover when AppKit moves the child independently.
			if size_changed {
				self.native.setFrame_display(frame, false);
			} else if origin_changed {
				self.native.setFrameOrigin(frame.origin);
			}
			if resize && let Some(content) = self.native.contentView() {
				self.shadow_dirty = true;
				self.material_view.setFrame(content.bounds());
				// Call the resize hook, not setFrame:, so the drawable and GPUI
				// viewport use the same size. The foreground has one layout owner.
				self.foreground.setFrameSize(content.bounds().size);
				self.foreground.setFrameOrigin(NSPoint::new(0., 0.));
			}

			crate::frame_trace::native_panel_place(started, resize);

			return true;
		}

		false
	}

	pub(crate) fn focus_text(&self) {
		self.native.makeFirstResponder(Some(&self.foreground));
	}

	/// Return the keyboard only when this modal or one of its nested menus owns it.
	pub(crate) fn restore_modal_parent_focus(&self) {
		let Some(main) = MainThreadMarker::new() else { return };
		let app = NSApplication::sharedApplication(main);
		if !app.isActive() {
			return;
		}
		let mut key = app.keyWindow();
		while let Some(window) = key {
			if ptr::eq(&*window, &*self.native) {
				self.parent.makeKeyWindow();
				return;
			}
			key = window.parentWindow();
		}
	}

	/// Keep the Metal drawable fixed while the material's visible contour changes.
	pub(crate) fn clip_content(&mut self, bounds: Bounds<Pixels>) {
		let Some(content) = self.native.contentView() else { return };
		let initialize = self.clip_mask.is_none();
		if self.clip_mask.is_none() {
			// Glass resizes its content holder to its contour. Keep the GPUI view
			// at the window origin and clip a sibling foreground instead: moving
			// Metal outside that holder can leave it blank and break hit testing.
			set_surface_content(&self.material_view, self.material, &self.host, false);
			unsafe {
				content.addSubview(&self.host);
				self.host.setFrame(content.bounds());
				self.host.setWantsLayer(true);
				self.foreground.setFrameOrigin(NSPoint::new(0., 0.));
				let mask: Retained<AnyObject> =
					objc2::msg_send![AnyClass::get(c"CALayer").expect("QuartzCore"), layer];
				let color = NSColor::whiteColor().CGColor();
				let _: () = objc2::msg_send![&*mask, setBackgroundColor: &*color];
				let layer: Retained<AnyObject> = objc2::msg_send![&*self.host, layer];
				let _: () = objc2::msg_send![&*layer, setMask: &*mask];
				self.clip_mask = Some(mask);
			}
		}
		let frame = NSRect::new(
			NSPoint::new(
				f64::from(f32::from(bounds.origin.x)),
				content.bounds().size.height - f64::from(f32::from(bounds.bottom())),
			),
			NSSize::new(
				f64::from(f32::from(bounds.size.width)),
				f64::from(f32::from(bounds.size.height)),
			),
		);
		if initialize || self.material_view.frame() != frame {
			unsafe {
				let transaction = AnyClass::get(c"CATransaction").expect("QuartzCore");
				let _: () = objc2::msg_send![transaction, begin];
				let _: () = objc2::msg_send![transaction, setDisableActions: true];
				// Glass and foreground must expose the same edge in one transaction.
				self.material_view.setFrame(frame);
				if let Some(mask) = &self.clip_mask {
					let _: () = objc2::msg_send![&**mask, setFrame: frame];
					let _: () = objc2::msg_send![&**mask, setCornerRadius: self.radius];
				}
				let _: () = objc2::msg_send![transaction, commit];
			}
			self.shadow_dirty = true;
		}
		let window_frame = self.native.frame();
		let region = NSRect::new(
			NSPoint::new(
				window_frame.origin.x + frame.origin.x,
				window_frame.origin.y + frame.origin.y,
			),
			frame.size,
		);
		self.hit_region.move_to(Some(region), &self.native);
	}

	/// Clip the composite behind another surface. This does not resize the glass
	/// contour or foreground, unlike an island's animated contour.
	pub(crate) fn occlude_content(&mut self, bounds: Bounds<Pixels>) {
		let Some(content) = self.native.contentView() else { return };
		let frame = NSRect::new(
			NSPoint::new(
				f64::from(f32::from(bounds.left())),
				content.bounds().size.height - f64::from(f32::from(bounds.bottom())),
			),
			NSSize::new(
				f64::from(f32::from(bounds.size.width)),
				f64::from(f32::from(bounds.size.height)),
			),
		);
		if self.occlusion_frame != Some(frame) {
			content.setWantsLayer(true);
			unsafe {
				let transaction = AnyClass::get(c"CATransaction").expect("QuartzCore");
				let _: () = objc2::msg_send![transaction, begin];
				let _: () = objc2::msg_send![transaction, setDisableActions: true];
				if self.occlusion_mask.is_none() {
					let mask: Retained<AnyObject> =
						objc2::msg_send![AnyClass::get(c"CALayer").expect("QuartzCore"), layer];
					let color = NSColor::whiteColor().CGColor();
					let _: () = objc2::msg_send![&*mask, setBackgroundColor: &*color];
					let layer: Retained<AnyObject> = objc2::msg_send![&*content, layer];
					let _: () = objc2::msg_send![&*layer, setMask: &*mask];
					self.occlusion_mask = Some(mask);
				}
				if let Some(mask) = &self.occlusion_mask {
					let _: () = objc2::msg_send![&**mask, setFrame: frame];
				}
				let _: () = objc2::msg_send![transaction, commit];
			}
			self.occlusion_frame = Some(frame);
		}
		let window = self.native.frame();
		let region = NSRect::new(
			NSPoint::new(window.origin.x + frame.origin.x, window.origin.y + frame.origin.y),
			frame.size,
		);
		self.hit_region.move_to(Some(region), &self.native);
	}

	pub(crate) fn occlude_attached_content(
		&mut self,
		contour: Bounds<Pixels>,
		viewport: Option<Bounds<Pixels>>,
	) {
		if let Some(viewport) = viewport {
			self.occlude_content(contour.intersect(&viewport));
		} else if self.occlusion_mask.is_some() {
			self.occlude_content(contour);
		}
	}

	pub(crate) fn clear_content_occlusion(&mut self) {
		if self.occlusion_mask.take().is_none() {
			return;
		}
		if let Some(content) = self.native.contentView() {
			// This is the mask installed by occlude_content on the outer view.
			unsafe {
				let layer: Retained<AnyObject> = objc2::msg_send![&*content, layer];
				let _: () = objc2::msg_send![&*layer, setMask: ptr::null::<AnyObject>()];
			}
		}
		self.occlusion_frame = None;
		self.hit_region.move_to(None, &self.native);
	}

	pub(crate) fn set_title(&self, title: &str) {
		self.native.setTitle(&NSString::from_str(title));
	}

	pub(crate) fn set_opacity(&self, opacity: f32) {
		// Only a changed alpha needs an AppKit write. Transcript frames must not
		// repeatedly update the native window's composition state.
		if self.opacity.replace(opacity) == opacity {
			return;
		}

		unsafe {
			let _: () = objc2::msg_send![&*self.native, setAlphaValue: f64::from(opacity)];
		}
	}

	/// Conceal material and shadow while the visible window prepares its drawable.
	pub(crate) fn conceal_content(&mut self) {
		self.material_view.setAlphaValue(0.);
		self.host.setAlphaValue(0.);
		self.presented = false;
		if self.surface == Surface::Popover {
			unsafe {
				let _: () = objc2::msg_send![&*self.native, setHasShadow: false];
			}
		}
	}

	/// Order the window for layout without showing its unfinished content.
	pub(crate) fn prepare_open(&mut self) {
		if !self.visible || !self.native.isVisible() {
			unsafe {
				let layer: Option<Retained<AnyObject>> =
					objc2::msg_send![&*self.material_view, layer];
				if let Some(layer) = layer {
					for key in ["opacity", "transform.translation.y"] {
						let _: () = objc2::msg_send![&*layer, removeAnimationForKey: &*NSString::from_str(key)];
					}
				}
			}
			self.conceal_content();
			// AppKit must keep the window drawable; conceal its content and shadow.
			self.set_opacity(1.);
		}
		self.set_visible(true);
	}

	/// Reveal the prepared content as one surface, without resizing its texture.
	pub(crate) fn set_open(&mut self, open: bool) {
		self.set_open_at_opacity(open, 1.);
	}

	pub(crate) fn set_open_at_opacity(&mut self, open: bool, opacity: f32) {
		if !open {
			self.set_visible(false);
			self.presented = false;
			return;
		}
		self.prepare_open();
		self.set_opacity(opacity);
		if !self.presented {
			self.presented = true;
			self.material_view.setAlphaValue(1.);
			self.host.setAlphaValue(1.);
			if self.surface == Surface::Popover {
				unsafe {
					let _: () = objc2::msg_send![&*self.native, setHasShadow: true];
				}
			}
			self.refresh_shadow();
			// An owner that fades the complete surface must not receive a second
			// native arrival animation on top of the same transition.
			if crate::ui_frame::reduced() || opacity < 1. {
				return;
			}
			unsafe {
				let layer: Option<Retained<AnyObject>> =
					objc2::msg_send![&*self.material_view, layer];
				let Some(layer) = layer else { return };
				let timing: Retained<AnyObject> = objc2::msg_send![AnyClass::get(c"CAMediaTimingFunction").expect("QuartzCore"), functionWithName: &*NSString::from_str("easeOut")];
				// Keep arrival in the composite layer. Layout and Metal redraws
				// use the final geometry throughout the presentation animation.
				for (key, from, to) in [
					("opacity", 0., 1.),
					("transform.translation.y", -f64::from(ui_theme::POPOVER_OFFSET), 0.),
				] {
					let key = NSString::from_str(key);
					let animation: Retained<AnyObject> = objc2::msg_send![AnyClass::get(c"CABasicAnimation").expect("QuartzCore"), animationWithKeyPath: &*key];
					let number = AnyClass::get(c"NSNumber").expect("Foundation");
					let from: Retained<AnyObject> =
						objc2::msg_send![number, numberWithDouble: from];
					let to: Retained<AnyObject> = objc2::msg_send![number, numberWithDouble: to];
					let _: () = objc2::msg_send![&*animation, setFromValue: &*from];
					let _: () = objc2::msg_send![&*animation, setToValue: &*to];
					let _: () = objc2::msg_send![&*animation, setDuration: ui_theme::POPOVER_ARRIVAL.as_secs_f64()];
					let _: () = objc2::msg_send![&*animation, setTimingFunction: &*timing];
					let _: () = objc2::msg_send![&*layer, addAnimation: &*animation, forKey: &*key];
				}
			}
		}
		self.refresh_shadow();
	}

	fn refresh_shadow(&mut self) {
		if self.surface == Surface::Popover && self.shadow_dirty {
			// Reused popup windows change their rounded contour after Metal resizes.
			// Rebuild the system shadow once the final foreground has been painted.
			self.native.invalidateShadow();
			self.shadow_dirty = false;
		}
	}

	pub(crate) fn set_visible(&mut self, visible: bool) {
		let visible = visible && self.parent.isVisible() && !self.parent.isMiniaturized();

		unsafe {
			if visible {
				let attached = self
					.native
					.parentWindow()
					.as_deref()
					.is_some_and(|parent| ptr::eq(parent, &*self.parent));

				if self.visible && self.native.isVisible() && attached {
					return;
				}
				// orderOut and parent activation can change native ordering without
				// changing GPUI state. Restore the relationship, not global frontmost.
				if !attached {
					let _: () = objc2::msg_send![&*self.parent, addChildWindow: &*self.native, ordered: 1_isize];
				}

				let _: () = objc2::msg_send![&*self.native, orderWindow: 1_isize, relativeTo: self.parent.windowNumber()];
				if self.surface == Surface::InputBar
					&& let Some(frame) = self.frame
					&& panel_origin_changed(self.native.frame().origin, frame.origin)
				{
					self.native.setFrameOrigin(frame.origin);
				}
			} else if self.visible || self.native.isVisible() {
				let _: () = objc2::msg_send![&*self.native, orderOut: ptr::null::<NSWindow>()];
			}
		}
		self.visible = visible;
	}
}

impl Drop for MaterialPanel {
	fn drop(&mut self) {
		ATTACHED_WINDOWS.with(|windows| {
			windows.borrow_mut().remove(&(&*self.native as *const NSWindow as usize));
		});

		unsafe {
			if let Some(observer) = &self.geometry_observer {
				NSNotificationCenter::defaultCenter().removeObserver(observer);
			}
			let _: () = objc2::msg_send![
				AnyClass::get(c"NSEvent").expect("AppKit"), removeMonitor: &*self.side_buttons
			];
			let center: Retained<AnyObject> = objc2::msg_send![
				AnyClass::get(c"NSNotificationCenter").expect("Foundation"),
				defaultCenter
			];
			let _: () = objc2::msg_send![&*center, removeObserver: &*self.window_observer];
		}

		self.set_visible(false);

		unsafe {
			let _: () = objc2::msg_send![&*self.parent, removeChildWindow: &*self.native];
		}
	}
}

fn panel_rect(bounds: Bounds<Pixels>, parent: NSRect, flipped: bool) -> NSRect {
	let x = parent.origin.x + f64::from(f32::from(bounds.left()));
	let y = if flipped {
		parent.origin.y + f64::from(f32::from(bounds.top()))
	} else {
		parent.max().y - f64::from(f32::from(bounds.bottom()))
	};
	let size = NSSize::new(
		f64::from(f32::from(bounds.size.width)),
		f64::from(f32::from(bounds.size.height)),
	);

	NSRect::new(NSPoint::new(x, y), size)
}

fn panel_origin_changed(actual: NSPoint, target: NSPoint) -> bool {
	(actual.x - target.x).abs() > 0.5 || (actual.y - target.y).abs() > 0.5
}

fn panel_size_changed(actual: NSSize, target: NSSize) -> bool {
	(actual.width - target.width).abs() > 0.5 || (actual.height - target.height).abs() > 0.5
}

fn has_screen_area(window: NSRect, screen: NSRect) -> bool {
	let width = window.max().x.min(screen.max().x) - window.min().x.max(screen.min().x);
	let height = window.max().y.min(screen.max().y) - window.min().y.max(screen.min().y);

	width > 1. && height > 1.
}

fn route_side_buttons(
	window: &Retained<NSWindow>,
	foreground: &Retained<NSView>,
	hit_region: Rc<PointerRegion>,
) -> Option<Retained<AnyObject>> {
	let number = window.windowNumber();
	let window = window.clone();
	let foreground = foreground.clone();
	let handler = RcBlock::new(move |event: *mut AnyObject| -> *mut AnyObject {
		unsafe {
			if hit_region.bounds.get().is_some() {
				hit_region.apply(&window);
			}
			let target: isize = objc2::msg_send![event, windowNumber];
			let button: isize = objc2::msg_send![event, buttonNumber];
			if target != number || ![3, 4].contains(&button) {
				return event;
			}
			let kind: NSEventType = objc2::msg_send![event, type];
			// Deliver to GPUI before the material's native responder chain. GPUI
			// keeps the navigation policy; consuming here prevents a second delivery.
			if kind == NSEventType::OtherMouseDown {
				let _: () = objc2::msg_send![&*foreground, otherMouseDown: event];
			} else {
				let _: () = objc2::msg_send![&*foreground, otherMouseUp: event];
			}
			ptr::null_mut()
		}
	});
	unsafe {
		Some(objc2::msg_send![
			AnyClass::get(c"NSEvent")?,
			addLocalMonitorForEventsMatchingMask: (NSEventMask::OtherMouseDown | NSEventMask::OtherMouseUp | NSEventMask::MouseMoved | NSEventMask::LeftMouseDown),
			handler: &*handler
		])
	}
}

// AppKit derives the window shadow from the outer content view, not from its
// rounded material child. Keep both contours identical, including island resizing.
fn clip_rounded_view(content: &NSView, radius: f64) {
	content.setWantsLayer(true);
	unsafe {
		let layer: Retained<AnyObject> = objc2::msg_send![content, layer];
		let _: () = objc2::msg_send![&*layer, setCornerRadius: radius];
		let _: () = objc2::msg_send![&*layer, setMasksToBounds: true];
	}
}

pub(crate) fn material_class(material: Material) -> Option<&'static AnyClass> {
	match material {
		Material::Thin if super::native_bridge::material_available() =>
			AnyClass::get(c"DecodexThinMaterialView"),
		Material::Thin => None,
		Material::ClassicGlass => Some(NSVisualEffectView::class()),
		Material::LiquidGlass
			if env::var_os("DECODEX_DISABLE_LIQUID_GLASS").is_none() && !reduced_transparency() =>
			AnyClass::get(c"NSGlassEffectView"),
		Material::LiquidGlass => None,
	}
}

pub(crate) fn create_surface(
	role: Surface,
	material: Material,
	radius: f64,
) -> Option<Retained<NSView>> {
	if material == Material::ClassicGlass {
		let effect = NSVisualEffectView::new(MainThreadMarker::new()?);
		effect.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
		effect.setMaterial(match role {
			Surface::Window => NSVisualEffectMaterial::UnderWindowBackground,
			Surface::InputBar | Surface::Popover | Surface::MenuBar =>
				NSVisualEffectMaterial::Popover,
		});
		effect.setState(NSVisualEffectState::Active);
		effect.setAutoresizingMask(
			NSAutoresizingMaskOptions::ViewWidthSizable
				| NSAutoresizingMaskOptions::ViewHeightSizable,
		);
		if radius > 0. {
			clip_rounded_view(&effect, radius);
		}
		return Some(Retained::into_super(effect));
	}
	let class = material_class(material)?;

	unsafe {
		let allocated: Allocated<NSView> = objc2::msg_send![class, alloc];
		let surface: Retained<NSView> = objc2::msg_send![allocated, initWithFrame: NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.))];
		let _: () = objc2::msg_send![&*surface, setCornerRadius: radius];
		let _: () = objc2::msg_send![&*surface, setAutoresizingMask: 18_usize];

		Some(surface)
	}
}

fn set_surface_radius(view: &NSView, material: Material, radius: f64) {
	if material == Material::ClassicGlass {
		clip_rounded_view(view, radius);
	} else {
		unsafe {
			let _: () = objc2::msg_send![view, setCornerRadius: radius];
		}
	}
}

fn set_surface_content(view: &NSView, material: Material, host: &NSView, attached: bool) {
	if material == Material::ClassicGlass {
		if attached {
			host.setFrame(view.bounds());
			view.addSubview(host);
		} else {
			host.removeFromSuperview();
		}
	} else {
		unsafe {
			let _: () = objc2::msg_send![view, setContentView: attached.then_some(host)];
		}
	}
}

pub(crate) fn apply_classic_blur(view: &NSView, surface: Surface) {
	set_classic_blur(view, surface.classic_blur());
}

fn set_classic_blur(view: &NSView, blur: ClassicBlur) {
	let Some(effect) = view.downcast_ref::<NSVisualEffectView>() else { return };
	let soft = blur == ClassicBlur::Soft;
	if effect.maskImage().is_some() == soft {
		return;
	}
	// AppKit applies this mask to the effect alone. The input and its controls
	// keep their opacity while more of the background shows through on Soft.
	let mask = soft.then(|| {
		let draw = RcBlock::new(|rect: NSRect| {
			NSColor::whiteColor().colorWithAlphaComponent(0.7).setFill();
			NSRectFill(rect);
			Bool::YES
		});
		NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(1., 1.), false, &draw)
	});
	effect.setMaskImage(mask.as_deref());
}

fn classic_effect(view: &NSView) -> Option<&NSVisualEffectView> {
	let effect = view.downcast_ref::<NSVisualEffectView>()?;
	(effect.blendingMode() == NSVisualEffectBlendingMode::BehindWindow
		&& matches!(
			effect.material(),
			NSVisualEffectMaterial::UnderWindowBackground | NSVisualEffectMaterial::Popover
		))
	.then_some(effect)
}

pub(crate) fn observed_material(window: &Window) -> Option<&'static str> {
	let content = native(window)?.contentView()?;

	for view in content.subviews().iter() {
		if classic_effect(&view).is_some() {
			return Some("classic-glass");
		}
		for (name, label) in
			[(c"DecodexThinMaterialView", "thin"), (c"NSGlassEffectView", "liquid-glass")]
		{
			if let Some(class) = AnyClass::get(name) {
				let matches: bool = unsafe { objc2::msg_send![&*view, isKindOfClass: class] };

				if matches {
					return Some(label);
				}
			}
		}
	}

	None
}

/// Read the native material for opt-in frame diagnostics.
pub(crate) fn observed_style(window: &Window) -> Option<isize> {
	let content = native(window)?.contentView()?;
	let class = AnyClass::get(c"NSGlassEffectView")?;

	content.subviews().iter().find_map(|view| unsafe {
		let glass: bool = objc2::msg_send![&*view, isKindOfClass: class];

		glass.then(|| objc2::msg_send![&*view, style])
	})
}

/// Read the applied tint for opt-in material qualification.
pub(crate) fn observed_tint(window: &Window) -> Option<bool> {
	let content = native(window)?.contentView()?;
	let class = AnyClass::get(c"NSGlassEffectView")?;
	content.subviews().iter().find_map(|view| unsafe {
		let glass: bool = objc2::msg_send![&*view, isKindOfClass: class];
		glass.then(|| {
			let tint: Option<Retained<AnyObject>> = objc2::msg_send![&*view, tintColor];
			tint.is_some()
		})
	})
}

/// Inspect this window's render backing only while the user enables frame diagnostics.
pub(crate) fn observed_rendering(window: &Window) -> Option<Value> {
	let gpu = view(window)?;
	let native = gpu.window()?;
	let classic_blur = native.contentView()?.subviews().iter().find_map(|view| {
		classic_effect(&view).map(|effect| {
			if effect.maskImage().is_some() { ClassicBlur::Soft } else { ClassicBlur::Frosted }
				.label()
		})
	});
	let viewport = window.viewport_size();
	let bounds = gpu.bounds();
	let backing = gpu.convertRectToBacking(bounds);

	unsafe {
		let background: Retained<AnyObject> = objc2::msg_send![&*native, backgroundColor];
		let background_alpha: f64 = objc2::msg_send![&*background, alphaComponent];
		let layer: Option<Retained<AnyObject>> = objc2::msg_send![&*gpu, layer];
		let layer = layer?;
		let contents_scale: f64 = objc2::msg_send![&*layer, contentsScale];
		let rasterization_scale: f64 = objc2::msg_send![&*layer, rasterizationScale];
		let rasterized: bool = objc2::msg_send![&*layer, shouldRasterize];
		let layer_opaque: bool = objc2::msg_send![&*layer, isOpaque];
		let mut ancestry = Vec::new();
		let mut ancestor = Some(gpu.clone());

		while let Some(view) = ancestor {
			let view_layer: Option<Retained<AnyObject>> = objc2::msg_send![&*view, layer];
			let composition = view_layer.map(|layer| {
				let frame: NSRect = objc2::msg_send![&*layer, frame];
				let bounds: NSRect = objc2::msg_send![&*layer, bounds];
				let affine: CGAffineTransform = objc2::msg_send![&*layer, affineTransform];
				let opacity: f32 = objc2::msg_send![&*layer, opacity];
				let shadow_opacity: f32 = objc2::msg_send![&*layer, shadowOpacity];
				let presentation: Option<Retained<AnyObject>> =
					objc2::msg_send![&*layer, presentationLayer];
				let presentation_opacity: Option<f32> = presentation
					.as_ref()
					.map(|layer| objc2::msg_send![&**layer, opacity]);
				let animations: Option<Retained<NSArray<NSString>>> =
					objc2::msg_send![&*layer, animationKeys];
				let rasterized: bool = objc2::msg_send![&*layer, shouldRasterize];
				let filters: Option<Retained<NSArray<AnyObject>>> = objc2::msg_send![&*layer, filters];
				let mask: Option<Retained<AnyObject>> = objc2::msg_send![&*layer, mask];
				let mask_frame = mask.map(|mask| {
					let frame: NSRect = objc2::msg_send![&*mask, frame];
					[frame.origin.x, frame.origin.y, frame.size.width, frame.size.height]
				});

				serde_json::json!({
					"class": layer.class().name().to_string_lossy(),
					"frame": [frame.origin.x, frame.origin.y, frame.size.width, frame.size.height],
					"bounds": [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height],
					"affine": [affine.a, affine.b, affine.c, affine.d, affine.tx, affine.ty],
					"opacity": opacity,
					"shadow_opacity": shadow_opacity,
					"presentation_opacity": presentation_opacity,
					"animations": animations.map(|keys| keys.iter().map(|key| key.to_string()).collect::<Vec<_>>()).unwrap_or_default(),
					"rasterized": rasterized,
					"mask_frame": mask_frame,
					"filters": filters.map(|filters| filters.iter().map(|filter| filter.class().name().to_string_lossy().into_owned()).collect::<Vec<_>>()).unwrap_or_default(),
				})
			});
			let frame = view.frame();
			let bounds = view.bounds();

			ancestry.push(serde_json::json!({
				"class": view.class().name().to_string_lossy(),
				"frame": [frame.origin.x, frame.origin.y, frame.size.width, frame.size.height],
				"bounds": [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height],
				"alpha": view.alphaValue(),
				"layer": composition,
			}));

			ancestor = view.superview();
		}

		let siblings = gpu
			.superview()
			.map(|parent| {
				parent
					.subviews()
					.iter()
					.map(|view| view.class().name().to_string_lossy().into_owned())
					.collect::<Vec<_>>()
			})
			.unwrap_or_default();
		let drawable = AnyClass::get(c"CAMetalLayer").and_then(|class| {
			let metal: bool = objc2::msg_send![&*layer, isKindOfClass: class];

			metal.then(|| {
				let size: NSSize = objc2::msg_send![&*layer, drawableSize];

				[size.width, size.height]
			})
		});

		Some(serde_json::json!({
			"classic_blur": classic_blur,
			"window_shadow": native.hasShadow(),
			"window_alpha": native.alphaValue(),
			"window_background_alpha": background_alpha,
			"window_opaque": native.isOpaque(),
			"gpui_scale": window.scale_factor(),
			"gpui_viewport": [f32::from(viewport.width), f32::from(viewport.height)],
			"window_backing_scale": native.backingScaleFactor(),
			"view_bounds": [bounds.size.width, bounds.size.height],
			"view_backing_size": [backing.size.width, backing.size.height],
			"layer_contents_scale": contents_scale,
			"layer_rasterization_scale": rasterization_scale,
			"layer_rasterized": rasterized,
			"layer_opaque": layer_opaque,
			"metal_drawable_size": drawable,
			"foreground_ancestry": ancestry,
			"sibling_paint_order": siblings,
		}))
	}
}

/// Attached panels own their material independently of window backdrops.
pub(crate) fn owns_material(window: &Window) -> bool {
	ATTACHED_WINDOWS
		.with(|windows| windows.borrow().values().any(|handle| *handle == window.window_handle()))
}

pub(crate) fn available(surface: Surface) -> bool {
	material_class(surface.material()).is_some()
}

pub(crate) fn apply_glass_style(glass: &NSView, surface: Surface, key: bool) -> bool {
	let clear = match surface {
		Surface::Window => GlassScope::Window.configured() == GlassStyle::Clear,
		Surface::InputBar => key,
		Surface::Popover => GlassScope::Popover.configured() == GlassStyle::Clear,
		Surface::MenuBar => GlassScope::MenuBar.configured() == GlassStyle::Clear,
	};

	set_glass_style(glass, clear, surface == Surface::InputBar)
}

fn set_glass_style(glass: &NSView, clear: bool, input_bar: bool) -> bool {
	unsafe {
		let style: isize = objc2::msg_send![glass, style];

		if style == isize::from(clear) {
			return false;
		}

		let _: () = objc2::msg_send![glass, setStyle: isize::from(clear)];
		let tint: Option<Retained<AnyObject>> = (clear && input_bar).then(|| {
			objc2::msg_send![AnyClass::get(c"NSColor").expect("AppKit"), colorWithSRGBRed: 0.10_f64, green: 0.11_f64, blue: 0.13_f64, alpha: 0.18_f64]
		});
		let _: () = objc2::msg_send![glass, setTintColor: tint.as_deref()];
		true
	}
}

fn set_surface_tint(view: &NSView, color: Option<gpui::Rgba>) {
	let tint = color.map(|color| {
		NSColor::colorWithSRGBRed_green_blue_alpha(
			f64::from(color.r),
			f64::from(color.g),
			f64::from(color.b),
			f64::from(color.a),
		)
	});
	unsafe {
		let _: () = objc2::msg_send![view, setTintColor: tint.as_deref()];
	}
}

fn reduced_transparency() -> bool {
	unsafe {
		let workspace: Retained<AnyObject> =
			objc2::msg_send![AnyClass::get(c"NSWorkspace").expect("AppKit"), sharedWorkspace];

		objc2::msg_send![&*workspace, accessibilityDisplayShouldReduceTransparency]
	}
}

fn view(window: &Window) -> Option<Retained<NSView>> {
	let handle = HasWindowHandle::window_handle(window).ok()?;
	let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return None };

	// Called on the main thread while the GPUI window owns the native view.
	unsafe { Retained::retain(handle.ns_view.as_ptr().cast::<NSView>()) }
}

fn native(window: &Window) -> Option<Retained<NSWindow>> {
	view(window)?.window()
}

// GPUI delivers its activation state asynchronously, after AppKit's focus frame.
// Update the material in that native transaction, without waiting for GPUI render.
fn update_focus_material(window: &NSWindow) {
	let Some(content) = window.contentView() else { return };
	let Some(class) = AnyClass::get(c"NSGlassEffectView") else { return };
	let Some(glass) = content
		.subviews()
		.iter()
		.find(|view| unsafe { objc2::msg_send![&**view, isKindOfClass: class] })
	else {
		return;
	};

	apply_glass_style(&glass, Surface::InputBar, window.isKeyWindow());
}

/// Keep native focus, material, and the workspace's main-window status in sync.
fn observe_panel_window(window: &NSWindow, surface: Surface) -> Option<Retained<AnyObject>> {
	unsafe extern "C-unwind" fn focus_changed(_: &AnyObject, _: Sel, notification: &AnyObject) {
		let child: Option<Retained<NSWindow>> = unsafe { objc2::msg_send![notification, object] };

		if let Some(child) = child {
			update_focus_material(&child);
		}
	}
	unsafe extern "C-unwind" fn restore_main(_: &AnyObject, _: Sel, notification: &AnyObject) {
		unsafe {
			let child: Option<Retained<NSWindow>> = objc2::msg_send![notification, object];

			if let Some(parent) = child.and_then(|child| child.parentWindow())
				&& parent.isVisible()
			{
				parent.makeMainWindow();
			}
		}
	}

	let class = if let Some(class) = AnyClass::get(c"DecodexPanelWindowObserver") {
		class
	} else {
		let mut builder =
			ClassBuilder::new(c"DecodexPanelWindowObserver", AnyClass::get(c"NSObject")?)?;

		unsafe {
			builder.add_method(
				objc2::sel!(restoreMain:),
				restore_main as unsafe extern "C-unwind" fn(_, _, _),
			);
			builder.add_method(
				objc2::sel!(focusChanged:),
				focus_changed as unsafe extern "C-unwind" fn(_, _, _),
			);
		}

		builder.register()
	};

	unsafe {
		let observer: Retained<AnyObject> = objc2::msg_send![class, new];
		let center: Retained<AnyObject> =
			objc2::msg_send![AnyClass::get(c"NSNotificationCenter")?, defaultCenter];
		let name = NSString::from_str("NSWindowDidBecomeMainNotification");
		let _: () = objc2::msg_send![&*center, addObserver: &*observer, selector: objc2::sel!(restoreMain:), name: &*name, object: window];

		if surface == Surface::InputBar {
			for name in ["NSWindowDidBecomeKeyNotification", "NSWindowDidResignKeyNotification"] {
				let name = NSString::from_str(name);
				let _: () = objc2::msg_send![&*center, addObserver: &*observer, selector: objc2::sel!(focusChanged:), name: &*name, object: window];
			}
		}

		Some(observer)
	}
}
