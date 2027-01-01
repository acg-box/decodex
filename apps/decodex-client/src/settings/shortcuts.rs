//! Focus-scoped recording for the native macOS menu. A changed binding updates the menu
//! immediately.
use std::collections::BTreeMap;

use nsh_core::{
	desktop::Shortcut,
	element,
	keymap::Keystroke,
	platform::Os,
	prelude::{
		self, Accessible as _, Element as _, Interactive as _, IntoElement, KeyCapture, KeyEvent,
		ParentElement as _, Prop, Signal, SignalEquals, Styled as _, View,
	},
};

use crate::settings;

type Overrides = BTreeMap<String, Vec<String>>;

// System menu commands remain visible in the read-only macOS section.
pub(crate) const CYCLE_REASONING: &str = "alt+r";
pub(crate) const CYCLE_SPEED: &str = "alt+f";

const STORAGE: &str = "DecodexKeyboardShortcuts";
const COMMANDS: [(&str, &str, &str); 19] = [
	(CYCLE_REASONING, "CycleReasoningLevel", "Cycle reasoning level"),
	(CYCLE_SPEED, "CycleSpeed", "Cycle speed"),
	("ctrl+alt+shift+=", "GrowPanels", "Enlarge all visible panels"),
	("ctrl+alt+=", "GrowPanel", "Enlarge focused panel"),
	("alt+down", "MoveAccountDown", "Move account down"),
	("alt+up", "MoveAccountUp", "Move account up"),
	("mod+alt+s", "OpenSideChat", "New side chat"),
	("mod+3", "ActivateHealth", "Open diagnostics"),
	("mod+1", "ActivateAgent", "Open workspace"),
	("mod+shift+r", "ReloadWorkspace", "Reload workspace"),
	("ctrl+alt+shift+0", "ResetPanels", "Reset all visible panel sizes"),
	("ctrl+alt+0", "ResetPanel", "Reset focused panel size"),
	("mod+k", "OpenGlobalCommands", "Search and commands"),
	("ctrl+alt+shift+-", "ShrinkPanels", "Shrink all visible panels"),
	("ctrl+alt+-", "ShrinkPanel", "Shrink focused panel"),
	("mod+j", "ToggleGraph", "Toggle Agents Dock"),
	("mod+b", "ToggleInspector", "Toggle overview"),
	("shift+escape", "ToggleContentFullscreen", "Toggle content fullscreen"),
	("mod+e", "ToggleSidebar", "Toggle sidebar"),
];
const MENU: &[(&str, &str)] = &[
	("mod+,", "Open Settings"),
	("mod+n", "New chat"),
	("mod+f", "Find in conversation"),
	("mod+g", "Find next"),
	("mod+shift+g", "Find previous"),
	("mod+[", "Back"),
	("mod+]", "Forward"),
];
// AppKit owns the editing commands and handles marked text before the composer.
const STANDARD: &[(&str, &str)] = &[
	("Send message", "↩ / ⌘↩"),
	("Insert newline", "⇧↩ / ⌥↩ / ⌃↩"),
	("Use prompt suggestion", "⇥"),
	("Insert tab", "⌥⇥"),
	("Dismiss or interrupt reply", "⎋"),
	("Undo", "⌘Z"),
	("Redo", "⇧⌘Z"),
	("Select all", "⌘A"),
	("Cut", "⌘X"),
	("Copy", "⌘C"),
	("Paste", "⌘V"),
	("Paste as plain text", "⇧⌘V / ⌥⇧⌘V"),
	("Move one character", "← / → / ⌃B / ⌃F"),
	("Move one word", "⌥← / ⌥→ / ⌃⌥B / ⌃⌥F"),
	("Move to line boundary", "⌘← / ⌘→"),
	("Move to paragraph boundary", "⌃A / ⌃E"),
	("Move to document boundary", "⌘↑ / ⌘↓"),
	("Extend selection by word", "⌥⇧← / ⌥⇧→"),
	("Extend selection to line boundary", "⇧⌘← / ⇧⌘→"),
	("Extend selection to document boundary", "⇧⌘↑ / ⇧⌘↓"),
	("Delete backward or forward", "⌃H / ⌃D"),
	("Delete previous word", "⌥⌫"),
	("Delete to start of line", "⌘⌫"),
	("Delete to end of paragraph", "⌃K"),
	("Paste deleted text", "⌃Y"),
	("Transpose characters", "⌃T"),
	("Insert newline before caret", "⌃O"),
	("Center insertion point", "⌃L"),
	("Previous or next line", "⌃P / ⌃N"),
	("Emoji and symbols", "⌃⌘Space"),
	("Delete to end of line", "⌘⌦"),
	("Delete next word", "⌥⌦"),
	("Select to paragraph boundary", "⌃⇧A / ⌃⇧E"),
	("Select one line", "⌃⇧P / ⌃⇧N"),
	("Move by paragraph", "⌥↑ / ⌥↓"),
	("Scroll to document boundary", "Home / End"),
	("Scroll by page", "Page Up / Page Down"),
	("Move by page", "⌥Page Up / ⌥Page Down"),
];

#[derive(Clone, Default)]
struct Recording(Option<&'static str>);

#[derive(Clone)]
struct Bindings {
	saved: Overrides,
	keys: BTreeMap<&'static str, String>,
}
impl Bindings {
	fn restore(saved: Overrides) -> Self {
		let mut keys: BTreeMap<_, _> =
			COMMANDS.into_iter().map(|(default, _, _)| (default, default.to_owned())).collect();

		for (default, id, _) in COMMANDS {
			let Some(key) = saved
				.iter()
				.find(|(name, _)| name.split(':').any(|part| part == id))
				.and_then(|(_, v)| v.first())
			else {
				continue;
			};
			let value = key
				.replace("cmd-", "mod+")
				.replace("alt-", "alt+")
				.replace("ctrl-", "ctrl+")
				.replace("shift-", "shift+");

			if validate(&value).is_ok() {
				keys.insert(default, value);
			}
		}

		// Resolve all valid assignments together, so command order cannot break a swap.
		// A damaged record falls back to defaults, including any secondary collisions.
		while let Some(conflict) = keys.iter().find_map(|(&name, value)| {
			(value != name
				&& keys.iter().any(|(&other, assigned)| {
					name != other && Shortcut::parse(value, true) == Shortcut::parse(assigned, true)
				}))
			.then_some(name)
		}) {
			keys.insert(conflict, conflict.to_owned());
		}

		Self { saved, keys }
	}

	fn assign(&mut self, default: &'static str, value: String) -> Result<(), String> {
		let key = validate(&value)?;

		for (other, _, label) in COMMANDS {
			if default != other && self.keys.get(other).is_some_and(|s| validate(s) == Ok(key)) {
				return Err(format!("Already used by {label}. Choose another shortcut."));
			}
		}

		let (_, id, _) =
			COMMANDS.iter().find(|(d, _, _)| *d == default).ok_or("Unknown command.")?;

		self.saved.retain(|name, _| !name.split(':').any(|part| part == *id));

		if value != default {
			self.saved.insert((*id).into(), vec![value.clone()]);
		}

		self.keys.insert(default, value);

		Ok(())
	}

	fn save(self) {
		let json = serde_json::to_string(&self.saved).expect("string key assignments");

		settings::preference(STORAGE, Some(&json));
		prelude::global::<Self>().set(self);
	}
}

impl Default for Bindings {
	fn default() -> Self {
		Self::restore(
			settings::preference(STORAGE, None)
				.and_then(|s| serde_json::from_str(&s).ok())
				.unwrap_or_default(),
		)
	}
}

pub(super) fn cancel() -> bool {
	let active = prelude::global::<Recording>();

	if active.get_untracked().0.is_none() {
		return false;
	}

	active.set(Recording(None));

	true
}

pub(super) fn panel() -> View {
	let recording = prelude::global::<Recording>();

	prelude::cleanup(|| {
		cancel();
	});

	let query = prelude::signal(String::new());
	let standard = prelude::signal(false);

	prelude::view().gap(prelude::px(8.)).child(shortcut_search(query)).child(prelude::dynamic(
		move || {
			let filter = query.get().to_lowercase();
			let active = recording.get().0;
			let mut rows = Vec::new();

			for (default, _, title) in COMMANDS {
				let key = shortcut(default);
				let mut display = label(&key);

				if default == "mod+1" {
					display = format!("⌘2 / {display}");
				} else if key == default && default.ends_with("+=") {
					let plus = display.replace('=', "+");

					if plus != display {
						display = format!("{display} / {plus}");
					}
				}
				if !matches(title, &display, &key, &filter) {
					continue;
				}
				if active == Some(default) {
					rows.push(recorder(default, title).into_element());

					continue;
				}

				let change = settings::choice_button(
					display,
					format!("Record shortcut for {title}"),
					false,
					move || recording.set(Recording(Some(default))),
				);

				rows.push(shortcut_row(title, change).into_element());
			}

			let mut content = prelude::view().gap(prelude::px(4.));
			let app = !rows.is_empty();

			if app {
				content = content
					.child(
						settings::body("App shortcuts").text_color(|| prelude::rgb(super::muted())),
					)
					.child(prelude::view().children(rows));
			}

			let fixed: Vec<_> = MENU
				.iter()
				.map(|(key, title)| (*title, label(key), *key))
				.chain(STANDARD.iter().map(|(title, keys)| (*title, (*keys).to_owned(), "")))
				.filter(|(title, display, key)| matches(title, display, key, &filter))
				.collect();

			if fixed.is_empty() {
				return if app {
					content
				} else {
					content.child(settings::note("No matching shortcuts."))
				};
			}

			let expanded = !filter.is_empty() || standard.get();
			let toggle = nsh_base::button()
				.accessibility_label("macOS shortcuts (read-only)")
				.expanded(expanded)
				.cursor_pointer()
				.flex_row()
				.gap(prelude::px(6.))
				.items_center()
				.min_h(|| prelude::px(super::control_size(30.)))
				.child(crate::icon(
					if expanded { "chevron-down" } else { "chevron-right" },
					11.,
					super::muted(),
				))
				.child(
					settings::body("macOS shortcuts (read-only)")
						.text_color(|| prelude::rgb(super::muted())),
				)
				.on_press(move || standard.update(|show| *show = !*show));

			content = content.child(toggle);

			if expanded {
				content = content.child(
					prelude::view().children(
						fixed
							.into_iter()
							.map(|(title, keys, _)| shortcut_row(title, settings::body(keys))),
					),
				);
			}

			content
		},
	))
}

pub(crate) fn shortcut(default: &'static str) -> String {
	prelude::global::<Bindings>()
		.with(|v| v.keys.get(default).cloned().unwrap_or_else(|| default.to_owned()))
}

pub(crate) fn shortcut_label(default: &'static str) -> String {
	label(&shortcut(default))
}

pub(crate) fn account_step(event: &KeyEvent) -> Option<isize> {
	let pressed = Shortcut::parse(&stroke(event)?, true).ok()?;

	[("alt+up", -1), ("alt+down", 1)]
		.into_iter()
		.find_map(|(s, step)| (Shortcut::parse(&shortcut(s), true) == Ok(pressed)).then_some(step))
}

fn shortcut_search(query: Signal<String>) -> View {
	let field = element::input()
		.label("Search commands or shortcuts")
		.placeholder("Search commands or shortcuts")
		.auto_correct(false)
		.value(query)
		.on_change(move |s: &str| {
			query.set(s.trim_start().to_owned());
		})
		.flex_1()
		.text_size(prelude::px(12.5))
		.text_color(|| prelude::rgb(super::ink()));

	prelude::view()
		.flex_row()
		.gap(prelude::px(6.))
		.items_center()
		.min_h(|| prelude::px(super::control_size(32.)))
		.px(prelude::px(8.))
		.rounded(prelude::px(6.))
		.border(prelude::px(0.5))
		.border_color(prelude::rgba(super::tint()))
		.bg(prelude::rgba(super::tint()))
		.child(crate::icon("activity-search", 13., super::muted))
		.child(field)
		.child(crate::icon("keyboard", 13., super::muted))
}

fn validate(text: &str) -> Result<Shortcut, &'static str> {
	let key =
		Shortcut::parse(text, true).map_err(|_| "Choose a letter, number or punctuation key.")?;
	let stroke = Keystroke::parse(text, Os::MacOs).map_err(|_| "Choose another shortcut.")?;

	if MENU.iter().any(|(s, _)| Shortcut::parse(s, true) == Ok(key))
		|| stroke.reserved(Os::MacOs).is_some()
		|| [
			"mod+w",
			"mod+a",
			"mod+c",
			"mod+v",
			"mod+x",
			"mod+z",
			"mod+shift+z",
			"mod+space",
			"mod+tab",
			"mod+shift+v",
			"mod+alt+shift+v",
			"mod+2",
			"mod+enter",
			"mod+delete",
			"ctrl+enter",
		]
		.iter()
		.any(|s| Shortcut::parse(s, true) == Ok(key))
	{
		return Err("This shortcut belongs to macOS or text editing.");
	}

	let option_letter =
		key.alt && matches!(key.key, nsh_core::desktop::Key::Char(c) if c.is_ascii_alphabetic());

	if !option_letter
		&& !matches!(text, "shift+escape" | "alt+up" | "alt+down")
		&& (!(key.meta || key.ctrl)
			|| !matches!(key.key, nsh_core::desktop::Key::Char(_) | nsh_core::desktop::Key::F(_)))
	{
		return Err("Use Option with a letter, or Command or Control with a key.");
	}

	Ok(key)
}

fn label(key: &str) -> String {
	Shortcut::parse(key, true).map(|s| s.label_for(Os::MacOs)).unwrap_or_default()
}

fn stroke(event: &KeyEvent) -> Option<String> {
	if event.repeat
		|| event.is_composing
		|| matches!(event.key.as_ref(), "Meta" | "Control" | "Shift" | "Alt" | "CapsLock")
	{
		return None;
	}

	let key = match event.code.as_ref() {
		"ArrowUp" => "up",
		"ArrowDown" => "down",
		"Comma" => ",",
		"Period" => ".",
		"BracketLeft" => "[",
		"BracketRight" => "]",
		"Semicolon" => ";",
		"Quote" => "'",
		"Slash" => "/",
		"Backslash" => "\\",
		"Minus" => "-",
		"Equal" => "=",
		"Backquote" => "`",
		code => code
			.strip_prefix("Key")
			.or_else(|| code.strip_prefix("Digit"))
			.unwrap_or(event.key.as_ref()),
	};
	let m = event.modifiers;
	let mut value = String::new();

	for (pressed, part) in
		[(m.cmd, "mod+"), (m.ctrl, "ctrl+"), (m.alt, "alt+"), (m.shift, "shift+")]
	{
		if pressed {
			value.push_str(part);
		}
	}

	value.push_str(&key.to_ascii_lowercase());

	Some(value)
}

fn matches(title: &str, display: &str, key: &str, query: &str) -> bool {
	let search = format!("{title} {display} {key}").to_lowercase().replace("mod+", "cmd+");

	query.split_whitespace().all(|word| search.contains(word))
}

fn shortcut_row(title: &'static str, control: impl IntoElement) -> View {
	prelude::view()
		.min_h(|| prelude::px(super::control_size(32.)))
		.px(prelude::px(6.))
		.flex_row()
		.items_center()
		.gap(prelude::px(8.))
		.child(settings::body(title).flex_1().min_w_0())
		.child(control)
}

fn recorder(default: &'static str, title: &'static str) -> View {
	let candidate = prelude::signal_with(None::<Bindings>, SignalEquals::Never);
	let message =
		prelude::signal("Press a shortcut. Press Enter to save or Escape to cancel.".to_owned());
	let capture = prelude::element_ref();

	prelude::spawn(async move {
		prelude::next_frame().await;

		capture.focus();
	});

	let record = move |value: String| {
		let mut next = prelude::global::<Bindings>().get_untracked();

		match next.assign(default, value.clone()) {
			Ok(()) => {
				message.set(format!("New shortcut ({})", label(&value)));
				candidate.set(Some(next));
			},
			Err(reason) => {
				message.set(reason);
				candidate.set(None);
			},
		}
	};
	let save = move || {
		if let Some(next) = candidate.get_untracked() {
			next.save();

			cancel();
		}
	};

	prelude::view()
		.gap(prelude::px(7.))
		.py(prelude::px(8.))
		.child(settings::body(title))
		.child(
			prelude::view()
				.focusable(true)
				.element_ref(&capture)
				.label(format!("Record shortcut for {title}"))
				.capture_keys(KeyCapture::All)
				.bg(prelude::rgba(super::accent_fill(0x18)))
				.p(prelude::px(8.))
				.rounded(prelude::px(6.))
				.focus_visible(|s| s.bg(prelude::rgba(super::accent_fill(0x30))))
				.on_key_down(move |event: &KeyEvent| match event.key.as_ref() {
					"Escape" => {
						cancel();
					},
					"Enter" => save(),
					_ =>
						if let Some(value) = stroke(event) {
							record(value);
						},
				})
				.child(
					prelude::text(move || message.get())
						.text_color(|| prelude::rgb(super::ink()))
						.text_size(prelude::px(11.5))
						.line_height(prelude::px(18.))
						.font_family(super::font_family),
				),
		)
		.child(
			settings::actions()
				.child(settings::action("Restore default", move || record(default.to_owned())))
				.child(settings::action("Cancel", || {
					cancel();
				}))
				.child(
					settings::action("Save", save)
						.disabled(Prop::bind(move || candidate.with(Option::is_none))),
				),
		)
}

#[cfg(test)]
mod tests {
	use crate::settings::shortcuts::{self, Bindings, COMMANDS, Overrides};

	#[test]
	fn refuses_mac_and_duplicate_bindings_without_changing_the_command() {
		let mut state = Bindings::restore(Overrides::default());

		for (command, _, _) in COMMANDS {
			assert!(shortcuts::validate(command).is_ok());
		}
		for rejected in
			["mod+q", "cmd+w", "mod+c", "mod+k", "n", "cmd+n mod+k", "mod+n", "mod+f", "mod+delete"]
		{
			assert!(state.assign("mod+e", rejected.to_owned()).is_err());
		}

		assert_eq!(state.keys["mod+e"], "mod+e");
	}

	#[test]
	fn composer_shortcuts_support_option_letters_and_remain_distinct() {
		let mut state = Bindings::restore(Overrides::default());

		assert_eq!(super::label(state.keys["alt+r"].as_str()), "⌥R");
		assert_eq!(super::label(state.keys["alt+f"].as_str()), "⌥F");
		assert!(state.assign("alt+r", "alt+f".into()).is_err());

		state.assign("alt+r", "alt+t".into()).unwrap();
		state.assign("alt+f", "mod+shift+f".into()).unwrap();

		let restored = Bindings::restore(state.saved);

		assert_eq!(restored.keys["alt+r"], "alt+t");
		assert_eq!(restored.keys["alt+f"], "mod+shift+f");
	}

	#[test]
	fn reassigned_defaults_round_trip_and_leave_other_preferences_intact() {
		let mut saved = Overrides::default();

		saved.insert("workspace::ToggleSidebar::".into(), vec!["cmd-shift-l".into()]);
		saved.insert("legacy::Unknown::".into(), vec!["ctrl-u".into()]);

		let mut state = Bindings::restore(saved);

		assert_eq!(state.keys["mod+e"], "mod+shift+l");

		state.assign("mod+k", "mod+e".to_owned()).expect("freed binding");
		state.assign("mod+e", "mod+k".to_owned()).expect("second freed binding");

		let restored = Bindings::restore(state.saved);

		assert_eq!(restored.keys["mod+k"], "mod+e");
		assert_eq!(restored.keys["mod+e"], "mod+k");
		assert_eq!(restored.saved["legacy::Unknown::"], ["ctrl-u"]);
	}
}
