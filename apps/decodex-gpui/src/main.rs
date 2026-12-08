//! Production Decodex GPUI macOS composition root.

mod account_login;
mod account_profile;
mod accounts;
mod bundled_daemon;
#[cfg_attr(
	not(test),
	allow(
		dead_code,
		reason = "XY-1333 cache inspection/disposal constructors are exercised only by colocated tests"
	)
)]
mod client_cache;
mod client_lifecycle;
mod component_plugins;
mod component_research;
mod component_runtime;
mod component_updates;
mod composer_input;
mod conversations;
mod creation_defaults;
mod desktop_settings;
mod frame_trace;
mod health_query;
mod history_pager;
mod keyboard_shortcuts;
#[cfg(all(target_os = "macos", not(test)))] mod menubar_controller;
#[cfg(all(target_os = "macos", not(test)))] mod menubar_surface;
#[cfg(target_os = "macos")] mod native_content_cursor;
mod native_menu_bar;
#[cfg(target_os = "macos")] mod native_quit;
#[cfg(target_os = "macos")] mod native_reopen;
mod native_updater;
mod panel_preferences;
mod session_settings;
mod settings_surface;
mod shell;
#[cfg(target_os = "macos")] mod status_item_host;
pub(crate) use shell::workspace_symbols;
mod ui_cloudlet;
mod ui_empty;
mod ui_feedback;
mod ui_frame;
mod ui_layout;
mod ui_live_activity;
mod ui_loading;
mod ui_motion;
#[cfg(all(target_os = "macos", not(test)))] mod ui_native_menu;
mod ui_performance;
mod ui_preferences;
mod ui_scroll;
mod ui_theme;
mod ui_time;
mod ui_work_metrics;
mod ui_working;

use std::{cell::RefCell, rc::Rc, sync::Arc};

use futures_util::FutureExt as _;
use gpui::{
	self, App, AppContext as _, Bounds, Entity, Global, KeyBinding, Menu, MenuItem, Pixels,
	SystemMenuType, TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowHandle,
	WindowOptions,
};
#[cfg(target_os = "macos")] use objc2 as _;
#[cfg(target_os = "macos")] use objc2::AnyThread;
#[cfg(target_os = "macos")] use objc2::ClassType;
#[cfg(target_os = "macos")] use objc2::MainThreadMarker;
#[cfg(target_os = "macos")] use objc2_app_kit::{NSApplication, NSPanel};
#[cfg(target_os = "macos")] use objc2_app_kit::{NSTrackingArea, NSView};
#[cfg(target_os = "macos")] use objc2_foundation as _;
#[cfg(target_os = "macos")] use objc2_foundation::NSObjectProtocol;
#[cfg(target_os = "macos")] use objc2_foundation::NSRect;
#[cfg(target_os = "macos")] use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::{
	account_login::AccountLoginController,
	client_lifecycle::{
		ClientLifecycle, CompatibilityReason, ConnectionView, QuarantineReason, QuarantineRecovery,
	},
	shell::Shell,
};
use composer_input::{Copy, Cut, Paste, PastePlainText, Redo, SelectAll, Undo};
use decodex_protocol::ClientProfile;
use shell::{CloseWindow, ReloadWorkspace};
use ui_theme::{appearance, window_material};

gpui::actions!(
	decodex_application,
	[
		/// Save drafts and quit the desktop client.
		Quit,
		/// Minimize the active main window.
		Minimize,
		/// Hide the application windows.
		Hide,
		/// Hide other applications.
		HideOthers,
	]
);

#[derive(Default)]
struct QuitPreflight(bool);
impl Global for QuitPreflight {}

fn main() {
	frame_trace::startup_milestone("main");
	#[cfg(not(target_os = "macos"))]
	let application = gpui_platform::application();
	let preparation = component_runtime::RuntimePreparation::for_startup();
	let mut startup = Some({
		let preparation = preparation.clone();
		// Start the authenticated connection on GCD while AppKit and the text system initialize.
		#[cfg(target_os = "macos")]
		let executor = gpui::BackgroundExecutor::new(Arc::new(gpui_apple::AppleDispatcher::new()));
		#[cfg(not(target_os = "macos"))]
		let executor = application.background_executor();
		executor.clone().spawn(async move {
			let mut setup = preparation.subscribe();
			setup
				.wait_for(component_runtime::Snapshot::workspace_ready)
				.await
				.expect("startup owns the component setup sender");
			let profile = bundled_daemon::BundledService::load_profile().map_err(|failure| {
				ConnectionView::Incompatible(CompatibilityReason::Startup(failure))
			})?;
			let lifecycle = compose_lifecycle(&profile, preparation)?;
			let login = Arc::new(AccountLoginController::new(profile.clone()));
			frame_trace::startup_milestone("lifecycle-created");
			Ok::<_, ConnectionView>(shell::start_lifecycle(lifecycle, login, executor, profile))
		})
	});
	#[cfg(target_os = "macos")]
	let application = gpui_platform::application();
	let main_window: Rc<RefCell<Option<WindowHandle<Shell>>>> = Rc::new(RefCell::new(None));

	application.on_reopen({
		let main_window = Rc::clone(&main_window);

		move |cx| {
			if let Some(window) = main_window.borrow().as_ref() {
				activate_main_window(window, cx);
			}
		}
	});
	application.run(move |cx: &mut App| {
		frame_trace::startup_milestone("app-callback");
		frame_trace::start(cx);
		appearance::initialize(cx);
		shell::bind_keys(cx);

		install_application_menu(cx);
		#[cfg(target_os = "macos")]
		install_native_quit_preflight(cx);

		#[cfg(target_os = "macos")]
		assert!(native_reopen::install(), "Cannot attach workspace reopen to GPUI");

		frame_trace::startup_milestone("menu-ready");
		component_runtime::initialize(cx, preparation);
		let bounds = Bounds::centered(None, gpui::size(gpui::px(1_248.0), gpui::px(840.0)), cx);
		let window = cx
			.open_window(main_window_options(bounds), |window, cx| {
				frame_trace::startup_milestone("window-created");
				ui_theme::window_chrome::configure(window);

				let shell = cx.new(|cx| {
					ui_motion::observe_activation(window, cx);
					crate::ui_theme::appearance::observe(window, cx);

					Shell::new(window, cx, ConnectionView::Connecting { attempt: 1 })
				});
				// Bind any ready session before GPUI draws the window's first frame.
				if let Some(result) = startup.as_mut().and_then(|task| task.now_or_never()) {
					startup = None;
					attach_startup(result, shell.clone(), cx);
				}
				shell
			})
			.expect("open the Decodex production window");

		frame_trace::startup_milestone("shell-ready");
		window
			.update(cx, |_, window, _| {
				window_material::configure(window);
			})
			.expect("configure window material");
		#[cfg(target_os = "macos")]
		window
			.update(cx, |_, window, _| {
				configure_pointer_tracking(window);
				native_content_cursor::configure(window);
			})
			.expect("configure native pointer tracking");

		window
			.update(cx, |_, window, cx| {
				window.on_window_should_close(cx, |_, cx| {
					hide_main_window(cx);

					false
				});
			})
			.expect("install the Decodex close-to-background behavior");
		let launched_as_login_item =
			window.entity(cx).is_ok_and(|shell| shell.read(cx).was_launched_as_login_item(cx));

		main_window.borrow_mut().replace(window);

		if launched_as_login_item {
			#[cfg(target_os = "macos")]
			order_out_native_windows(true);

			#[cfg(not(target_os = "macos"))]
			cx.hide();
		} else {
			activate_main_window(&window, cx);
			frame_trace::startup_milestone("window-activated");
			frame_trace::scroll_restored_transcript(window.into(), cx);
		}
		if let Some(startup) = startup {
			cx.spawn(async move |cx| {
				let result = startup.await;
				cx.update(|cx| {
					if let Ok(shell) = window.entity(cx) {
						attach_startup(result, shell, cx);
					}
				});
			})
			.detach();
		}
	});
}

fn attach_startup(
	result: Result<impl FnOnce(Entity<Shell>, &mut App), ConnectionView>,
	shell: Entity<Shell>,
	cx: &mut App,
) {
	match result {
		Ok(attach) => attach(shell, cx),
		Err(view) => shell.update(cx, |shell, cx| shell.apply_connection_view(view, cx)),
	}
}

fn main_window_options(bounds: Bounds<Pixels>) -> WindowOptions {
	WindowOptions {
		titlebar: Some(TitlebarOptions {
			title: Some("Decodex".into()),
			appears_transparent: true,
			traffic_light_position: None,
		}),
		window_background: WindowBackgroundAppearance::Blurred,
		// AppKit owns blank titlebar drags. Native control hit targets keep
		// GPUI buttons interactive without a client-initiated drag session.
		app_owns_titlebar_drag: false,
		window_bounds: Some(WindowBounds::Windowed(bounds)),
		window_min_size: Some(gpui::size(
			gpui::px(ui_theme::MAIN_WINDOW_MIN_WIDTH),
			gpui::px(ui_theme::MAIN_WINDOW_MIN_HEIGHT),
		)),
		focus: false,
		show: false,
		..ui_motion::window_options()
	}
}

fn activate_main_window(window: &WindowHandle<Shell>, cx: &mut App) {
	window
		.update(cx, |_, window, _| window.activate_window())
		.expect("activate the retained Decodex window");

	#[cfg(target_os = "macos")]
	activate_native_application();

	#[cfg(not(target_os = "macos"))]
	cx.activate(true);
}

#[cfg(target_os = "macos")]
fn activate_native_application() {
	let main_thread =
		MainThreadMarker::new().expect("GPUI application callback runs on main thread");
	let application = NSApplication::sharedApplication(main_thread);

	application.setActivationPolicy(objc2_app_kit::NSApplicationActivationPolicy::Regular);

	for window in application.windows().iter() {
		if !window.isKindOfClass(NSPanel::class()) && window.title().to_string() == "Decodex" {
			if window.isMiniaturized() {
				window.deminiaturize(None);
			}

			window.makeKeyAndOrderFront(None);
		}
	}

	application.activate();
}

#[cfg(target_os = "macos")]
fn configure_pointer_tracking(window: &gpui::Window) {
	let Ok(native) = HasWindowHandle::window_handle(window) else { return };
	let RawWindowHandle::AppKit(handle) = native.as_raw() else { return };
	// The live GPUI window owns this AppKit view; setup runs on the main thread.
	let view = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
	let options = objc2_app_kit::NSTrackingAreaOptions::MouseMoved
		| objc2_app_kit::NSTrackingAreaOptions::MouseEnteredAndExited
		| objc2_app_kit::NSTrackingAreaOptions::ActiveAlways
		| objc2_app_kit::NSTrackingAreaOptions::InVisibleRect;

	if view.trackingAreas().iter().any(|area| area.options() == options) {
		return;
	}

	// Route plain movement directly to GPUIView, independent of the first responder.
	// GPUI still resolves the hovered control and its cursor inside the view.
	let tracking = unsafe {
		NSTrackingArea::initWithRect_options_owner_userInfo(
			NSTrackingArea::alloc(),
			NSRect::ZERO,
			options,
			Some(view),
			None,
		)
	};

	view.addTrackingArea(&tracking);
}

#[cfg(target_os = "macos")]
fn order_out_native_windows(background_only: bool) {
	let main_thread =
		MainThreadMarker::new().expect("GPUI application callback runs on main thread");
	let application = NSApplication::sharedApplication(main_thread);

	for window in application.windows().iter() {
		if !window.isKindOfClass(NSPanel::class()) && window.title().to_string() == "Decodex" {
			window.orderOut(None);
		}
	}

	application.setActivationPolicy(if background_only {
		objc2_app_kit::NSApplicationActivationPolicy::Accessory
	} else {
		objc2_app_kit::NSApplicationActivationPolicy::Regular
	});
}

fn compose_lifecycle(
	profile: &ClientProfile,
	preparation: component_runtime::RuntimePreparation,
) -> Result<ClientLifecycle, ConnectionView> {
	let config = profile
		.retained_session_config()
		.map_err(|_| ConnectionView::Incompatible(CompatibilityReason::InvalidEndpoint))?;
	let mut lifecycle =
		ClientLifecycle::production(config).map_err(|_| ConnectionView::Quarantined {
			reason: QuarantineReason::CacheRootUnsafe,
			recovery: QuarantineRecovery::OperatorRequired,
		})?;
	if let Some(launcher) = bundled_daemon::BundledService::for_profile(profile, preparation) {
		lifecycle.set_service_launcher(launcher);
	}
	Ok(lifecycle)
}

fn hide_main_window(cx: &mut App) {
	#[cfg(target_os = "macos")]
	{
		let _ = cx;

		order_out_native_windows(false);
	}

	#[cfg(not(target_os = "macos"))]
	cx.hide();
}

#[cfg(target_os = "macos")]
fn install_native_quit_preflight(cx: &mut App) {
	assert!(native_quit::install(), "Cannot attach draft-saving termination preflight to GPUI");

	let app = cx.to_async();

	native_quit::set_request_handler(move || app.update(request_saved_quit));
}

fn request_saved_quit(cx: &mut App) {
	if !cx.has_global::<QuitPreflight>() {
		cx.set_global(QuitPreflight::default());
	}
	if cx.global::<QuitPreflight>().0 {
		return;
	}

	cx.global_mut::<QuitPreflight>().0 = true;

	let saves = cx
		.windows()
		.into_iter()
		.filter_map(|window| window.downcast::<Shell>())
		.filter_map(|window| window.update(cx, |shell, _, cx| shell.flush_drafts_for_quit(cx)).ok())
		.collect::<Vec<_>>();

	cx.spawn(async move |cx| {
		let mut saved = true;

		for save in saves {
			saved &= save.await;
		}

		cx.update(|cx| {
			cx.global_mut::<QuitPreflight>().0 = false;

			for window in cx.windows().into_iter().filter_map(|window| window.downcast::<Shell>()) {
				saved &= window
					.update(cx, |shell, _, cx| shell.drafts_ready_for_quit(cx))
					.unwrap_or(false);
			}

			#[cfg(target_os = "macos")]
			native_quit::reply(saved);

			if saved {
				#[cfg(not(target_os = "macos"))]
				cx.quit();
			} else {
				cx.activate(true);

				for window in
					cx.windows().into_iter().filter_map(|window| window.downcast::<Shell>())
				{
					activate_main_window(&window, cx);
				}
			}
		});
	})
	.detach();
}

fn install_application_menu(cx: &mut App) {
	cx.bind_keys([
		KeyBinding::new("cmd-q", Quit, None),
		KeyBinding::new("cmd-w", CloseWindow, None),
		KeyBinding::new("cmd-m", Minimize, None),
		KeyBinding::new("cmd-h", Hide, None),
		KeyBinding::new("alt-cmd-h", HideOthers, None),
	]);
	#[cfg(target_os = "macos")]
	cx.on_action(|_: &Quit, _| native_quit::request());
	#[cfg(not(target_os = "macos"))]
	cx.on_action(|_: &Quit, cx| request_saved_quit(cx));
	cx.on_action(|_: &CloseWindow, cx| hide_main_window(cx));
	cx.on_action(|_: &Hide, cx| cx.hide());
	cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());

	cx.on_action(|_: &Minimize, cx| {
		if let Some(window) = cx.active_window() {
			let _ = window.update(cx, |_, window, _| window.minimize_window());
		}
	});

	shell::shortcuts::initialize(cx, refresh_application_menu);
}

fn refresh_application_menu(cx: &App) {
	cx.set_menus([
		Menu::new("Decodex").items([
			MenuItem::os_submenu("Services", SystemMenuType::Services),
			MenuItem::separator(),
			MenuItem::action("Hide Decodex", Hide),
			MenuItem::action("Hide Others", HideOthers),
			MenuItem::separator(),
			MenuItem::action("Quit Decodex", Quit),
		]),
		Menu::new("File").items([MenuItem::action("Close Window", CloseWindow)]),
		Menu::new("Edit").items([
			MenuItem::action("Undo", Undo),
			MenuItem::action("Redo", Redo),
			MenuItem::separator(),
			MenuItem::action("Cut", Cut),
			MenuItem::action("Copy", Copy),
			MenuItem::action("Paste", Paste),
			MenuItem::action("Paste as Plain Text", PastePlainText),
			MenuItem::action("Select All", SelectAll),
		]),
		Menu::new("Conversation").items([
			MenuItem::action("New Side Chat", shell::OpenSideChat),
			MenuItem::action("Use Skill…", shell::ConversationCommand::UseSkill),
			MenuItem::action("Reference Conversation…", shell::ConversationCommand::Reference),
			MenuItem::separator(),
			MenuItem::action("Conversation Settings…", shell::ConversationCommand::Settings),
		]),
		Menu::new("Window").items([MenuItem::action("Minimize", Minimize)]),
		Menu::new("Debug").items([MenuItem::action("Reload Workspace", ReloadWorkspace)]),
	]);
}

#[cfg(test)]
#[path = "bin/workbench_visual_capture/send.rs"]
mod capture_send;
