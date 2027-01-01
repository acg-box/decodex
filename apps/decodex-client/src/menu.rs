//! macOS application menu, status item and its independent NSH account window.
mod activity;
mod status_item;

pub(crate) use activity::{empty_overview, metrics};

use std::{
	env, fs,
	sync::LazyLock,
	time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use nsh_core::{
	desktop::{Display, MenuRole, SizeToContent, WindowAttributes, WindowKind, WindowPosition},
	element::{
		self, desktop,
		desktop::{MenuItem, WindowRef},
	},
	keymap::When,
	prelude::{
		self, AccessibilityRole, Accessible, Bounds, Cursor, FontWeight, Interactive, KeyOptions,
		Owner, ParentElement, Points, Styled, View,
	},
};

use crate::{
	Client, Section,
	accounts::service::{Controller, Load, Surface},
	overlay,
	settings::{self, colors},
	tabs::{self, find},
	work, workspace,
};
use activity::Overview;
use decodex_protocol::ClientProfile;

const WIDTH: f32 = 288.;
const EDGE: f32 = 8.;
const SCREEN_MARGIN: f32 = 44.;
const STARTUP_WAIT: Duration = Duration::from_millis(350);
const DEFAULT_ICON: &[u8] = include_bytes!(
	"../../../assets/app-icon/liquid-glass/01-mercury-cloud/StatusBarIcon-22@2x.png"
);

// The service connection owns account work. Closing a window must not cancel a sign-in or
// lose the outcome of a switch dispatched from that window.
#[derive(Clone, Copy, Default)]
struct Accounts(Option<(Owner, Controller)>);

#[derive(Clone, Default)]
struct Status {
	pending: Option<(Option<Bounds<Points>>, Instant)>,
	show_emails: bool,
	popup: Option<WindowRef>,
	client: Option<Client>,
}

pub(crate) fn active_accounts() -> Option<Controller> {
	prelude::global::<Accounts>().get().0.map(|(_, controller)| controller)
}

pub(crate) fn accounts(profile: ClientProfile) -> Controller {
	let session = prelude::global::<Accounts>();

	if let Some((_, controller)) = session.get_untracked().0
		&& controller.profile.get() == profile
	{
		return controller;
	}

	disconnected();

	let (owner, controller) = element::create_root(move || Controller::new(profile));

	session.set(Accounts(Some((owner, controller))));

	controller
}

pub(crate) fn connected(profile: Option<ClientProfile>) {
	if let Some(profile) = profile {
		if settings::menu_bar_visible() || prelude::global::<Accounts>().get_untracked().0.is_some()
		{
			accounts(profile);
		}
	} else {
		disconnected();
	}
}

pub(crate) fn activity_visible(expanded: bool) -> bool {
	let status = prelude::global::<Status>().get_untracked();

	status.popup.is_some()
		|| (expanded
			&& status.client.is_some_and(|client| {
				client.visible.get_untracked() && settings::accounts_visible(client)
			}))
}

pub(crate) fn open_commands(client: Client) {
	if !client.search.get_untracked() {
		client.composer.begin_search();
		client.search.set(true);
	}
}

// Bind type-ahead destinations to the active window. The menu still handles
// clicks and advertises the same shortcuts, including user overrides.
pub(crate) fn search_keys(client: Client) {
	prelude::effect(move || {
		if client.search.get() || !client.visible.get() {
			return;
		}

		let options = KeyOptions { when: When::Always, ..Default::default() };
		let palette = settings::shortcut("mod+k");

		if !palette.is_empty() {
			prelude::on_key_with(&palette, options, move |_| open_commands(client));
		}

		let find = settings::shortcut("mod+f");

		if !find.is_empty() && find::available(client) {
			prelude::on_key_with(&find, options, move |_| find::open(client));
		}
	});
}

pub(crate) fn install(client: Client) {
	let side_chat = prelude::computed(move || side_chat_available(client));
	let can_find = prelude::computed(move || find::available(client));
	let can_export =
		prelude::computed(move || conversation_visible(client) && tabs::can_export(client));

	prelude::effect(move || {
		application_menu(client, side_chat.get(), can_find.get(), can_export.get())
	});

	let status = prelude::global::<Status>();

	status.update(move |state| state.client = Some(client));

	prelude::cleanup(disconnected);

	prelude::effect(move || {
		if !settings::menu_bar_visible() {
			dismiss();

			return;
		}

		// Connection changes are handled by connected(). Keep the same status item.
		if let Some(profile) = client.profile.get_untracked() {
			accounts(profile);
		}

		if !crate::headless() {
			status_item::mount(client);
		}
	});

	watch_pending();
}

pub(crate) fn open_diagnostics() {
	if let Some(client) = prelude::global::<Status>().get_untracked().client {
		open_settings(client, crate::settings::open_diagnostics);
	}
}

pub(crate) fn open_workspace() {
	let client = prelude::global::<Status>().get_untracked().client;

	dismiss();

	if let Some(client) = client {
		client.show_workspace();
	}
}

pub(crate) fn menu_accent() -> u32 {
	colors::usage_chart_ink(crate::dark())
}

pub(crate) fn heading() -> View {
	let dark = crate::dark();
	let accent = menu_accent();

	prelude::view()
		.flex_row()
		.items_center()
		.gap(prelude::px(6.))
		.flex_1()
		.h(prelude::px(24.))
		.cursor(Cursor::Pointer)
		.role(AccessibilityRole::Button)
		.label("Open Decodex")
		.focusable(true)
		.tooltip(overlay::hint("Open Decodex"))
		.rounded(prelude::px(5.))
		.hover(|style| style.bg(prelude::rgba(if dark { 0xffffff14 } else { 0x2619300e })))
		.focus_visible(|style| style.bg(prelude::rgba(0x719ada60)))
		.active(|style| style.opacity(0.65_f32))
		.child(
			prelude::image(heading_icon()).size(prelude::px(17.)).tint_color(prelude::rgb(accent)),
		)
		.child(
			prelude::text("Decodex")
				.font_weight(FontWeight::SEMIBOLD)
				.text_size(prelude::px(14.2))
				.text_color(prelude::rgb(if dark { 0xffffff } else { 0x000000 })),
		)
		.on_press(open_workspace)
}

fn disconnected() {
	let session = prelude::global::<Accounts>();

	if let Some((owner, _)) = session.get_untracked().0 {
		session.set(Accounts(None));

		prelude::global::<Status>().update(|s| s.show_emails = false);

		owner.dispose();
	}
}

fn dismiss() -> bool {
	let status = prelude::global::<Status>();
	let active = status.get_untracked();

	if let Some(popup) = active.popup {
		popup.close();

		return true;
	}

	if active.pending.is_some() {
		status.update(|state| state.pending = None);

		return true;
	}

	false
}

fn conversation_visible(client: Client) -> bool {
	client.visible.get()
		&& client.section.get() == Section::Chat
		&& !client.search.get()
		&& !client.browser.reading()
		&& !client.browser.is_browsing()
}

fn side_chat_available(client: Client) -> bool {
	conversation_visible(client) && tabs::can_create(client)
}

fn toggle(anchor: Option<Bounds<Points>>) {
	if !dismiss() {
		prelude::global::<Status>().update(|s| s.pending = Some((anchor, Instant::now())));
	}
}

fn watch_pending() {
	let status = prelude::global::<Status>();

	// A second click cancels a pending open. The effect also cancels its timeout when
	// the first list read finishes or the status item goes away.
	prelude::effect(move || {
		let current = status.get();
		let Some((anchor, started)) = current.pending else { return };
		let waiting = match active_accounts() {
			Some(controller) => controller.state.with(|s| s.load == Load::Loading),
			None => current.client.is_some_and(|client| client.connecting.get()),
		};

		if waiting {
			drop(prelude::set_timeout(STARTUP_WAIT.saturating_sub(started.elapsed()), move || {
				open(anchor)
			}));
		} else {
			open(anchor);
		}
	});
}

fn destination(title: &'static str, section: Section, client: Client) -> MenuItem {
	MenuItem::new(title).on_select(move || navigate(client, section))
}

fn navigate(client: Client, section: Section) {
	dismiss();

	client.show_workspace();
	client.search.set(false);

	if section == Section::Settings {
		settings::open_general(client);
	} else {
		client.section.set(section);
	}
}

fn settings_item(client: Client, title: &'static str, open: fn(Client)) -> MenuItem {
	MenuItem::new(title).on_select(move || open_settings(client, open))
}

fn open_settings(client: Client, open: fn(Client)) {
	dismiss();

	client.show_workspace();
	client.search.set(false);

	open(client);
}

fn file_menu(client: Client, side_chat: bool, can_export: bool) -> MenuItem {
	MenuItem::submenu(
		"File",
		[
			MenuItem::new("New Chat").shortcut(&settings::shortcut("mod+n")).on_select(move || {
				client.show_workspace();
				client.new_chat_here();
			}),
			MenuItem::new("New Temporary Side Chat")
				.shortcut(&settings::shortcut("mod+alt+s"))
				.disabled(!side_chat)
				.on_select(move || {
					if side_chat_available(client) {
						client.ask_in_side_chat("");
					}
				}),
			MenuItem::separator(),
			MenuItem::new("Export Transcript…").disabled(!can_export).on_select(move || {
				if conversation_visible(client) {
					tabs::open_transcript(client);
				}
			}),
			MenuItem::separator(),
			MenuItem::role(MenuRole::Close).label("Close Window"),
		],
	)
}

fn application_menu(client: Client, side_chat: bool, can_find: bool, can_export: bool) {
	let visible = client.visible.get();
	let title_search = client.browser.searchable();
	let next = visible && can_find && !title_search;

	// NSH supplies the native Edit menu, including text-field shortcuts.
	desktop::set_application_menu(vec![
		MenuItem::submenu(
			"Decodex",
			[
				MenuItem::role(MenuRole::About),
				MenuItem::separator(),
				destination("Settings…", Section::Settings, client)
					.shortcut(&settings::shortcut("mod+,")),
				destination("Accounts…", Section::Accounts, client),
				settings_item(client, "Components…", crate::settings::open_components),
				settings_item(client, "Diagnostics…", crate::settings::open_diagnostics)
					.shortcut(&settings::shortcut("mod+3")),
				MenuItem::separator(),
				MenuItem::role(MenuRole::Hide),
				MenuItem::role(MenuRole::HideOthers),
				MenuItem::role(MenuRole::ShowAll),
				MenuItem::separator(),
				MenuItem::role(MenuRole::Quit),
			],
		),
		file_menu(client, side_chat, can_export),
		MenuItem::submenu(
			"View",
			[
				MenuItem::new("Search and Commands…")
					.shortcut(&settings::shortcut("mod+k"))
					.on_select(move || {
						if !client.visible.get_untracked() {
							client.show_workspace();
						}

						open_commands(client);
					}),
				MenuItem::new(if title_search {
					"Search Conversations…"
				} else {
					"Find in Conversation…"
				})
				.shortcut(&settings::shortcut("mod+f"))
				.disabled(!visible || !can_find)
				.on_select(move || find::open(client)),
				MenuItem::new("Find Next")
					.shortcut(&settings::shortcut("mod+g"))
					.disabled(!next)
					.on_select(move || find::step(client, false)),
				MenuItem::new("Find Previous")
					.shortcut(&settings::shortcut("mod+shift+g"))
					.disabled(!next)
					.on_select(move || find::step(client, true)),
				MenuItem::new(if client.compact.get() { "Show Sidebar" } else { "Hide Sidebar" })
					.shortcut(&settings::shortcut("mod+e"))
					.disabled(!visible)
					.on_select(move || workspace::toggle_sidebar(client)),
				MenuItem::new("Toggle Agents Dock")
					.shortcut(&settings::shortcut("mod+j"))
					.disabled(!visible)
					.on_select(move || workspace::toggle_dock(client)),
				MenuItem::new("Toggle Overview")
					.shortcut(&settings::shortcut("mod+b"))
					.disabled(!visible)
					.on_select(move || workspace::toggle_overview(client)),
				MenuItem::separator(),
				MenuItem::new("Back")
					.shortcut(&settings::shortcut("mod+["))
					.disabled(!visible || !client.back_available())
					.on_select(move || client.travel(false)),
				MenuItem::new("Forward")
					.shortcut(&settings::shortcut("mod+]"))
					.disabled(!visible || !client.can_forward.get())
					.on_select(move || client.travel(true)),
				MenuItem::separator(),
				destination("Chat", Section::Chat, client).shortcut(&settings::shortcut("mod+1")),
				destination("Projects", Section::Projects, client),
				MenuItem::new("All tasks").on_select(move || {
					dismiss();

					client.show_workspace();

					work::open_all(client);
				}),
				destination("Automations", Section::Automations, client),
				MenuItem::new("Reload Workspace")
					.shortcut(&settings::shortcut("mod+shift+r"))
					.disabled(!visible)
					.on_select(move || client.refresh()),
				MenuItem::new("Agent Graph").on_select(move || {
					client.show_workspace();
					client.search.set(false);

					workspace::show_graph(client);
				}),
			],
		),
		MenuItem::submenu(
			"Window",
			[
				MenuItem::role(MenuRole::Minimize),
				MenuItem::role(MenuRole::Zoom),
				MenuItem::role(MenuRole::ToggleFullScreen),
				MenuItem::separator(),
				MenuItem::new("Show Decodex").on_select(move || client.show_workspace()),
			],
		),
	]);
}

fn place(anchor: Option<Bounds<Points>>, displays: &[Display]) -> (WindowPosition, Points, Points) {
	let fallback = prelude::px(800. - SCREEN_MARGIN);
	let Some(item) = anchor else { return (WindowPosition::Center, prelude::px(WIDTH), fallback) };
	let center = item.center();
	let top = item.bottom() + prelude::px(4.);
	let Some(screen) = displays.iter().find(|display| display.bounds.contains(&center)) else {
		return (
			WindowPosition::At(prelude::point(center.x - prelude::px(WIDTH / 2.), top)),
			prelude::px(WIDTH),
			fallback,
		);
	};
	let visible = screen.visible_bounds;
	let width =
		prelude::px(WIDTH).min((visible.size.width - prelude::px(2. * EDGE)).max(prelude::px(1.)));
	let left = visible.left() + prelude::px(EDGE);
	let x = (center.x - prelude::px(width.0 / 2.))
		.min(visible.right() - prelude::px(EDGE) - width)
		.max(left);
	let y = top.max(visible.top() + prelude::px(EDGE));
	let room = (visible.size.height - prelude::px(SCREEN_MARGIN))
		.min(visible.bottom() - y - prelude::px(EDGE))
		.max(prelude::px(1.));

	(WindowPosition::At(prelude::point(x, y)), width, room)
}

fn open(anchor: Option<Bounds<Points>>) {
	let status = prelude::global::<Status>();
	let (position, width, room) = place(anchor, &desktop::displays());
	let mut attributes = WindowAttributes::default();

	attributes.transparent = Some(true);
	// The cards already cast their own shadows. A window shadow would also
	// trace the translucent gaps between them.
	attributes.shadow = Some(false);
	attributes.movable = Some(false);
	attributes.size_to_content = Some(SizeToContent::Height);

	let popup = desktop::open_window(
		desktop::window()
			.id("accounts-status")
			.kind(WindowKind::Popup)
			.title("Decodex Accounts".to_owned())
			.default_position(position)
			.default_size(prelude::size(width, prelude::px(101.).min(room)))
			.attributes(attributes)
			.on_open_change(move |_| {
				let controller = prelude::global::<Accounts>()
					.get_untracked()
					.0
					.map(|(_, controller)| controller);
				let visible = controller.is_some_and(|c| {
					c.state.with_untracked(|state| state.emails == Some(Surface::Menu))
				});

				status.update(|state| {
					state.popup = None;
					state.show_emails = visible;
				});

				if let Some(controller) = controller {
					controller.hide_emails();
				}
			})
			.content(move || panel(width, room)),
	);
	let opened = popup.is_some();

	status.update(|state| {
		state.pending = None;
		state.popup = popup;
	});

	if !opened && let Some(client) = status.get_untracked().client {
		client.show_workspace();
		client.section.set(Section::Accounts);
	}
}

fn panel(width: Points, room: Points) -> View {
	prelude::on_key("escape", move |_| {
		if !active_accounts().is_some_and(|c| c.cancel_card(Surface::Menu)) {
			dismiss();
		}
	});

	// The spaces around and between cards belong to the transparent status window.
	prelude::view().w(width).max_h(room).overflow_hidden().child(prelude::dynamic(move || {
		let status = prelude::global::<Status>().get_untracked();
		let controller =
			active_accounts().filter(|_| status.client.is_none_or(|client| client.connected.get()));
		let Some(controller) = controller else {
			let loading = status.client.is_some_and(|client| client.connecting.get());

			return crate::accounts::menu(None, None, room, loading);
		};

		if status.show_emails {
			controller.state.update(|state| state.emails = Some(Surface::Menu));
		}

		controller.state.update(|s| s.opening_menu = true);

		controller.reload();

		// A late first total must not move a row under the pointer.
		let overview = prelude::stored(controller.state.with_untracked(Overview::at_open));
		let status =
			prelude::computed(move || controller.state.with(|s| (s.load, s.accounts.is_empty())));

		prelude::view().max_h(room).child(prelude::dynamic(move || {
			status.get();

			let summary = overview.with(|cache| cache.is_some()).then(|| {
				prelude::view().child(prelude::dynamic(move || {
					overview.with(|cache| {
						cache.as_mut().map(|cache| controller.state.with(|s| cache.render(s)))
					})
				}))
			});

			crate::accounts::menu(Some(controller), summary, room, false)
		}))
	}))
}

// The heading in the NSH account popup tints the same mask in the accent color.
fn heading_icon() -> &'static str {
	static ICON: LazyLock<String> = LazyLock::new(|| {
		let packaged = env::current_exe()
			.ok()
			.and_then(|exe| {
				let dir = exe.parent()?;

				dir.ends_with("MacOS").then(|| dir.join("../Resources/StatusBarIcon-22@2x.png"))
			})
			.and_then(|path| fs::read(path).ok());
		let image = STANDARD.encode(packaged.as_deref().unwrap_or(DEFAULT_ICON));

		format!("data:image/png;base64,{image}")
	});

	&ICON
}

#[cfg(test)]
mod tests {
	use nsh_core::{
		ApproxTextEngine, Command, Core, MountItem,
		desktop::{self, DesktopCommand, DisplayId, Shortcut, WindowRequest},
		element::Root,
		image,
		platform::Os,
		prelude::{
			self, Component, Environment, EventKind, EventPayload, Interactive as _, IntoElement,
			NoEvent, ParentElement as _, Scope,
		},
	};
	use objc2_app_kit::NSBitmapImageRep;
	use objc2_foundation::NSData;

	use crate::{
		accounts,
		menu::{
			self, Client, DEFAULT_ICON, Display, SCREEN_MARGIN, Section, Status, WindowKind,
			WindowPosition, status_item,
		},
		settings,
	};

	struct RecoveryMenuFixture<const MENU: bool>;
	impl<const MENU: bool> Component for RecoveryMenuFixture<MENU> {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let menu = MENU;
			let client = Client::new();

			client.section.set(Section::Accounts);
			client.visible.set(!menu);

			prelude::global::<Status>().set(Status { client: Some(client), ..Default::default() });

			prelude::dynamic(move || {
				if client.section.get() == Section::Settings && client.visible.get() {
					return settings::panel(client).into_element();
				}
				if menu {
					menu::panel(prelude::px(322.), prelude::px(520.)).into_element()
				} else {
					accounts::panel(client).into_element()
				}
			})
		}
	}

	#[test]
	fn open_diagnostics_from_accounts_or_the_menu_when_the_service_is_offline() {
		for menu in [false, true] {
			let mut core =
				Core::new(ApproxTextEngine, prelude::size(prelude::px(920.), prelude::px(680.)));
			let root = if menu {
				Root::new::<RecoveryMenuFixture<true>>(|| ())
			} else {
				Root::new::<RecoveryMenuFixture<false>>(|| ())
			};

			core.mount_root(&root);

			let find = |batch: &nsh_core::MountBatch, label: &str| {
				batch.items.iter().find_map(|item| match item {
					MountItem::ViewProps { id, props }
						if props.accessibility.label.as_deref() == Some(label) =>
						Some(*id),
					_ => None,
				})
			};
			let start = core.commit().unwrap();
			let opener = find(&start, "Open Diagnostics").expect("offline recovery");

			assert!(find(&start, "Reload accounts").is_none());
			assert!(core.component_event(opener, EventKind::Press, &EventPayload::None));

			let opened = core.commit().unwrap();

			assert!(find(&opened, "Copy report").is_some(), "menu={menu}");
			assert!(find(&opened, "Retry").is_some(), "menu={menu}");
			assert!(
				opened.items.iter().any(
					|item| matches!(item,MountItem::Text{text,..} if text.text=="Disconnected")
				)
			);
		}
	}

	#[nsh_core::prelude::component]
	fn TrayHost() -> impl IntoElement {
		let client = Client::new();

		menu::install(client);

		prelude::view()
			.child(
				prelude::view()
					.test_id("toggle")
					.on_press(move || status_item::Action::Toggle(None).perform(client)),
			)
			.child(
				prelude::view()
					.test_id("accounts")
					.on_press(move || status_item::Action::GoTo(Section::Accounts).perform(client)),
			)
			.child(prelude::text(move || format!("{:?}", client.section.get())))
	}

	fn mounted_core() -> Core<ApproxTextEngine> {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(1_024.), prelude::px(768.)));

		core.set_environment(Environment { os: Os::MacOs, ..Default::default() });
		core.mount_root(&Root::of::<TrayHost>());

		core
	}

	#[test]
	fn file_menu_disables_side_chat_and_export_without_an_active_chat() {
		let initial = mounted_core().commit().unwrap();
		let files = initial
			.items
			.iter()
			.find_map(|item| {
				let MountItem::Command { command: Command::Desktop(cmd), .. } = item else {
					return None;
				};
				let DesktopCommand::SetMenu(Some(menu)) = &**cmd else { return None };

				menu.iter().find_map(|item| match item {
					desktop::MenuItem::Submenu { label, items, .. } if label == "File" =>
						Some(items),
					_ => None,
				})
			})
			.expect("File menu");
		let shortcut = Shortcut::parse("cmd+option+s", true).unwrap();

		assert!(
			files.iter().any(|item| matches!(item, desktop::MenuItem::Action(a)
			if a.label == "New Temporary Side Chat" && a.shortcut == Some(shortcut) && !a.enabled))
		);
		assert!(files.iter().any(|item| matches!(item, desktop::MenuItem::Action(a)
			if a.label == "Export Transcript…" && !a.enabled)));
	}

	#[test]
	fn tray_click_opens_a_content_sized_popup_and_second_click_closes_it() {
		let mut core = mounted_core();
		let initial = core.commit().unwrap();
		let press = |core: &mut Core<_>, name| {
			let target = initial
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::ViewProps { id, props }
						if props.test_id.as_deref() == Some(name) =>
						Some(*id),
					_ => None,
				})
				.expect("status item action");

			assert!(core.component_event(target, EventKind::Press, &EventPayload::None));
		};

		press(&mut core, "toggle");

		let opened = core.commit().expect("first click");
		let mut window = None;
		let mut height = None;

		for item in &opened.items {
			if let MountItem::Command { id, command: Command::Desktop(command) } = item {
				match &**command {
					DesktopCommand::OpenWindow(open) if open.options.kind == WindowKind::Popup => {
						assert_eq!(open.options.attributes.close_on_blur, Some(true));
						assert_eq!(open.options.attributes.close_on_escape, Some(true));
						assert_eq!(open.options.attributes.shadow, Some(false));

						window = Some(*id);
					},
					DesktopCommand::Request(WindowRequest::SetContentSize {
						height: h, ..
					}) => height = *h,
					_ => {},
				}
			}
		}

		let popup = window.expect("NSH status popup");

		assert!(
			opened.items.iter().any(|item| matches!(item,
				MountItem::ViewStyle {style, ..} if style.border_radius == prelude::px(16.)
					&& style.glass_effect == nsh_core::GlassEffect::Regular
					&& style.effects.as_ref().is_some_and(|e| !e.box_shadows.is_empty())
			)),
			"menu bar uses the panel geometry with its own glass"
		);
		assert!(
			height.is_some_and(|h| h > prelude::px(40.) && h <= prelude::px(800. - SCREEN_MARGIN)),
			"height {height:?}"
		);

		press(&mut core, "toggle");

		let closed = core.commit().expect("second click");

		assert!(closed.items.iter().any(
			|i| matches!(i, MountItem::Delete { id } | MountItem::Remove {id} if *id == popup)
		));

		press(&mut core, "accounts");

		let navigation = core.commit().expect("open Accounts");

		assert!(
			navigation
				.items
				.iter()
				.any(|item| matches!(item, MountItem::Text {text, ..} if text.text == "Accounts"))
		);
	}

	#[test]
	fn status_item_tracks_the_display_and_excludes_the_dock() {
		let display = Display::new(
			DisplayId(1),
			prelude::bounds(
				prelude::point(prelude::px(-1_024.), prelude::px(0.)),
				prelude::size(prelude::px(1_024.), prelude::px(800.)),
			),
			prelude::bounds(
				prelude::point(prelude::px(-1_024.), prelude::px(25.)),
				prelude::size(prelude::px(1_024.), prelude::px(710.)),
			),
			false,
		);
		let item = |x| {
			prelude::bounds(
				prelude::point(prelude::px(x), prelude::px(0.)),
				prelude::size(prelude::px(22.), prelude::px(25.)),
			)
		};
		let screens = [display];

		for (origin, expected) in [(-1_024., -1_016.), (-700., -833.), (-22., -296.)] {
			assert_eq!(
				menu::place(Some(item(origin)), &screens),
				(
					WindowPosition::At(prelude::point(prelude::px(expected), prelude::px(33.))),
					prelude::px(288.),
					prelude::px(666.)
				)
			);
		}
	}

	#[test]
	fn the_header_uses_the_status_mask_and_keeps_the_background_clear() {
		let (_, bytes) = image::decode_data_uri(menu::heading_icon()).unwrap();

		assert_eq!(bytes.as_slice(), DEFAULT_ICON);

		let mask = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(&bytes)).unwrap();
		let (width, height) = (mask.pixelsWide(), mask.pixelsHigh());

		assert_eq!((width, height), (44, 44));

		let ink = (0..height)
			.flat_map(|y| (0..width).map(move |x| (x, y)))
			.filter(|&(x, y)| mask.colorAtX_y(x, y).unwrap().alphaComponent() > 0.5)
			.count();

		assert!((44 * 44 / 10..44 * 44 / 2).contains(&ink));
	}
}
