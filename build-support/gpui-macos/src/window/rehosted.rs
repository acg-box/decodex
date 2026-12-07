//! Presentation state for a GPUIView mounted in another AppKit window.

use super::{
    AnyObject, ClassBuilder, MacWindowState, Mutex, NSView, NSWindow, NSWindowOcclusionState, Rc,
    Sel, WindowVisibility, class, msg_send, ptr, report_visibility, sel, window_state_if_set,
};
use objc2::rc::Weak;
use objc2_app_kit::{
    NSWindowDidBecomeKeyNotification, NSWindowDidChangeOcclusionStateNotification,
    NSWindowDidResignKeyNotification,
};
use objc2_foundation::NSNotificationCenter;

#[derive(Default)]
pub(super) struct Presentation {
    host: Option<Weak<NSWindow>>,
    visible: bool,
    focused: bool,
    pending: bool,
}

pub(super) fn add_view_methods(decl: &mut ClassBuilder) {
    unsafe {
        decl.add_method(
            sel!(viewDidMoveToWindow),
            view_did_move_to_window as extern "C" fn(_, Sel),
        );
        for selector in [sel!(viewDidHide), sel!(viewDidUnhide)] {
            decl.add_method(selector, view_visibility_changed as extern "C" fn(_, Sel));
        }
        decl.add_method(
            sel!(gpuiHostPresentationChanged:),
            host_presentation_changed as extern "C" fn(_, Sel, *mut AnyObject),
        );
    }
}

pub(super) fn visibility(view: &NSView, host: &NSWindow) -> WindowVisibility {
    if !view.isHiddenOrHasHiddenAncestor()
        && host
            .occlusionState()
            .contains(NSWindowOcclusionState::Visible)
    {
        WindowVisibility::Visible
    } else {
        WindowVisibility::Hidden
    }
}

pub(super) fn focused(view: &NSView, host: &NSWindow) -> bool {
    !view.isHiddenOrHasHiddenAncestor()
        && host.isKeyWindow()
        && host
            .firstResponder()
            .is_some_and(|responder| ptr::eq::<AnyObject>(responder.as_ref(), view.as_ref()))
}

extern "C" fn view_did_move_to_window(this: &AnyObject, _: Sel) {
    unsafe {
        let _: () = msg_send![super(this, class!(NSView)), viewDidMoveToWindow];
    }
    schedule_if_initialized(this);
}

extern "C" fn view_visibility_changed(this: &AnyObject, selector: Sel) {
    unsafe {
        if selector == sel!(viewDidHide) {
            let _: () = msg_send![super(this, class!(NSView)), viewDidHide];
        } else {
            let _: () = msg_send![super(this, class!(NSView)), viewDidUnhide];
        }
    }
    schedule_if_initialized(this);
}

extern "C" fn host_presentation_changed(this: &AnyObject, _: Sel, _: *mut AnyObject) {
    schedule_if_initialized(this);
}

fn schedule_if_initialized(view: &AnyObject) {
    if let Some(state) = unsafe { window_state_if_set(view) } {
        schedule(view, &state);
    }
}

pub(super) fn schedule(view: &AnyObject, window_state: &Rc<Mutex<MacWindowState>>) {
    let Some(mut state) = window_state.try_lock() else {
        return;
    };
    if state.rehosted.pending || (state.rehosted.host.is_none() && state.rehosted_view().is_none())
    {
        return;
    }
    state.rehosted.pending = true;
    let executor = state.foreground_executor.clone();
    drop(state);
    let state = Rc::downgrade(window_state);
    // This callback runs only on GPUIView, an NSView subclass.
    let view = Weak::new(unsafe { &*(ptr::from_ref(view).cast::<NSView>()) });
    executor
        .spawn(async move {
            if let (Some(state), Some(view)) = (state.upgrade(), view.load()) {
                update(&state, &view);
            }
        })
        .detach();
}

fn update(window_state: &Rc<Mutex<MacWindowState>>, view: &NSView) {
    let mut state = window_state.lock();
    let host = view
        .window()
        .filter(|host| !ptr::eq(&**host, state.native_window()));
    let visible = host
        .as_deref()
        .is_some_and(|host| visibility(view, host) == WindowVisibility::Visible);
    let active = host.as_deref().is_some_and(|host| focused(view, host));
    let old_host = state.rehosted.host.as_ref().and_then(Weak::load);
    let moved = old_host.as_deref().map(ptr::from_ref) != host.as_deref().map(ptr::from_ref);
    let visibility_changed = moved || state.rehosted.visible != visible;
    let focus_changed = state.rehosted.focused != active;
    if moved {
        observe_host(view, old_host.as_deref(), host.as_deref());
        state.rehosted.host = host.as_deref().map(Weak::new);
    }
    state.rehosted.visible = visible;
    state.rehosted.focused = active;
    state.rehosted.pending = false;

    if visibility_changed {
        state.start_display_link();
    }
    let callback = if focus_changed {
        state.activate_callback.take()
    } else {
        None
    };
    drop(state);

    if let Some(mut callback) = callback {
        callback(active);
        window_state.lock().activate_callback = Some(callback);
    }
    if visibility_changed {
        report_visibility(window_state);
    }
}

fn observe_host(view: &NSView, previous: Option<&NSWindow>, current: Option<&NSWindow>) {
    let center = NSNotificationCenter::defaultCenter();
    // NSWindow sends these notifications on the main thread. Selector-based
    // observers are weakly registered, including when a mounted view is dropped.
    unsafe {
        for notification in [
            NSWindowDidBecomeKeyNotification,
            NSWindowDidResignKeyNotification,
            NSWindowDidChangeOcclusionStateNotification,
        ] {
            if let Some(previous) = previous {
                center.removeObserver_name_object(view, Some(notification), Some(previous));
            }
            if let Some(current) = current {
                center.addObserver_selector_name_object(
                    view,
                    sel!(gpuiHostPresentationChanged:),
                    Some(notification),
                    Some(current),
                );
            }
        }
    }
}
