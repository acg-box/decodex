//! NSH 0.11 fits every tray image into 18 pt. The hand-fitted status bar
//! template needs a 22 pt canvas at both display scales. Keep only the
//! status item on the AppKit thread. NSH owns the popup and navigation.
use std::cell::RefCell;

use nsh_core::prelude::{Bounds, Points, cleanup, point, px, run_on_main_thread, size, spawn};
use objc2::{
	AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
	rc::Retained, runtime::NSObject, sel,
};
use objc2_app_kit::{
	NSAccessibility, NSApplication, NSCellImagePosition, NSEventMask, NSEventModifierFlags,
	NSEventType, NSImage, NSMenu, NSMenuItem, NSScreen, NSSquareStatusItemLength, NSStatusBar,
	NSStatusBarButton, NSStatusItem,
};
use objc2_foundation::{NSData, NSObjectProtocol, NSSize, NSString};
use tokio::sync::mpsc::{self, UnboundedSender};

use super::{Client, Section};

pub(super) enum Action {
	Toggle(Option<Bounds<Points>>),
	Open,
	GoTo(Section),
}

impl Action {
	pub(super) fn perform(self, client: Client) {
		match self {
			Self::Toggle(anchor) => super::toggle(anchor),
			Self::Open => client.show_workspace(),
			Self::GoTo(section) => super::navigate(client, section),
		}
	}
}

pub(super) fn mount(client: Client) {
	let (send, mut actions) = mpsc::unbounded_channel();
	drop(run_on_main_thread(move || {
		if let Some(mtm) = MainThreadMarker::new() {
			ITEM.replace(Item::new(mtm, send));
		}
	}));
	cleanup(|| drop(run_on_main_thread(|| drop(ITEM.take()))));
	drop(spawn(async move {
		while let Some(action) = actions.recv().await {
			action.perform(client);
		}
	}));
}

thread_local! {
	static ITEM: RefCell<Option<Item>> = const { RefCell::new(None) };
}

struct Item {
	status: Retained<NSStatusItem>,
	_target: Retained<Target>,
}

impl Drop for Item {
	fn drop(&mut self) {
		NSStatusBar::systemStatusBar().removeStatusItem(&self.status);
	}
}

fn icon() -> Option<Retained<NSImage>> {
	let image = NSImage::imageNamed(&NSString::from_str("StatusBarIcon-22"))
		.or_else(|| NSImage::imageNamed(&NSString::from_str("StatusBarIcon")))
		.or_else(|| {
			NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(super::DEFAULT_ICON))
		})?;
	image.setSize(NSSize::new(22., 22.));
	image.setTemplate(true);
	Some(image)
}

impl Item {
	fn new(mtm: MainThreadMarker, send: UnboundedSender<Action>) -> Option<Self> {
		let bar = NSStatusBar::systemStatusBar();
		let status = bar.statusItemWithLength(NSSquareStatusItemLength);
		let button = status.button(mtm)?;
		let image = icon()?;
		button.setImage(Some(&image));
		button.setImagePosition(NSCellImagePosition::ImageOnly);
		let label = NSString::from_str("Decodex");
		button.setToolTip(Some(&label));
		button.setAccessibilityLabel(Some(&label));
		button.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp);
		let menu = NSMenu::new(mtm);
		// SAFETY: Target inherits NSObject's initializer. The item retains the
		// target for the lifetime of the button and its context menu.
		let target: Retained<Target> =
			unsafe { msg_send![super(Target::alloc(mtm).set_ivars(send)), init] };
		// SAFETY: Each selector has the standard AppKit sender signature.
		// The responder chain handles Quit. The button retains its menu.
		unsafe {
			button.setTarget(Some(&target));
			button.setAction(Some(sel!(toggle:)));
			for (title, action) in [
				("Open Decodex", sel!(open:)),
				("Accounts…", sel!(accounts:)),
				("Settings…", sel!(settings:)),
			] {
				menu.addItemWithTitle_action_keyEquivalent(
					&NSString::from_str(title),
					Some(action),
					&NSString::new(),
				)
				.setTarget(Some(&target));
			}
			menu.addItem(&NSMenuItem::separatorItem(mtm));
			menu.addItemWithTitle_action_keyEquivalent(
				&NSString::from_str("Quit Decodex"),
				Some(sel!(terminate:)),
				&NSString::from_str("q"),
			);
			button.setMenu(Some(&menu));
		}
		Some(Self { status, _target: target })
	}
}

define_class!(
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = UnboundedSender<Action>]
	#[name = "DecodexStatusItemTarget"]
	struct Target;

	unsafe impl NSObjectProtocol for Target {}

	impl Target {
		#[unsafe(method(toggle:))]
		fn toggle(&self, button: &NSStatusBarButton) {
			let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
			if event.is_some_and(|e| {
				e.r#type() == NSEventType::RightMouseUp
					|| e.modifierFlags().contains(NSEventModifierFlags::Control)
			}) {
				// Like NSH, attach the menu to the item only during tracking.
				// The button keeps its context menu for VoiceOver's Show Menu.
				let status = ITEM.with_borrow(|item| item.as_ref().map(|i| i.status.clone()));
				if let (Some(status), Some(menu)) = (status, button.menu()) {
					status.setMenu(Some(&menu));
					// SAFETY: AppKit accepts a nil sender for the menu click.
					unsafe { button.performClick(None) };
					status.setMenu(None);
				}
				return;
			}
			// NSH uses screen points down from the primary display's top edge.
			let anchor = button.window().and_then(|window| {
				let screen = NSScreen::screens(self.mtm()).firstObject()?;
				let frame = window.frame();
				let top = screen.frame().size.height - frame.origin.y - frame.size.height;
				Some(Bounds::new(
					point(px(frame.origin.x as f32), px(top as f32)),
					size(px(frame.size.width as f32), px(frame.size.height as f32)),
				))
			});
			let _ = self.ivars().send(Action::Toggle(anchor));
		}

		#[unsafe(method(open:))]
		fn open(&self, _: &NSMenuItem) {
			let _ = self.ivars().send(Action::Open);
		}

		#[unsafe(method(accounts:))]
		fn accounts(&self, _: &NSMenuItem) {
			let _ = self.ivars().send(Action::GoTo(Section::Accounts));
		}

		#[unsafe(method(settings:))]
		fn settings(&self, _: &NSMenuItem) {
			let _ = self.ivars().send(Action::GoTo(Section::Settings));
		}
	}
);

#[cfg(test)]
mod tests {
	use super::{NSSize, icon};

	#[test]
	fn the_menu_bar_uses_the_full_22_point_template() {
		let image = icon().expect("bundled or embedded status item");
		assert_eq!(image.size(), NSSize::new(22., 22.));
		assert!(image.isTemplate());
	}
}
