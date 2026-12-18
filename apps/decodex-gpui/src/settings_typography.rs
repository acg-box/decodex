//! Appearance controls for application fonts.
use std::{cell::Cell, rc::Rc};

use gpui::{
	Anchor, AnyElement, App, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable as _,
	KeyDownEvent, MouseDownEvent, Pixels, RenderOnce, ScrollEvent, ScrollStrategy, SharedString,
	UniformListScrollHandle, Window,
	prelude::{
		FluentBuilder as _, InteractiveElement as _, IntoElement, ParentElement as _,
		StatefulInteractiveElement as _, Styled as _,
	},
};

use crate::{
	composer_input::{ComposerEvent, ComposerInput, SubmitComposer},
	settings_surface::SettingsSurface,
	shell::{
		DismissStatus, FocusNext, FocusPrevious,
		workspace_symbols::{self, Symbol},
	},
	ui_motion,
	ui_theme::{
		self, BODY_SIZE, CONTROL_SELECTED_FILL, ERROR, FONT_FAMILY, PANEL_DIVIDER,
		POPOVER_CONTENT_PADDING, POPOVER_GAP, POPOVER_PADDING, SETTINGS_CONTROL_HEIGHT,
		SETTINGS_CONTROL_RADIUS,
		typography::{self, FontPreference},
	},
};

const ROW_HEIGHT: f32 = 28.;
const VISIBLE_FONTS: usize = 6;
const MAX_FONT_LIST_HEIGHT: f32 = 224.;
const FIELD_HEIGHT: f32 = 32.;
const FONT_MENU_WIDTH: f32 = 260.;
const MENU_VERTICAL_INSETS: f32 = 2. * (POPOVER_GAP + POPOVER_CONTENT_PADDING);
const SIZE_STEP: f32 = 0.5;

pub(super) struct FontPicker {
	open: Option<FontMenu>,
	size_editor: Option<SizeEditor>,
	triggers: [FocusHandle; typography::Role::ALL.len()],
	anchors: [Rc<Cell<Option<Bounds<Pixels>>>>; typography::Role::ALL.len()],
	size_triggers: [FocusHandle; typography::Role::ALL.len()],
	size_anchors: [Rc<Cell<Option<Bounds<Pixels>>>>; typography::Role::ALL.len()],
}
impl FontPicker {
	pub(super) fn new(cx: &mut Context<SettingsSurface>) -> Self {
		Self {
			open: None,
			size_editor: None,
			triggers: typography::Role::ALL.map(|_| cx.focus_handle().tab_index(0).tab_stop(true)),
			anchors: typography::Role::ALL.map(|_| Rc::default()),
			size_triggers: typography::Role::ALL
				.map(|_| cx.focus_handle().tab_index(0).tab_stop(true)),
			size_anchors: typography::Role::ALL.map(|_| Rc::default()),
		}
	}

	fn trigger(&self, role: typography::Role) -> &FocusHandle {
		&self.triggers[role as usize]
	}

	fn anchor(&self, role: typography::Role) -> &Rc<Cell<Option<Bounds<Pixels>>>> {
		&self.anchors[role as usize]
	}
}

struct SizeEditor {
	role: typography::Role,
	input: Entity<ComposerInput>,
	invalid: bool,
}

struct FontMenu {
	role: typography::Role,
	search: Entity<ComposerInput>,
	families: Vec<SharedString>,
	scroll: UniformListScrollHandle,
	active: usize,
}
impl FontMenu {
	fn options(&self, cx: &App) -> Vec<Option<SharedString>> {
		let query = self.search.read(cx).content().trim().to_lowercase();
		let default = family_label(self.role, self.role.default_family());

		(query.is_empty() || default.to_lowercase().contains(&query))
			.then_some(None)
			.into_iter()
			.chain(
				self.families
					.iter()
					.filter(|name| query.is_empty() || name.to_lowercase().contains(&query))
					.cloned()
					.map(Some),
			)
			.collect()
	}
}

#[derive(IntoElement)]
struct AnchoredMenu {
	id: &'static str,
	trigger: Bounds<Pixels>,
	height: Pixels,
	child: AnyElement,
}
impl RenderOnce for AnchoredMenu {
	fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
		let below = window.viewport_size().height - self.trigger.bottom();
		let (anchor, y) = if below < self.height && self.trigger.top() > below {
			(Anchor::BottomRight, self.trigger.top())
		} else {
			(Anchor::TopRight, self.trigger.bottom())
		};

		gpui::deferred(
			gpui::anchored()
				.anchor(anchor)
				.position(gpui::point(self.trigger.right() + gpui::px(POPOVER_PADDING), y))
				.snap_to_window_with_margin(gpui::px(8.))
				.child(
					gpui::div()
						.w(gpui::px(FONT_MENU_WIDTH + POPOVER_PADDING * 2.))
						.child(ui_motion::popover(self.id, true, self.child)),
				),
		)
		.priority(3)
	}
}

impl SettingsSurface {
	pub(super) fn font_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
		let mut rows = typography::Role::ALL
			.into_iter()
			.map(|role| {
				let font = typography::font(role);
				let description = match role {
					typography::Role::Text => "Used for regular text throughout the app.",
					typography::Role::Code =>
						"Inline code uses this font at the surrounding text size.",
				};

				ui_theme::settings_row()
					.flex_wrap()
					.gap_y(gpui::px(6.))
					.child(ui_theme::settings_label(role.label(), description).min_w(gpui::px(90.)))
					.child(
						gpui::div()
							.ml_auto()
							.w(typography::text_size(250.).max(gpui::px(250.)))
							.max_w_full()
							.flex_none()
							.flex()
							.flex_wrap()
							.items_center()
							.gap_2()
							.child(self.font_picker(role, &font, cx))
							.child(self.size_stepper(role, &font, cx)),
					)
					.into_any_element()
			})
			.collect::<Vec<_>>();

		rows.push(
			ui_theme::settings_row()
				.justify_end()
				.child(
					ui_theme::settings_button("reset-fonts", "Reset fonts")
						.on_click(|_, _, cx| typography::reset(cx))
						.on_key_down(|event, _, cx| {
							if activates(event) {
								typography::reset(cx);

								cx.stop_propagation();
							}
						}),
				)
				.into_any_element(),
		);

		ui_theme::settings_group("Fonts", rows)
	}

	fn font_picker(
		&self,
		role: typography::Role,
		font: &FontPreference,
		cx: &mut Context<Self>,
	) -> impl IntoElement {
		let open = self.fonts.open.as_ref().filter(|menu| menu.role == role);
		let anchor = self.fonts.anchor(role).clone();
		let remember_anchor = anchor.clone();
		let is_open = open.is_some();
		let label = family_label(role, &font.family);
		let trigger = ui_theme::settings_button(format!("font-family-{}", role_id(role)), "")
			.w_full()
			.justify_between()
			.aria_label(format!("{}: {label}", role.label()))
			.aria_expanded(is_open)
			.track_focus(self.fonts.trigger(role))
			.child(gpui::div().min_w_0().truncate().mr_2().child(label))
			.child(workspace_symbols::icon_sized(Symbol::ChevronDown, 10.))
			.on_click(cx.listener(move |s, _, window, cx| s.toggle_font_picker(role, window, cx)))
			.on_key_down(cx.listener(move |s, event: &KeyDownEvent, window, cx| {
				if activates(event) || event.keystroke.key == "down" {
					s.toggle_font_picker(role, window, cx);
					cx.stop_propagation();
				}
			}));
		let menu = open.and_then(|open| {
			let trigger = anchor.get()?;
			let options = open.options(cx);
			let (child, height) = self.font_menu(open, &font.family, options, cx);

			Some(AnchoredMenu { id: "font-menu", trigger, height, child })
		});

		gpui::div()
			.relative()
			.flex_1()
			.min_w(typography::text_size(108.).max(gpui::px(108.)))
			.on_children_prepainted(move |children, _, _| {
				remember_anchor.set(children.first().copied())
			})
			.child(trigger)
			.children(menu)
	}

	fn toggle_font_picker(
		&mut self,
		role: typography::Role,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		if self.fonts.open.as_ref().is_some_and(|open| open.role == role) {
			self.close_font_picker(window, cx);

			return;
		}

		self.fonts.size_editor = None;

		let families = cx
			.text_system()
			.all_font_names()
			.into_iter()
			.filter(|family| {
				!family.is_empty() && !family.starts_with('.') && family != role.default_family()
			})
			.map(SharedString::from)
			.collect::<Vec<_>>();
		let current = typography::font(role).family;
		let active = families.iter().position(|family| family == &current).map_or(0, |i| i + 1);
		let search = cx.new(|cx| ComposerInput::search("Search fonts", "Search system fonts", cx));

		cx.subscribe(&search, |s, search, event: &ComposerEvent, cx| {
			if matches!(event, ComposerEvent::Changed)
				&& let Some(menu) = s.fonts.open.as_mut()
				&& menu.search == search
			{
				menu.active = 0;

				menu.scroll.scroll_to_item(0, ScrollStrategy::Top);
				cx.notify();
			}
		})
		.detach();

		let scroll = UniformListScrollHandle::new();

		scroll.scroll_to_item(active, ScrollStrategy::Center);
		window.focus(&search.focus_handle(cx), cx);

		self.fonts.open = Some(FontMenu { role, search, families, scroll, active });

		cx.notify();
	}

	pub(super) fn dismiss_font_picker_on_scroll(
		&mut self,
		_: &ScrollEvent,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		self.close_font_picker(window, cx);
		self.close_size_editor(window, cx);
	}

	pub(crate) fn close_settings_controls(&mut self, cx: &mut Context<Self>) {
		let font_open = self.fonts.open.take().is_some();
		let size_open = self.fonts.size_editor.take().is_some();

		if font_open || size_open {
			cx.notify();
		}

		self.close_microphone_settings(cx);
	}

	fn close_font_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(menu) = self.fonts.open.take() {
			window.focus(self.fonts.trigger(menu.role), cx);
			cx.notify();
		}
	}

	fn choose_font(
		&mut self,
		family: Option<SharedString>,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		if let Some(menu) = &self.fonts.open {
			typography::set_family(menu.role, family, cx);

			self.close_font_picker(window, cx);
		}
	}

	fn font_menu(
		&self,
		menu: &FontMenu,
		current: &SharedString,
		options: Vec<Option<SharedString>>,
		cx: &mut Context<Self>,
	) -> (AnyElement, Pixels) {
		let role = menu.role;
		let active = menu.active;
		let owner = cx.entity().downgrade();
		let current = current.clone();
		let count = options.len();
		let row_height = typography::control_height(ROW_HEIGHT);
		let field_height = typography::control_height(FIELD_HEIGHT);
		let visible =
			(MAX_FONT_LIST_HEIGHT / f32::from(row_height)).floor().min(VISIBLE_FONTS as f32);
		let list_height = row_height * visible;
		let height = field_height + list_height + gpui::px(4. + MENU_VERTICAL_INSETS);
		let list = gpui::uniform_list("font-options", count, move |range, _, _| {
			range
				.map(|index| {
					let family = options[index].clone();
					let label = family.as_ref().map_or_else(
						|| family_label(role, role.default_family()),
						|family| family.to_string(),
					);
					let selected =
						family.as_deref().unwrap_or(role.default_family()) == current.as_ref();
					let selector = format!("font-option-{label}");
					let owner = owner.clone();

					ui_theme::menu_row(selector.clone(), true)
						.debug_selector(move || selector.clone())
						.role(gpui::Role::MenuItemRadio)
						.aria_label(label.clone())
						.aria_selected(selected)
						.tab_stop(false)
						.h(row_height)
						.flex()
						.items_center()
						.gap_2()
						.when(active == index, |row| row.bg(ui_theme::rgba(CONTROL_SELECTED_FILL)))
						.child(gpui::div().flex_1().min_w_0().truncate().child(label))
						.child(workspace_symbols::menu_check(selected))
						.on_click(move |_, window, cx| {
							let _ =
								owner.update(cx, |s, cx| s.choose_font(family.clone(), window, cx));
						})
				})
				.collect()
		})
		.track_scroll(&menu.scroll)
		.w_full()
		.h_full();
		let panel = gpui::div()
			.id("font-picker")
			.debug_selector(|| "font-picker".into())
			.role(gpui::Role::Dialog)
			.aria_label(format!("Choose {}", role.label().to_lowercase()))
			.occlude()
			.flex()
			.flex_col()
			.gap_1()
			.p(gpui::px(POPOVER_CONTENT_PADDING))
			.on_mouse_down_out(cx.listener(move |s, event: &MouseDownEvent, _, cx| {
				if !s
					.fonts
					.anchor(role)
					.get()
					.is_some_and(|bounds| bounds.contains(&event.position))
				{
					s.fonts.open = None;

					cx.notify();
				}
			}))
			.on_scroll(|_, _, cx| cx.stop_propagation())
			.on_key_down(cx.listener(Self::navigate_font_picker))
			.on_action(cx.listener(|s, _: &SubmitComposer, window, cx| {
				s.accept_font_picker(window, cx);
				cx.stop_propagation();
			}))
			.on_action(cx.listener(|s, _: &DismissStatus, window, cx| {
				s.close_font_picker(window, cx);
				cx.stop_propagation();
			}))
			.on_action(cx.listener(|s, _: &FocusNext, window, cx| {
				s.close_font_picker(window, cx);
				window.focus_next(cx);
				cx.stop_propagation();
			}))
			.on_action(cx.listener(|s, _: &FocusPrevious, window, cx| {
				s.close_font_picker(window, cx);
				window.focus_prev(cx);
				cx.stop_propagation();
			}))
			.child(
				gpui::div()
					.h(field_height)
					.debug_selector(|| "font-search".into())
					.px_2()
					.rounded(gpui::px(SETTINGS_CONTROL_RADIUS))
					.border_1()
					.border_color(ui_theme::rgba(PANEL_DIVIDER))
					.child(menu.search.clone()),
			)
			.child(gpui::div().h(list_height).when(count != 0, |results| results.child(list)).when(
				count == 0,
				|results| {
					results.child(ui_theme::settings_description("No matching fonts").px_2().py_1())
				},
			))
			.into_any_element();

		(panel, height)
	}

	fn navigate_font_picker(
		&mut self,
		event: &KeyDownEvent,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		let delta = match event.keystroke.key.as_str() {
			"escape" => {
				self.close_font_picker(window, cx);
				cx.stop_propagation();

				return;
			},
			"down" => 1,
			"up" => -1,
			_ => return,
		};

		if let Some(menu) = &mut self.fonts.open {
			let count = menu.options(cx).len();

			menu.active = menu.active.saturating_add_signed(delta).min(count.saturating_sub(1));

			if count != 0 {
				menu.scroll.scroll_to_item(menu.active, ScrollStrategy::Nearest);
			}

			cx.notify();
			cx.stop_propagation();
		}
	}

	fn accept_font_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(menu) = &self.fonts.open
			&& let Some(family) = menu.options(cx).into_iter().nth(menu.active)
		{
			self.choose_font(family, window, cx);
		}
	}

	fn size_stepper(
		&self,
		role: typography::Role,
		font: &FontPreference,
		cx: &mut Context<Self>,
	) -> impl IntoElement {
		let id = role_id(role);
		let shown = font.size.or_else(|| role.default_size());
		let value = shown.unwrap_or(BODY_SIZE);
		let label = format!("{value} pt");
		let editor = self.fonts.size_editor.as_ref().filter(|editor| editor.role == role);
		let anchor = self.fonts.size_anchors[role as usize].clone();
		let menu = editor.and_then(|editor| {
			Some(AnchoredMenu {
				id: "point-size-menu",
				trigger: anchor.get()?,
				height: typography::control_height(FIELD_HEIGHT)
					+ typography::control_height(SETTINGS_CONTROL_HEIGHT)
					+ typography::text_size(18. + 16.5)
					+ gpui::px(24. + MENU_VERTICAL_INSETS),
				child: self.size_menu(editor, cx),
			})
		});
		let trigger = ui_theme::settings_button(format!("point-size-{id}"), label.clone())
			.aria_label(format!("{} size: {label}", role.label()))
			.aria_expanded(editor.is_some())
			.track_focus(&self.fonts.size_triggers[role as usize])
			.w(typography::text_size(52.).max(gpui::px(52.)))
			.px_1()
			.on_click(cx.listener(move |s, _, window, cx| s.toggle_size_editor(role, window, cx)))
			.on_key_down(cx.listener(move |s, event: &KeyDownEvent, window, cx| {
				if activates(event) {
					s.toggle_size_editor(role, window, cx);
					cx.stop_propagation();
				}
			}));

		gpui::div()
			.id(SharedString::from(format!("font-size-{id}")))
			.role(gpui::Role::Group)
			.aria_label(format!("{} size", role.label()))
			.ml_auto()
			.flex()
			.flex_none()
			.items_center()
			.gap_1()
			.child(size_button(role, value, -SIZE_STEP, "Decrease", "−"))
			.child(
				gpui::div()
					.relative()
					.on_children_prepainted(move |children, _, _| {
						anchor.set(children.first().copied())
					})
					.child(trigger)
					.children(menu),
			)
			.child(size_button(role, value, SIZE_STEP, "Increase", "+"))
	}

	fn toggle_size_editor(
		&mut self,
		role: typography::Role,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		if self.fonts.size_editor.as_ref().is_some_and(|editor| editor.role == role) {
			self.close_size_editor(window, cx);

			return;
		}

		self.fonts.open = None;

		let value = typography::font(role).size.or_else(|| role.default_size());
		let input = cx.new(|cx| {
			let range = format!("{}–{}", role.min_size(), role.max_size());
			let mut input = ComposerInput::with_placeholder(0, range, "Font size in points", cx);

			if let Some(size) = value {
				input.set_content(&size.to_string(), cx);
			}

			input
		});

		cx.subscribe(&input, |s, input, event: &ComposerEvent, cx| {
			if matches!(event, ComposerEvent::Changed)
				&& let Some(editor) = s.fonts.size_editor.as_mut()
				&& editor.input == input
				&& editor.invalid
			{
				editor.invalid = false;

				cx.notify();
			}
		})
		.detach();

		window.focus(&input.focus_handle(cx), cx);

		self.fonts.size_editor = Some(SizeEditor { role, input, invalid: false });

		cx.notify();
	}

	fn close_size_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(editor) = self.fonts.size_editor.take() {
			window.focus(&self.fonts.size_triggers[editor.role as usize], cx);
			cx.notify();
		}
	}

	fn use_default_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(editor) = &self.fonts.size_editor {
			typography::set_size(editor.role, None, cx);

			self.close_size_editor(window, cx);
		}
	}

	fn apply_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(editor) = &mut self.fonts.size_editor else { return };
		let input = editor.input.read(cx).content().trim();

		if input.is_empty() {
			self.use_default_size(window, cx);
		} else if let Ok(size) = input.parse::<f32>()
			&& (editor.role.min_size()..=editor.role.max_size()).contains(&size)
		{
			typography::set_size(editor.role, Some(size), cx);

			self.close_size_editor(window, cx);
		} else {
			editor.invalid = true;

			cx.notify();
		}
	}

	fn size_menu(&self, editor: &SizeEditor, cx: &mut Context<Self>) -> AnyElement {
		let role = editor.role;
		let range_label = if editor.invalid {
			format!("Enter {}–{} points.", role.min_size(), role.max_size())
		} else {
			format!("{}–{} points", role.min_size(), role.max_size())
		};

		gpui::div()
			.id("font-size-editor")
			.debug_selector(|| "font-size-editor".into())
			.role(gpui::Role::Dialog)
			.aria_label(format!("{} size", role.label()))
			.occlude()
			.flex()
			.flex_col()
			.gap_2()
			.p(gpui::px(POPOVER_CONTENT_PADDING))
			.on_mouse_down_out(cx.listener(move |s, event: &MouseDownEvent, _, cx| {
				let bounds = s.fonts.size_anchors[role as usize].get();

				if !bounds.is_some_and(|bounds| bounds.contains(&event.position)) {
					s.fonts.size_editor = None;

					cx.notify();
				}
			}))
			.on_scroll(|_, _, cx| cx.stop_propagation())
			.on_action(cx.listener(|s, _: &SubmitComposer, window, cx| {
				s.apply_size(window, cx);
				cx.stop_propagation();
			}))
			.on_action(cx.listener(|s, _: &DismissStatus, window, cx| {
				s.close_size_editor(window, cx);
				cx.stop_propagation();
			}))
			.on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
				if event.keystroke.key == "escape" {
					s.close_size_editor(window, cx);
					cx.stop_propagation();
				}
			}))
			.child(ui_theme::settings_label("Font size (pt)", ""))
			.child(
				gpui::div()
					.h(typography::control_height(FIELD_HEIGHT))
					.debug_selector(|| "font-size-input".into())
					.child(editor.input.clone()),
			)
			.child(
				ui_theme::settings_description(range_label)
					.when(editor.invalid, |label| label.text_color(ui_theme::rgb(ERROR))),
			)
			.child(
				gpui::div()
					.flex()
					.justify_end()
					.gap_2()
					.child(
						ui_theme::settings_button("font-size-default", "Use default")
							.on_click(
								cx.listener(|s, _, window, cx| s.use_default_size(window, cx)),
							)
							.on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
								if activates(event) {
									s.use_default_size(window, cx);
									cx.stop_propagation();
								}
							})),
					)
					.child(
						ui_theme::settings_primary_button("font-size-apply", "Apply")
							.on_click(cx.listener(|s, _, window, cx| s.apply_size(window, cx)))
							.on_key_down(cx.listener(|s, event: &KeyDownEvent, window, cx| {
								if activates(event) {
									s.apply_size(window, cx);
									cx.stop_propagation();
								}
							})),
					),
			)
			.into_any_element()
	}
}

fn size_button(
	role: typography::Role,
	current: f32,
	delta: f32,
	action: &'static str,
	glyph: &'static str,
) -> impl IntoElement {
	let next = (current + delta).clamp(role.min_size(), role.max_size());
	let disabled = current == next;
	let control = ui_theme::settings_button(
		format!("font-size-{}-{}", action.to_lowercase(), role_id(role)),
		glyph,
	)
	.w(typography::text_size(24.).max(gpui::px(24.)))
	.px_0()
	.aria_label(format!("{action} {} size", role.label().to_lowercase()))
	.tab_stop(!disabled);

	control.when_else(
		disabled,
		|button| button.opacity(0.4).cursor_default(),
		|button| {
			button
				.on_click(move |_, _, cx| {
					typography::set_size(role, Some(next), cx);
				})
				.on_key_down(move |event: &KeyDownEvent, _, cx| {
					if activates(event) {
						typography::set_size(role, Some(next), cx);

						cx.stop_propagation();
					}
				})
		},
	)
}

fn family_label(role: typography::Role, family: &str) -> String {
	if family == FONT_FAMILY {
		"System font".into()
	} else if family == role.default_family() {
		format!("{family} (Default)")
	} else {
		family.into()
	}
}

fn role_id(role: typography::Role) -> &'static str {
	match role {
		typography::Role::Text => "text",
		typography::Role::Code => "code",
	}
}

fn activates(event: &KeyDownEvent) -> bool {
	!event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space")
}

#[cfg(test)]
mod tests {
	use gpui::{TestAppContext, VisualTestContext};

	use crate::{
		settings_surface::{
			DesktopSettingsController, SettingsCategory, SettingsSurface, fonts::typography, tests,
		},
		ui_frame,
	};

	#[gpui::test]
	fn font_settings_apply_to_the_correct_role_and_reset(cx: &mut TestAppContext) {
		cx.update(crate::composer_input::bind_keys);

		let (settings, visual) = cx.add_window_view(|_, cx| {
			let mut settings = SettingsSurface::new(DesktopSettingsController::production(), cx);

			settings.category = SettingsCategory::Appearance;

			typography::reset(cx);

			settings
		});

		visual.simulate_resize(gpui::size(gpui::px(920.), gpui::px(900.)));
		visual.update(ui_frame::draw_current_frame);

		click(visual, "font-family-code");

		let search = settings.update(visual, |settings, cx| {
			let menu = settings.fonts.open.as_mut().expect("font menu opens");

			menu.families = vec!["Futura".into(), "Optima".into()];

			cx.notify();

			menu.search.clone()
		});

		visual.update(ui_frame::draw_current_frame);

		let unfiltered = visual.debug_bounds("font-picker").unwrap();

		search.update(visual, |input, cx| input.set_content("opt", cx));
		visual.update(ui_frame::draw_current_frame);

		let filtered = visual.debug_bounds("font-picker").unwrap();

		assert_eq!(filtered.size, unfiltered.size);
		assert!(
			(filtered.top() - unfiltered.top()).abs() <= gpui::px(crate::ui_theme::POPOVER_OFFSET)
		);
		assert!(visual.debug_bounds("font-option-Optima").is_some());
		assert!(visual.debug_bounds("font-option-Futura").is_none());

		visual.simulate_keystrokes("enter");
		visual.update(ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("font-picker").is_none());
		assert_eq!(&*typography::font(typography::Role::Code).family, "Optima");
		assert_eq!(
			&*typography::font(typography::Role::Text).family,
			typography::Role::Text.default_family()
		);

		click(visual, "font-size-increase-code");

		assert_eq!(
			typography::font(typography::Role::Code).size,
			typography::Role::Code.default_size().map(|size| size + super::SIZE_STEP),
		);

		click(visual, "point-size-text");

		let input = settings.read_with(visual, |settings, _| {
			settings.fonts.size_editor.as_ref().unwrap().input.clone()
		});

		input.update(visual, |input, cx| input.set_content("22.5", cx));
		visual.simulate_keystrokes("enter");

		assert!(settings.read_with(visual, |settings, _| {
			settings.fonts.size_editor.as_ref().unwrap().invalid
		}));

		input.update(visual, |input, cx| input.set_content("18.5", cx));
		visual.simulate_keystrokes("enter");
		visual.update(ui_frame::draw_current_frame);

		assert_eq!(typography::font(typography::Role::Text).size, Some(18.5));

		click(visual, "point-size-text");
		click(visual, "font-size-default");

		assert_eq!(typography::font(typography::Role::Text).size, None);
		assert_eq!(&*typography::font(typography::Role::Code).family, "Optima");

		click(visual, "reset-fonts");

		assert_eq!(
			&*typography::font(typography::Role::Code).family,
			typography::Role::Code.default_family()
		);
		assert_eq!(typography::font(typography::Role::Code).size, None);
	}

	#[gpui::test]
	fn large_text_font_keeps_font_controls_and_popups_inside_narrow_settings(
		cx: &mut TestAppContext,
	) {
		cx.update(crate::composer_input::bind_keys);

		let (settings, visual) = cx.add_window_view(|_, cx| {
			let mut settings = SettingsSurface::new(DesktopSettingsController::production(), cx);

			settings.category = SettingsCategory::Appearance;

			typography::set_size(
				typography::Role::Text,
				Some(typography::Role::Text.max_size()),
				cx,
			);

			settings
		});

		visual.simulate_resize(gpui::size(gpui::px(304.), gpui::px(360.)));
		visual.update(ui_frame::draw_current_frame);

		let viewport = visual.debug_bounds("settings-scroll-viewport").unwrap();

		for control in ["font-family-text", "point-size-text", "font-size-decrease-text"] {
			let bounds = visual.debug_bounds(control).unwrap();

			assert!(bounds.left() >= viewport.left() && bounds.right() <= viewport.right());
		}

		tests::scroll_to_control(visual, "font-family-text");

		let family = visual.debug_bounds("font-family-text").unwrap();

		assert!(
			viewport.contains(&family.center()),
			"font-family trigger {family:?}, {viewport:?}"
		);

		click(visual, "font-family-text");

		assert!(settings.read_with(visual, |settings, _| settings.fonts.open.is_some()));

		let picker = visual.debug_bounds("font-picker").expect("font picker");

		assert!(picker.top() >= viewport.top() && picker.bottom() <= viewport.bottom());

		let search_height = visual.debug_bounds("font-search").unwrap().size.height;

		assert!(
			(search_height - typography::control_height(super::FIELD_HEIGHT)).abs() < gpui::px(1.)
		);

		visual.simulate_keystrokes("escape");
		visual.update(ui_frame::draw_current_frame);

		tests::scroll_to_control(visual, "point-size-text");

		let size = visual.debug_bounds("point-size-text").unwrap();

		assert!(viewport.contains(&size.center()), "point-size trigger {size:?}, {viewport:?}");

		click(visual, "point-size-text");

		assert!(settings.read_with(visual, |settings, _| settings.fonts.size_editor.is_some()));

		let editor = visual.debug_bounds("font-size-editor").expect("size editor");

		assert!(editor.top() >= viewport.top() && editor.bottom() <= viewport.bottom());

		let size_height = visual.debug_bounds("font-size-input").unwrap().size.height;

		assert!(
			(size_height - typography::control_height(super::FIELD_HEIGHT)).abs() < gpui::px(1.)
		);

		visual.update(|_, cx| typography::reset(cx));
	}

	fn click(visual: &mut VisualTestContext, selector: &'static str) {
		let bounds = visual.debug_bounds(selector).expect(selector);

		visual.simulate_click(bounds.center(), Default::default());
		visual.update(ui_frame::draw_current_frame);
	}
}
