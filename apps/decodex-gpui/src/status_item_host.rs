//! AppKit status item and its independent GPUI panel.
use std::{
	cell::{Cell, OnceCell, RefCell},
	ptr::NonNull,
	rc::Rc,
	sync::OnceLock,
};

use block2::RcBlock;
use gpui::Window;
use objc2::{
	DefinedClass, MainThreadOnly, Message, define_class, msg_send,
	rc::Retained,
	runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel},
	sel,
};
use objc2_app_kit::{
	NSAccessibility, NSApplicationDidChangeScreenParametersNotification, NSAutoresizingMaskOptions,
	NSCellImagePosition, NSColor, NSEvent, NSEventMask, NSEventType, NSImage,
	NSPopUpMenuWindowLevel, NSScreen, NSSquareStatusItemLength, NSStatusBar, NSStatusItem, NSView,
	NSWindow, NSWindowCollectionBehavior, NSWindowDidChangeScreenNotification,
	NSWindowDidMoveNotification,
};
use objc2_foundation::{
	MainThreadMarker, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol, NSPoint,
	NSRect, NSSize, ns_string,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

const SCREEN_MARGIN: f64 = 8.;
const MENU_BAR_GAP: f64 = 4.;

#[derive(Clone)]
struct HostedPanel {
	window: Retained<NSWindow>,
	foreground: Retained<NSView>,
}

struct State {
	item: Retained<NSStatusItem>,
	panel: RefCell<Option<HostedPanel>>,
	requested_size: Cell<NSSize>,
	screen_height: Cell<Option<f64>>,
	geometry_changed: OnceCell<Box<dyn Fn(Option<f64>, NSSize)>>,
	monitors: RefCell<Vec<Retained<AnyObject>>>,
	toggle: Box<dyn Fn()>,
	dismiss: Box<dyn Fn()>,
}

define_class!(
	#[unsafe(super = NSObject)]
	#[thread_kind = MainThreadOnly]
	#[ivars = Rc<State>]
	struct DecodexStatusItemTarget;

	unsafe impl NSObjectProtocol for DecodexStatusItemTarget {}

	impl DecodexStatusItemTarget {
		#[unsafe(method(togglePanel:))]
		fn toggle_panel(&self, _: &AnyObject) {
			(self.ivars().toggle)();
		}

		#[unsafe(method(screenChanged:))]
		fn screen_changed(&self, notification: &NSNotification) {
			let state = self.ivars();
			let panel = state.panel.borrow().clone();
			if let Some(panel) = panel && panel.window.isVisible() {
				// Only movement of our anchor can move this independent panel.
				if &*notification.name() != unsafe { NSApplicationDidChangeScreenParametersNotification }
					&& !state.item.button(self.mtm()).and_then(|button| button.window()).is_some_and(|anchor|
						notification.object().is_some_and(|object| std::ptr::eq(&*object, anchor.as_ref())))
				{
					return;
				}
				state.position(&panel, state.requested_size.get(), self.mtm());
			}
		}
	}
);

pub(crate) struct StatusItem {
	target: Retained<DecodexStatusItemTarget>,
}

impl StatusItem {
	pub(crate) fn new(toggle: impl Fn() + 'static, dismiss: impl Fn() + 'static) -> Option<Self> {
		let mtm = MainThreadMarker::new()?;
		let bar = NSStatusBar::systemStatusBar();
		let item = bar.statusItemWithLength(NSSquareStatusItemLength);
		let Some(button) = item.button(mtm) else {
			bar.removeStatusItem(&item);
			return None;
		};

		// The named bundle resource includes the packaged 1x and 2x representations.
		let image = NSImage::imageNamed(ns_string!("StatusBarIcon-22"))
			.or_else(|| NSImage::imageNamed(ns_string!("StatusBarIcon")))
			.or_else(|| {
				NSImage::imageWithSystemSymbolName_accessibilityDescription(
					ns_string!("person.2.circle"),
					None,
				)
			});
		if let Some(image) = image {
			image.setSize(NSSize::new(22., 22.));
			image.setTemplate(true);
			button.setImage(Some(&image));
		}
		button.setImagePosition(NSCellImagePosition::ImageOnly);
		button.setAccessibilityLabel(Some(ns_string!("Decodex")));
		button.sendActionOn(NSEventMask::LeftMouseUp);

		let state = Rc::new(State {
			item,
			panel: RefCell::default(),
			requested_size: Cell::default(),
			screen_height: Cell::default(),
			geometry_changed: OnceCell::new(),
			monitors: RefCell::default(),
			toggle: Box::new(toggle),
			dismiss: Box::new(dismiss),
		});
		let target = DecodexStatusItemTarget::alloc(mtm).set_ivars(state);
		let target: Retained<DecodexStatusItemTarget> = unsafe { msg_send![super(target), init] };
		// AppKit holds weak action and notification targets. StatusItem owns their lifetime.
		unsafe {
			button.setTarget(Some(&target));
			button.setAction(Some(sel!(togglePanel:)));
			let center = NSNotificationCenter::defaultCenter();
			for name in [
				NSApplicationDidChangeScreenParametersNotification,
				NSWindowDidChangeScreenNotification,
				NSWindowDidMoveNotification,
			] {
				center.addObserver_selector_name_object(
					&target,
					sel!(screenChanged:),
					Some(name),
					None,
				);
			}
		}
		Some(Self { target })
	}

	pub(crate) fn available_height(&self) -> Option<f64> {
		self.target.ivars().anchor(self.target.mtm()).map(|(_, screen)| screen.size.height)
	}

	pub(crate) fn on_geometry_changed(&self, action: impl Fn(Option<f64>, NSSize) + 'static) {
		let _ = self.target.ivars().geometry_changed.set(Box::new(action));
	}

	pub(crate) fn visible(&self) -> bool {
		self.target.ivars().panel.borrow().as_ref().is_some_and(|panel| panel.window.isVisible())
	}

	pub(super) fn present(&self, invalidate: impl FnOnce()) {
		let panel = self.target.ivars().panel.borrow().clone();
		let Some(panel) = panel else { return };
		let layer: Option<Retained<AnyObject>> = unsafe { msg_send![&*panel.foreground, layer] };
		let Some(layer) = layer else { return };
		let transaction = AnyClass::get(c"CATransaction").expect("QuartzCore");
		unsafe {
			let _: () = msg_send![transaction, begin];
			let _: () = msg_send![transaction, setDisableActions: true];
			invalidate();
			let _: () = msg_send![&*layer, setNeedsDisplay];
			let _: () = msg_send![&*layer, displayIfNeeded];
			let _: () = msg_send![transaction, commit];
		}
	}

	/// Keep the GPUI foreground as the only owner of its Metal drawable's size.
	pub(crate) fn attach(&self, window: &Window) -> bool {
		let Ok(handle) = HasWindowHandle::window_handle(window) else { return false };
		let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return false };
		let view = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
		let Some(native) = view.window() else { return false };
		configure_panel(&native);
		view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewNotSizable);
		// A previously presented Metal drawable must stay at the menu's top edge
		// until its replacement arrives after a window resize.
		let layer: Option<Retained<AnyObject>> = unsafe { msg_send![view, layer] };
		if let Some(layer) = layer {
			unsafe {
				let _: () = msg_send![&*layer, setContentsGravity:ns_string!("topLeft")];
			}
		}
		let panel = HostedPanel { window: native, foreground: view.retain() };
		self.target.ivars().panel.replace(Some(panel));
		true
	}

	/// Resize outside GPUI's window update, then give only this nonactivating panel focus.
	pub(crate) fn show(&self, width: f64, height: f64) -> bool {
		let state = self.target.ivars();
		let Some(panel) = state.panel.borrow().clone() else { return false };
		if !state.position(&panel, NSSize::new(width, height), self.target.mtm()) {
			return false;
		}
		panel.window.orderFrontRegardless();
		panel.window.makeKeyWindow();
		state.observe_clicks(self.target.mtm());
		true
	}

	pub(crate) fn resize(&self, width: f64, height: f64) {
		let state = self.target.ivars();
		let panel = state.panel.borrow().clone();
		if let Some(panel) = panel
			&& panel.window.isVisible()
		{
			state.position(&panel, NSSize::new(width, height), self.target.mtm());
		}
	}

	pub(crate) fn hide(&self) {
		let state = self.target.ivars();
		state.stop_observing_clicks();
		let panel = state.panel.take();
		if let Some(panel) = panel {
			panel.window.orderOut(None);
		}
	}
}

impl Drop for StatusItem {
	fn drop(&mut self) {
		unsafe { NSNotificationCenter::defaultCenter().removeObserver(&self.target) };
		self.hide();
		let item = &self.target.ivars().item;
		if let Some(button) = item.button(self.target.mtm()) {
			unsafe {
				button.setAction(None);
				button.setTarget(None);
			}
		}
		NSStatusBar::systemStatusBar().removeStatusItem(item);
	}
}

impl State {
	fn button_rect(&self, mtm: MainThreadMarker) -> Option<(NSRect, Retained<NSWindow>)> {
		let button = self.item.button(mtm)?;
		let window = button.window()?;
		let rect = window.convertRectToScreen(button.convertRect_toView(button.bounds(), None));
		Some((rect, window))
	}

	fn anchor(&self, mtm: MainThreadMarker) -> Option<(NSRect, NSRect)> {
		let (rect, window) = self.button_rect(mtm)?;
		let screens = NSScreen::screens(mtm);
		let screen = screens
			.iter()
			.find(|screen| contains(screen.frame(), rect.mid()))
			.or_else(|| window.screen())
			.or_else(|| NSScreen::mainScreen(mtm))?;
		Some((rect, screen.visibleFrame()))
	}

	fn position(&self, panel: &HostedPanel, size: NSSize, mtm: MainThreadMarker) -> bool {
		let Some((anchor, screen)) = self.anchor(mtm) else { return false };
		self.requested_size.set(size);
		let changed_screen = self
			.screen_height
			.replace(Some(screen.size.height))
			.is_some_and(|old| old != screen.size.height);
		let frame = anchored_frame(anchor, screen, size);
		let previous = panel.window.frame();
		if previous != frame {
			panel.window.setFrame_display(frame, false);
		}
		if let Some(content) = panel.window.contentView() {
			let bounds = content.bounds();
			// AppKit clips this top-aligned drawable to the real menu window.
			// Its maximum height comes from the display that owns the status item.
			let backing = NSSize::new(
				bounds.size.width,
				(screen.size.height - 2. * SCREEN_MARGIN).max(bounds.size.height),
			);
			if panel.foreground.frame().size != backing {
				panel.foreground.setFrameSize(backing);
			}
			let y = if content.isFlipped() { 0. } else { bounds.size.height - backing.height };
			let origin = NSPoint::new(0., y);
			if panel.foreground.frame().origin != origin {
				panel.foreground.setFrameOrigin(origin);
			}
		}
		if (changed_screen || previous.size != frame.size)
			&& let Some(action) = self.geometry_changed.get()
		{
			action(changed_screen.then_some(screen.size.height), frame.size);
		}
		if !panel.window.isVisible() {
			// A hidden window needs its current contents presented before ordering it front.
			let layer: Option<Retained<AnyObject>> =
				unsafe { msg_send![&*panel.foreground, layer] };
			if let Some(layer) = layer {
				unsafe {
					let _: () = msg_send![&*layer, setNeedsDisplay];
					let _: () = msg_send![&*layer, displayIfNeeded];
				}
			}
		}
		true
	}

	fn observe_clicks(self: &Rc<Self>, mtm: MainThreadMarker) {
		self.stop_observing_clicks();
		let mask = NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown;
		let weak = Rc::downgrade(self);
		let global = RcBlock::new(move |event: NonNull<NSEvent>| {
			let Some(state) = weak.upgrade() else { return };
			let event = unsafe { event.as_ref() };
			// The status item's left mouse-up will toggle it. Do not also dismiss it on down.
			if event.r#type() == NSEventType::LeftMouseDown
				&& state
					.button_rect(mtm)
					.is_some_and(|(rect, _)| contains(rect, NSEvent::mouseLocation()))
			{
				return;
			}
			(state.dismiss)();
		});
		let weak = Rc::downgrade(self);
		let local = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
			if let Some(state) = weak.upgrade()
				&& let Some(clicked) = unsafe { event.as_ref() }.window(mtm)
				&& clicked.canBecomeMainWindow()
				&& state.panel.borrow().as_ref().is_some_and(|panel| *panel.window != *clicked)
				&& !state.item.button(mtm).and_then(|b| b.window()).is_some_and(|w| *w == *clicked)
			{
				(state.dismiss)();
			}
			event.as_ptr()
		});
		let mut monitors = self.monitors.borrow_mut();
		monitors.extend(NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &global));
		// Each event is forwarded unchanged to AppKit.
		monitors
			.extend(unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &local) });
	}

	fn stop_observing_clicks(&self) {
		for monitor in self.monitors.borrow_mut().drain(..) {
			unsafe { NSEvent::removeMonitor(&monitor) }
		}
	}
}

fn contains(rect: NSRect, point: NSPoint) -> bool {
	let min = rect.min();
	let max = rect.max();
	(min.x..max.x).contains(&point.x) && (min.y..max.y).contains(&point.y)
}

fn anchored_frame(anchor: NSRect, screen: NSRect, requested: NSSize) -> NSRect {
	let min = screen.min();
	let max = screen.max();
	let width = requested.width.ceil().min((screen.size.width - 2. * SCREEN_MARGIN).max(1.));
	let height = requested.height.ceil().min((screen.size.height - 2. * SCREEN_MARGIN).max(1.));
	let left = min.x + SCREEN_MARGIN;
	let bottom = min.y + SCREEN_MARGIN;
	NSRect::new(
		NSPoint::new(
			(anchor.mid().x - width / 2.).clamp(left, left.max(max.x - SCREEN_MARGIN - width)),
			(anchor.min().y - MENU_BAR_GAP - height)
				.clamp(bottom, bottom.max(max.y - SCREEN_MARGIN - height)),
		),
		NSSize::new(width, height),
	)
}

fn configure_panel(panel: &NSWindow) {
	// The pinned GPUIPanel overrides canBecomeMainWindow for all popups. Preserve that
	// class for other popups, and give only the status item key-without-main behavior.
	static PANEL: OnceLock<&'static AnyClass> = OnceLock::new();
	extern "C-unwind" fn cannot_become_main(_: &AnyObject, _: Sel) -> Bool {
		Bool::NO
	}
	let object: &AnyObject = panel.as_ref();
	let original = object.class();
	if original.name() == c"GPUIPanel" {
		let class = PANEL.get_or_init(|| {
			let mut builder = ClassBuilder::new(c"DecodexStatusItemPanel", original)
				.expect("unique status item panel class");
			unsafe {
				builder.add_method(
					sel!(canBecomeMainWindow),
					cannot_become_main as extern "C-unwind" fn(_, _) -> _,
				);
			}
			builder.register()
		});
		// The subclass adds no ivars and inherits the GPUI window delegate and deallocator.
		unsafe { AnyObject::set_class(object, class) };
	}
	panel.setTitle(ns_string!("Decodex Accounts"));
	panel.setOpaque(false);
	panel.setBackgroundColor(Some(&NSColor::clearColor()));
	panel.setHasShadow(false);
	panel.setMovable(false);
	panel.setHidesOnDeactivate(false);
	panel.setExcludedFromWindowsMenu(true);
	panel.setLevel(NSPopUpMenuWindowLevel);
	panel.setCollectionBehavior(
		NSWindowCollectionBehavior::Transient
			| NSWindowCollectionBehavior::MoveToActiveSpace
			| NSWindowCollectionBehavior::FullScreenAuxiliary,
	);
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn placement_uses_the_status_items_screen_and_keeps_oversized_content_inside_it() {
		let screen = NSRect::new(NSPoint::new(-1280., 80.), NSSize::new(1280., 700.));
		let anchor = NSRect::new(NSPoint::new(-40., 780.), NSSize::new(24., 24.));
		let frame = anchored_frame(anchor, screen, NSSize::new(288., 101.));
		assert_eq!(frame.origin, NSPoint::new(-296., 671.));
		let tall = anchored_frame(anchor, screen, NSSize::new(288., 1200.));
		assert_eq!(tall.size.height, 684.);
		assert_eq!(tall.origin.y, 88.);
	}
}
