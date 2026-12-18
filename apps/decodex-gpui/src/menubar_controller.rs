//! One independent GPUI window for the macOS status item.
use std::{
	cell::{Cell, RefCell},
	env,
	rc::Rc,
};

use gpui::{
	AnyWindowHandle, App, AppContext as _, AsyncApp, Bounds, Entity, Pixels, Size, Task, Window,
	WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};

use crate::{
	menubar_surface::CardSurfaces,
	native_menu_bar::NativeMenuBarFailure,
	shell::{
		Shell, menubar_panel,
		menubar_panel::{MenuBarPanel, MenuLayout},
	},
	status_item_host::StatusItem,
	ui_motion,
	ui_theme::{native_bridge, window_material},
};

#[derive(Default)]
pub(crate) struct MenuController {
	item: RefCell<Option<Rc<StatusItem>>>,
	window: Cell<Option<WindowHandle<MenuBarPanel>>>,
	content_size: Cell<Option<Size<Pixels>>>,
	waiting_for_accounts: RefCell<Option<Task<()>>>,
	opening: Cell<bool>,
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
				window_material::set_menu_window(None);

				let _ = handle.update(cx, |_, window, _| window.remove_window());
			}

			self.item.borrow_mut().take();
			self.materials.take();
			self.content_size.set(None);
		} else if self.item.borrow().is_none() {
			let executable = env::current_exe().map_err(|_| NativeMenuBarFailure::NotBundled)?;

			native_bridge::bundled_library_path(&executable)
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
								!= gpui::size(
									gpui::px(viewport.width as f32),
									gpui::px(viewport.height as f32),
								) {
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

	fn shell(cx: &App) -> Option<Entity<Shell>> {
		cx.windows().into_iter().find_map(|w| w.downcast::<Shell>()?.entity(cx).ok())
	}

	fn close(&self, cx: &mut App) {
		self.waiting_for_accounts.borrow_mut().take();
		self.opening.set(false);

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

	fn layout_changed(
		self: &Rc<Self>,
		window: &Window,
		layout: &MenuLayout,
		app: &AsyncApp,
		card_style: bool,
	) {
		if card_style {
			self.materials.borrow_mut().apply(window, layout);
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
					item.resize(size);
				}
			})
			.detach();
	}

	fn toggle(self: &Rc<Self>, cx: &mut App) {
		let Some(item) = self.item.borrow().clone() else { return };

		if item.visible() || self.opening.get() || self.waiting_for_accounts.borrow().is_some() {
			self.close(cx);

			return;
		}

		let Some(shell) = Self::shell(cx) else { return };

		shell.update(cx, |s, cx| s.set_menu_accounts_visible(true, cx));

		if self.window.get().is_none()
			&& let Some(ready) = menubar_panel::wait_for_menu_accounts(&shell, cx)
		{
			let owner = Rc::downgrade(self);
			let shell = shell.downgrade();
			let app = cx.to_async();

			self.waiting_for_accounts.replace(Some(cx.foreground_executor().spawn(async move {
				ready.await;

				let Some(owner) = owner.upgrade() else { return };
				let _wait = owner.waiting_for_accounts.borrow_mut().take();

				if let Some(shell) = shell.upgrade() {
					app.update(|cx| owner.open(item, shell, cx));
				}
			})));
		} else {
			self.open(item, shell, cx);
		}
	}

	fn open(self: &Rc<Self>, item: Rc<StatusItem>, shell: Entity<Shell>, cx: &mut App) {
		ui_motion::begin_interaction();

		let height = item.available_height().unwrap_or(800.) as f32;
		let initial = gpui::size(gpui::px(288.), gpui::px(101.));
		let existing = self.window.get();
		let window = if let Some(handle) = existing {
			handle
		} else {
			let owner = Rc::downgrade(self);
			let app = cx.to_async();
			let source = shell.downgrade();
			// Registering the status item never loads Swift. Load the card style only
			// when opening the panel or when another window explicitly requests Thin.
			let card_style = native_bridge::material_available();
			let result =
				cx.open_window(Self::panel_options(initial, card_style, cx), move |_, cx| {
					cx.new(|cx| {
						let dismiss = owner.clone();
						let mut panel = MenuBarPanel::new(source, cx)
							.with_layout(Rc::new(move |window, layout| {
								if let Some(owner) = owner.upgrade() {
									owner.layout_changed(window, layout, &app, card_style);
								}
							}))
							.with_dismiss(Rc::new(move |cx| {
								if let Some(owner) = dismiss.upgrade() {
									owner.close(cx);
								}
							}));

						panel.set_available_height(height, cx);

						panel
					})
				});
			let Ok(handle) = result else {
				self.close(cx);

				return;
			};

			self.window.set(Some(handle));

			window_material::set_menu_window(Some(handle.into()));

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
					let window = AnyWindowHandle::from(window);

					// Measure the current cards while the menu is hidden, including on its first
					// open.
					app.update(|cx| {
						let _ = window.update(cx, |_, window, cx| {
							window.refresh();
							window.draw(cx).clear(cx);
						});
					});

					let measured = owner.content_size.get().unwrap_or(initial);
					let Some(viewport) = item.prepare(measured) else {
						app.update(|cx| owner.close(cx));

						return;
					};

					// The Metal backing can stay the same size as the native viewport grows.
					// Reconcile the GPUI clip before displaying the hidden window.
					app.update(|cx| {
						let _ = window.update(cx, |_, window, cx| {
							if window.viewport_size() != viewport {
								window.bounds_changed(cx);
							} else {
								window.refresh();
							}

							window.draw(cx).clear(cx);
						});
					});

					if !item.show() {
						app.update(|cx| owner.close(cx));
					} else if let Some(size) =
						owner.content_size.get().filter(|size| *size != measured)
					{
						// A change measured while hidden did not have a visible resize to queue.
						item.resize(size);
					}
				}
			})
			.detach();
	}

	fn panel_options(initial: Size<Pixels>, card_style: bool, cx: &App) -> WindowOptions {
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
			window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, initial, cx))),
			..ui_motion::window_options()
		}
	}
}
