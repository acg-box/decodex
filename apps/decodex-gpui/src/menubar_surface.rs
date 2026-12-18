//! The status window's card geometry belongs to GPUI. Only material rendering
//! crosses the native style bridge.

use gpui::{Bounds, Pixels, Window};
use objc2::{
	MainThreadOnly,
	rc::{Allocated, Retained},
	runtime::AnyClass,
};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView, NSWindowOrderingMode};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::{
	shell::menubar_panel::MenuLayout,
	ui_theme::material::{GlassStyle, Material},
};

// GPUI measures from the top. Keep that origin fixed while the panel grows downward.
objc2::define_class!(
	#[unsafe(super = NSView)]
	#[thread_kind = MainThreadOnly]
	struct DecodexMenuSurfaceSpace;

	impl DecodexMenuSurfaceSpace {
		#[unsafe(method(isFlipped))]
		fn is_flipped(&self) -> bool { true }
	}
);

#[derive(Default)]
pub(crate) struct CardSurfaces {
	container: Option<Retained<NSView>>,
	cards: Vec<(Retained<NSView>, Retained<NSView>)>,
	last_layout: Option<(NSRect, MenuLayout)>,
}
impl CardSurfaces {
	pub(super) fn apply(&mut self, window: &Window, layout: &MenuLayout) {
		let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
		let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return };
		let view = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
		let Some(content) = view.window().and_then(|w| w.contentView()) else { return };
		let Some(class) = AnyClass::get(c"DecodexMenuCardMaterialView") else { return };
		let viewport = content.bounds();

		if self
			.last_layout
			.as_ref()
			.is_some_and(|(bounds, last)| *bounds == viewport && last == layout)
		{
			return;
		}

		let container = self.container.get_or_insert_with(|| {
			let parent = surface_space(view.mtm());

			parent.setAutoresizingMask(
				NSAutoresizingMaskOptions::ViewWidthSizable
					| NSAutoresizingMaskOptions::ViewHeightSizable,
			);
			content.addSubview_positioned_relativeTo(
				&parent,
				NSWindowOrderingMode::Below,
				Some(view),
			);

			parent
		});

		if container.frame() != viewport {
			container.setFrame(viewport);
		}

		// Scrolling reuses material views for the rows inside the list's clip.
		let visible = layout
			.cards
			.iter()
			.filter(|card| card.bounds.dilate(gpui::px(4.)).intersects(&card.clip));
		let mut count = 0;

		for (index, card) in visible.enumerate() {
			count += 1;

			if self.cards.len() == index {
				unsafe {
					let clip = surface_space(view.mtm());

					clip.setWantsLayer(true);
					clip.setClipsToBounds(true);

					let alloc: Allocated<NSView> = objc2::msg_send![class, alloc];
					let surface: Retained<NSView> =
						objc2::msg_send![alloc,initWithFrame:NSRect::ZERO];

					clip.addSubview(&surface);
					container.addSubview(&clip);
					self.cards.push((clip, surface));
				}
			}

			let (clip, surface) = &self.cards[index];

			if clip.alphaValue() != f64::from(card.opacity) {
				clip.setAlphaValue(f64::from(card.opacity));
			}

			let rect = |b: Bounds<Pixels>| {
				let y = f32::from(b.origin.y) as f64;
				let h = f32::from(b.size.height) as f64;

				NSRect::new(
					NSPoint::new(f32::from(b.origin.x) as f64, y),
					NSSize::new(f32::from(b.size.width) as f64, h),
				)
			};
			let frame = rect(card.bounds);
			let mask = rect(card.clip);

			if clip.frame() != mask {
				clip.setFrame(mask);
			}

			let local = NSRect::new(
				NSPoint::new(frame.origin.x - mask.origin.x, frame.origin.y - mask.origin.y),
				frame.size,
			);

			if surface.frame() != local {
				surface.setFrame(local);
			}

			let style = if card.modal {
				2_isize
			} else {
				match (layout.material, layout.glass_style) {
					(Material::Thin | Material::ClassicGlass, _) => 0,
					(Material::LiquidGlass, GlassStyle::Regular) => 1,
					(Material::LiquidGlass, GlassStyle::Clear) => 3,
				}
			};

			unsafe {
				let _: () = objc2::msg_send![&**surface,setMaterialStyle:style,cornerRadius:f64::from(card.radius)];
			}
		}
		for (clip, _) in self.cards.drain(count..) {
			clip.removeFromSuperview();
		}

		container.layoutSubtreeIfNeeded();

		self.last_layout = Some((viewport, layout.clone()));
	}
}

fn surface_space(mtm: MainThreadMarker) -> Retained<NSView> {
	let view: Retained<DecodexMenuSurfaceSpace> = unsafe {
		objc2::msg_send![DecodexMenuSurfaceSpace::alloc(mtm), initWithFrame:NSRect::ZERO]
	};

	view.into_super()
}
