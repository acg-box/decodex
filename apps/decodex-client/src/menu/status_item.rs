//! NSH fits every tray image into 18 pt. The hand-fitted status bar
//! template needs a 22 pt canvas at both display scales. Keep only the
//! status item on the AppKit thread. NSH owns the popup and navigation.
use std::cell::RefCell;

use nsh_core::prelude::{self, Bounds, Points};
use objc2::{
	AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, rc::Retained, runtime::NSObject,
};
use objc2_app_kit::{
	NSAccessibility, NSApplication, NSCellImagePosition, NSEventMask, NSEventModifierFlags,
	NSEventType, NSImage, NSMenu, NSMenuItem, NSScreen, NSSquareStatusItemLength, NSStatusBar,
	NSStatusBarButton, NSStatusItem,
};
use objc2_foundation::{NSData, NSObjectProtocol, NSSize, NSString};
use tokio::sync::mpsc::{self, UnboundedSender};

use crate::menu::{Client, DEFAULT_ICON, Section};

thread_local! {
	static ITEM: RefCell<Option<Item>> = const { RefCell::new(None) };
}

objc2::define_class!(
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
					prelude::point(prelude::px(frame.origin.x as f32), prelude::px(top as f32)),
					prelude::size(prelude::px(frame.size.width as f32), prelude::px(frame.size.height as f32)),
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

struct Item {
	status: Retained<NSStatusItem>,
	_target: Retained<Target>,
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
			unsafe { objc2::msg_send![super(Target::alloc(mtm).set_ivars(send)), init] };

		// SAFETY: Each selector has the standard AppKit sender signature.
		// The responder chain handles Quit. The button retains its menu.
		unsafe {
			button.setTarget(Some(&target));
			button.setAction(Some(objc2::sel!(toggle:)));

			for (title, action) in [
				("Open Decodex", objc2::sel!(open:)),
				("Accounts…", objc2::sel!(accounts:)),
				("Settings…", objc2::sel!(settings:)),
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
				Some(objc2::sel!(terminate:)),
				&NSString::from_str("q"),
			);
			button.setMenu(Some(&menu));
		}

		Some(Self { status, _target: target })
	}
}

impl Drop for Item {
	fn drop(&mut self) {
		NSStatusBar::systemStatusBar().removeStatusItem(&self.status);
	}
}

pub(super) fn mount(client: Client) {
	let (send, mut actions) = mpsc::unbounded_channel();

	drop(prelude::run_on_main_thread(move || {
		if let Some(mtm) = MainThreadMarker::new() {
			ITEM.replace(Item::new(mtm, send));
		}
	}));

	prelude::cleanup(|| drop(prelude::run_on_main_thread(|| drop(ITEM.take()))));

	drop(prelude::spawn(async move {
		while let Some(action) = actions.recv().await {
			action.perform(client);
		}
	}));
}

fn icon() -> Option<Retained<NSImage>> {
	let image = NSImage::imageNamed(&NSString::from_str("StatusBarIcon-22"))
		.or_else(|| NSImage::imageNamed(&NSString::from_str("StatusBarIcon")))
		.or_else(|| NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(DEFAULT_ICON)))?;

	image.setSize(NSSize::new(22., 22.));
	image.setTemplate(true);

	Some(image)
}

#[cfg(test)]
mod tests {
	use crate::menu::status_item::{self, NSSize};

	#[test]
	fn the_menu_bar_uses_the_full_22_point_template() {
		let image = status_item::icon().expect("bundled or embedded status item");

		assert_eq!(image.size(), NSSize::new(22., 22.));
		assert!(image.isTemplate());
	}
}
