//! Keep the main GPUI view's cursor in one AppKit tracking area.

use std::{cell::RefCell, ffi::c_void, mem, ptr, sync::OnceLock};

use gpui::Window;
use objc2::{
	AnyThread as _, DefinedClass as _, MainThreadOnly, Message as _,
	ffi::{self, OBJC_ASSOCIATION_RETAIN_NONATOMIC},
	rc::Retained,
	runtime::{AnyClass, AnyObject, ClassBuilder, Sel},
};
use objc2_app_kit::{
	NSApplication, NSCursor, NSEvent, NSTrackingArea, NSTrackingAreaOptions, NSView,
};
use objc2_foundation::{NSObject, NSRect};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

objc2::define_class!(
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = RefCell<CursorState>]
	struct DecodexContentCursor;
);

static VIEW_CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
static STATE_KEY: u8 = 0;

#[derive(Default)]
struct CursorState {
	tracking_area: Option<Retained<NSTrackingArea>>,
	// The inner option is empty when GPUI yields the cursor to a native child.
	rebuilding: Option<Option<Retained<NSCursor>>>,
	cursor: Option<Retained<NSCursor>>,
	refresh: CursorRefresh,
}

#[derive(Default)]
enum CursorRefresh {
	#[default]
	Idle,
	Pending,
	Handled,
}

pub(crate) fn configure(window: &Window) {
	let Ok(native) = HasWindowHandle::window_handle(window) else { return };
	let RawWindowHandle::AppKit(handle) = native.as_raw() else { return };
	// The live GPUI window owns this AppKit view. Its main-thread type covers all callbacks.
	let view = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
	let object: &AnyObject = view.as_ref();
	let original = object.class();

	if original.name() != c"GPUIView" {
		return;
	}

	let class = VIEW_CLASS.get_or_init(|| {
		let mut class = ClassBuilder::new(c"DecodexContentCursorView", original)
			.expect("unique content cursor view class");

		unsafe {
			class.add_method(
				objc2::sel!(resetCursorRects),
				reset_rects as extern "C-unwind" fn(_, _),
			);
			class.add_method(
				objc2::sel!(addCursorRect:cursor:),
				add_rect as extern "C-unwind" fn(_, _, _, _),
			);
			class.add_method(
				objc2::sel!(cursorUpdate:),
				cursor_update as extern "C-unwind" fn(_, _, _),
			);
			class.add_method(
				objc2::sel!(decodexRefreshContentCursor:),
				refresh_cursor as extern "C-unwind" fn(_, _, _),
			);
		}

		class.register()
	});
	let allocated = DecodexContentCursor::alloc(view.mtm()).set_ivars(RefCell::default());
	let tracker: Retained<DecodexContentCursor> =
		unsafe { objc2::msg_send![super(allocated), init] };
	let area = unsafe {
		NSTrackingArea::initWithRect_options_owner_userInfo(
			NSTrackingArea::alloc(),
			NSRect::ZERO,
			NSTrackingAreaOptions::CursorUpdate
				| NSTrackingAreaOptions::ActiveInKeyWindow
				| NSTrackingAreaOptions::InVisibleRect,
			Some(view),
			None,
		)
	};

	tracker.ivars().borrow_mut().tracking_area = Some(area.clone());

	view.discardCursorRects();
	unsafe {
		ffi::objc_setAssociatedObject(
			ptr::from_ref(object).cast_mut(),
			ptr::from_ref(&STATE_KEY).cast::<c_void>(),
			Retained::as_ptr(&tracker).cast::<AnyObject>().cast_mut(),
			OBJC_ASSOCIATION_RETAIN_NONATOMIC,
		);
		// The subclass adds no ivars and inherits the GPUI view's deallocator.
		AnyObject::set_class(object, class);
	}
	view.addTrackingArea(&area);
	view.resetCursorRects();
}

fn superclass() -> &'static AnyClass {
	VIEW_CLASS.get().and_then(|class| class.superclass()).expect("content cursor view class")
}

fn state(view: &NSView) -> &RefCell<CursorState> {
	// The associated object is installed before the view starts using these overrides.
	let object = unsafe {
		ffi::objc_getAssociatedObject(view.as_ref(), ptr::from_ref(&STATE_KEY).cast::<c_void>())
	};

	unsafe { &*object.cast::<DecodexContentCursor>() }.ivars()
}

extern "C-unwind" fn reset_rects(view: &NSView, _: Sel) {
	let state = state(view);

	state.borrow_mut().rebuilding = Some(None);

	// GPUI still resolves the cursor, including when it hands ownership to a native view.
	let _: () = unsafe { objc2::msg_send![super(view, superclass()), resetCursorRects] };
	let schedule_refresh = {
		let mut state = state.borrow_mut();
		let cursor = state.rebuilding.take().flatten();
		let changed =
			cursor.as_deref().map(ptr::from_ref) != state.cursor.as_deref().map(ptr::from_ref);

		state.cursor = cursor;

		if changed && state.cursor.is_some() {
			let schedule = matches!(state.refresh, CursorRefresh::Idle);

			state.refresh = CursorRefresh::Pending;

			schedule
		} else {
			false
		}
	};

	if schedule_refresh {
		// Give AppKit's tracking update the first chance to apply the new cursor.
		// A deferred update also covers resets that do not deliver cursorUpdate:.
		let _: () = unsafe {
			objc2::msg_send![view, performSelector: objc2::sel!(decodexRefreshContentCursor:),
				withObject: Option::<&NSObject>::None, afterDelay: 0.0_f64]
		};
	}
}

extern "C-unwind" fn refresh_cursor(view: &NSView, _: Sel, _: Option<&NSObject>) {
	let cursor = {
		let mut state = state(view).borrow_mut();

		match mem::take(&mut state.refresh) {
			CursorRefresh::Pending => state.cursor.clone(),
			CursorRefresh::Idle | CursorRefresh::Handled => None,
		}
	};

	if let Some(cursor) = cursor {
		apply_cursor(view, &cursor);
	}
}

extern "C-unwind" fn add_rect(view: &NSView, _: Sel, rect: NSRect, cursor: &NSCursor) {
	if rect == view.bounds()
		&& let Some(requested) = &mut state(view).borrow_mut().rebuilding
	{
		*requested = Some(cursor.retain());

		return;
	}

	let _: () =
		unsafe { objc2::msg_send![super(view, superclass()), addCursorRect: rect, cursor: cursor] };
}

extern "C-unwind" fn cursor_update(view: &NSView, _: Sel, event: &NSEvent) {
	let cursor = {
		let state = state(view).borrow();

		if state.tracking_area.as_deref().map(ptr::from_ref)
			== event.trackingArea().as_deref().map(ptr::from_ref)
		{
			state.cursor.clone()
		} else {
			None
		}
	};

	if let Some(cursor) = cursor
		&& apply_cursor(view, &cursor)
	{
		let mut state = state(view).borrow_mut();

		if matches!(state.refresh, CursorRefresh::Pending) {
			state.refresh = CursorRefresh::Handled;
		}

		return;
	}

	let _: () = unsafe { objc2::msg_send![super(view, superclass()), cursorUpdate: event] };
}

fn apply_cursor(view: &NSView, cursor: &NSCursor) -> bool {
	let Some(window) =
		view.window().filter(|window| window.isKeyWindow() && window.areCursorRectsEnabled())
	else {
		return false;
	};

	if !NSApplication::sharedApplication(view.mtm()).isActive() {
		return false;
	}

	let Some(root) = window.contentView().and_then(|content| unsafe { content.superview() }) else {
		return false;
	};
	let point = root.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);

	if !root.hitTest(point).is_some_and(|hit| ptr::eq(&*hit, view)) {
		return false;
	}

	cursor.set();

	true
}
