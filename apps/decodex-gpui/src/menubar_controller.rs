//! One independent GPUI window for the macOS status item.
use std::{
	cell::{Cell, RefCell},
	rc::Rc,
	time::Instant,
};

use gpui::{
	App, AppContext as _, AsyncApp, Bounds, Pixels, Size, Window, WindowBackgroundAppearance,
	WindowBounds, WindowHandle, WindowKind, WindowOptions, px, size,
};

use crate::{
	menubar_surface::CardSurfaces,
	native_menu_bar::NativeMenuBarFailure,
	shell::{
		Shell,
		menubar_panel::{MenuBarPanel, MenuLayout, MenuPresentation},
	},
	status_item_host::StatusItem,
};

#[derive(Default)]
pub(crate) struct MenuController {
	item: RefCell<Option<Rc<StatusItem>>>,
	window: Cell<Option<WindowHandle<MenuBarPanel>>>,
	content_size: Cell<Option<Size<Pixels>>>,
	opening: Cell<bool>,
	presentation_time: Rc<Cell<Option<Instant>>>,
	presentation_queued: Cell<bool>,
	tick_pending: Cell<bool>,
	materials: RefCell<CardSurfaces>,
}

impl MenuController {
	pub(crate) fn set_enabled(
		self: &Rc<Self>,
		enabled: bool,
		cx: &mut App,
	) -> Result<bool, NativeMenuBarFailure> {
		if !enabled {
			self.close(cx);
			if let Some(handle) = self.window.take() {
				crate::ui_theme::window_material::set_menu_window(None);
				let _ = handle.update(cx, |_, window, _| window.remove_window());
			}
			self.item.borrow_mut().take();
			self.materials.take();
			self.content_size.set(None);
		} else if self.item.borrow().is_none() {
			let executable =
				std::env::current_exe().map_err(|_| NativeMenuBarFailure::NotBundled)?;
			crate::ui_theme::native_bridge::bundled_library_path(&executable)
				.ok_or(NativeMenuBarFailure::NotBundled)?;
			let callback = |toggle: bool| {
				let owner = Rc::downgrade(self);
				let app = cx.to_async();
				move || {
					let owner = owner.clone();
					app.spawn(async move |cx| {
						if let Some(owner) = owner.upgrade() {
							cx.update(|cx| if toggle { owner.toggle(cx) } else { owner.close(cx) });
						}
					})
					.detach();
				}
			};
			let item = StatusItem::new(callback(true), callback(false))
				.ok_or(NativeMenuBarFailure::HostUnavailable)?;
			let owner = Rc::downgrade(self);
			let app = cx.to_async();
			item.on_geometry_changed(move |screen_height, viewport| {
				let owner = owner.clone();
				app.spawn(async move |cx| {
					if let Some(handle) = owner.upgrade().and_then(|owner| owner.window.get()) {
						let _ = handle.update(cx, |panel, window, cx| {
							if let Some(height) = screen_height {
								panel.set_available_height(height as f32, cx);
							}
							if window.viewport_size()
								!= size(px(viewport.width as f32), px(viewport.height as f32))
							{
								window.bounds_changed(cx);
							}
						});
					}
				})
				.detach();
			});
			self.item.replace(Some(Rc::new(item)));
		}
		Ok(enabled)
	}

	fn shell(cx: &App) -> Option<gpui::Entity<Shell>> {
		cx.windows().into_iter().find_map(|w| w.downcast::<Shell>()?.entity(cx).ok())
	}

	fn close(&self, cx: &mut App) {
		self.opening.set(false);
		self.tick_pending.set(false);
		self.presentation_time.set(None);
		if let Some(item) = self.item.borrow().as_ref() {
			item.hide();
		}
		if let Some(handle) = self.window.get() {
			let _ = handle.update(cx, |panel, _, _| panel.did_close());
		}
		if let Some(shell) = Self::shell(cx) {
			shell.update(cx, |s, cx| s.set_menu_accounts_visible(false, cx));
		}
	}

	// AppKit's layer delegate presents the Metal drawable with the same transaction
	// that moves the native cards. Enter it after the GPUI window borrow ends.
	fn request_presentation(self: &Rc<Self>, app: &AsyncApp) {
		if self.presentation_queued.replace(true) {
			return;
		}
		let owner = Rc::downgrade(self);
		let mut app = app.clone();
		let executor = app.foreground_executor().clone();
		executor
			.spawn(async move {
				let Some(owner) = owner.upgrade() else { return };
				owner.presentation_queued.set(false);
				let Some(handle) = owner.window.get() else { return };
				let item = owner.item.borrow().clone();
				let Some(item) = item.filter(|item| item.visible()) else { return };
				item.present(|| {
					let _ = handle.update(&mut app, |_, _, cx| {
						owner.presentation_time.set(Some(cx.background_executor().now()));
						cx.notify();
					});
				});
			})
			.detach();
	}

	fn layout_changed(
		self: &Rc<Self>,
		window: &Window,
		layout: &MenuLayout,
		app: &AsyncApp,
		card_style: bool,
	) {
		if card_style {
			self.materials.borrow_mut().apply(window, layout);
			if layout.disclosure_height.is_some() {
				// Incoming account data can retarget a disclosure after its click has settled.
				if self.presentation_time.get().is_none() {
					self.presentation_time.set(Some(Instant::now()));
				}
				if !self.tick_pending.replace(true) {
					let owner = Rc::downgrade(self);
					let app = app.clone();
					window.on_next_frame(move |_, _| {
						if let Some(owner) = owner.upgrade() {
							owner.tick_pending.set(false);
							if owner.presentation_time.get().is_some() {
								owner.request_presentation(&app);
							}
						}
					});
				}
			} else {
				self.presentation_time.set(None);
			}
		}
		let size =
			if card_style { layout.window_size(self.content_size.get()) } else { layout.size };
		if self.content_size.replace(Some(size)) == Some(size) {
			return;
		}
		let Some(item) = self.item.borrow().clone().filter(|item| item.visible()) else { return };
		let owner = Rc::downgrade(self);
		// AppKit's resize hook updates this GPUI window. Call it after prepaint.
		app.foreground_executor()
			.spawn(async move {
				if item.visible()
					&& owner.upgrade().is_some_and(|owner| owner.content_size.get() == Some(size))
				{
					item.resize(
						f64::from(f32::from(size.width)),
						f64::from(f32::from(size.height)),
					);
				}
			})
			.detach();
	}

	fn toggle(self: &Rc<Self>, cx: &mut App) {
		let Some(item) = self.item.borrow().clone() else { return };
		if item.visible() || self.opening.get() {
			self.close(cx);
			return;
		}
		let Some(shell) = Self::shell(cx) else { return };
		crate::ui_motion::begin_interaction();
		shell.update(cx, |s, cx| s.set_menu_accounts_visible(true, cx));
		let height = item.available_height().unwrap_or(800.) as f32;
		let initial = size(px(288.), px(101.));
		let existing = self.window.get();
		let window = if let Some(handle) = existing {
			handle
		} else {
			let owner = Rc::downgrade(self);
			let app = cx.to_async();
			let presentation = MenuPresentation {
				time: self.presentation_time.clone(),
				request: Rc::new({
					let owner = owner.clone();
					let app = app.clone();
					move || {
						if let Some(owner) = owner.upgrade() {
							owner.request_presentation(&app);
						}
					}
				}),
			};
			let source = shell.downgrade();
			// Registering the status item never loads Swift. Load the card style only
			// when opening the panel or when another window explicitly requests Thin.
			let card_style = crate::ui_theme::native_bridge::material_available();
			let result = cx.open_window(
				WindowOptions {
					kind: WindowKind::PopUp,
					focus: false,
					show: false,
					titlebar: None,
					is_resizable: false,
					is_movable: false,
					is_minimizable: false,
					window_background: if card_style {
						WindowBackgroundAppearance::Transparent
					} else {
						WindowBackgroundAppearance::Blurred
					},
					window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
						None, initial, cx,
					))),
					..crate::ui_motion::window_options()
				},
				move |_, cx| {
					cx.new(|cx| {
						let mut panel = MenuBarPanel::new(source, cx).with_layout(Rc::new(
							move |window, layout| {
								if let Some(owner) = owner.upgrade() {
									owner.layout_changed(window, layout, &app, card_style);
								}
							},
						));
						if card_style {
							panel = panel.with_presentation(presentation);
						}
						panel.set_available_height(height, cx);
						panel
					})
				},
			);
			let Ok(handle) = result else {
				self.close(cx);
				return;
			};
			self.window.set(Some(handle));
			crate::ui_theme::window_material::set_menu_window(Some(handle.into()));
			handle
		};
		let attached = window.update(cx, |panel, window, cx| {
			panel.set_available_height(height, cx);
			item.attach(window)
		});
		if !matches!(attached, Ok(true)) {
			self.close(cx);
			return;
		}
		self.opening.set(true);
		let owner = Rc::downgrade(self);
		let app = cx.to_async();
		cx.foreground_executor()
			.spawn(async move {
				let Some(owner) = owner.upgrade() else { return };
				if owner.window.get() == Some(window) && owner.opening.replace(false) {
					if existing.is_some() {
						// The hidden window can still contain the last dialog or account layout.
						app.update(|cx| {
							let _ =
								gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
									window.refresh();
									window.draw(cx).clear(cx);
								});
						});
					}
					let size = owner.content_size.get().unwrap_or(initial);
					if !item
						.show(f64::from(f32::from(size.width)), f64::from(f32::from(size.height)))
					{
						app.update(|cx| owner.close(cx));
					}
				}
			})
			.detach();
	}
}
