//! Focus-scoped recording for the native macOS menu. A changed binding updates the menu
//! immediately.
use std::collections::BTreeMap;

use super::{action, actions, body, choice_button, divided, group, preference, row};
use nsh_core::{
	desktop::Shortcut,
	keymap::Keystroke,
	platform::Os,
	prelude::{
		Accessible, Element, Interactive, IntoElement, KeyCapture, KeyEvent, ParentElement, Prop,
		SignalEquals, Styled, View, cleanup, dynamic, element_ref, global, next_frame, px, rgb,
		rgba, signal, signal_with, spawn, text, view,
	},
};

const STORAGE: &str = "DecodexKeyboardShortcuts";
const COMMANDS: [(&str, &str, &str); 13] = [
	("mod+,", "ActivateSettings", "Open Settings"),
	("mod+n", "NewChat", "New chat"),
	("mod+alt+s", "OpenSideChat", "New temporary side chat"),
	("mod+k", "OpenGlobalCommands", "Search and commands"),
	("mod+f", "FindInConversation", "Find in conversation"),
	("mod+g", "FindNext", "Find next"),
	("mod+shift+g", "FindPrevious", "Find previous"),
	("mod+e", "ToggleSidebar", "Toggle sidebar"),
	("mod+j", "ToggleGraph", "Toggle Dock"),
	("mod+b", "ToggleInspector", "Toggle collaboration"),
	("mod+[", "GoBack", "Back"),
	("mod+]", "GoForward", "Forward"),
	("mod+1", "ActivateAgent", "Open chat"),
];

#[derive(Clone, Default)]
struct Recording(Option<&'static str>);

pub(super) fn cancel() -> bool {
	let active = global::<Recording>();
	if active.get_untracked().0.is_none() {
		return false;
	}
	active.set(Recording(None));
	true
}

type Overrides = BTreeMap<String, Vec<String>>;

fn validate(text: &str) -> Result<Shortcut, &'static str> {
	let key =
		Shortcut::parse(text, true).map_err(|_| "Choose a letter, number or punctuation key.")?;
	let stroke = Keystroke::parse(text, Os::MacOs).map_err(|_| "Choose another shortcut.")?;
	if stroke.reserved(Os::MacOs).is_some()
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
		]
		.iter()
		.any(|s| Shortcut::parse(s, true) == Ok(key))
	{
		return Err("This shortcut belongs to macOS or text editing.");
	}
	if !(key.meta || key.ctrl)
		|| !matches!(key.key, nsh_core::desktop::Key::Char(_) | nsh_core::desktop::Key::F(_))
	{
		return Err("Hold Command or Control with a letter, number or punctuation key.");
	}
	Ok(key)
}

#[derive(Clone)]
struct Bindings {
	saved: Overrides,
	keys: BTreeMap<&'static str, String>,
}
impl Default for Bindings {
	fn default() -> Self {
		Self::restore(
			preference(STORAGE, None)
				.and_then(|s| serde_json::from_str(&s).ok())
				.unwrap_or_default(),
		)
	}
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
		preference(STORAGE, Some(&json));
		global::<Self>().set(self);
	}
}

pub(crate) fn shortcut(default: &'static str) -> String {
	global::<Bindings>()
		.with(|v| v.keys.get(default).cloned().unwrap_or_else(|| default.to_owned()))
}
fn label(key: &str) -> String {
	Shortcut::parse(key, true).map(|s| s.label_for(Os::MacOs)).unwrap_or_default()
}
pub(crate) fn shortcut_label(default: &'static str) -> String {
	label(&shortcut(default))
}

fn stroke(event: &KeyEvent) -> Option<String> {
	if event.repeat
		|| event.is_composing
		|| matches!(event.key.as_ref(), "Meta" | "Control" | "Shift" | "Alt" | "CapsLock")
	{
		return None;
	}
	let key = match event.code.as_ref() {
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

pub(super) fn panel() -> View {
	let expanded = signal(false);
	let recording = global::<Recording>();
	cleanup(|| {
		cancel();
	});
	group(
		"Keyboard shortcuts",
		view().child(dynamic(move || {
			let open = expanded.get();
			let header = row(
				"Menu commands",
				"Choose a shortcut to record a replacement.",
				action(if open { "Hide" } else { "Show" }, move || {
					cancel();
					expanded.set(!open);
				}),
			);
			let mut panel = view().child(header);
			if !open {
				return panel;
			}
			let active = recording.get().0;
			let mut rows = Vec::new();
			for (default, _, title) in COMMANDS {
				if active == Some(default) {
					rows.push(recorder(default, title).into_element());
					continue;
				}
				let current = shortcut(default);
				let change = choice_button(
					label(&current),
					format!("Record shortcut for {title}"),
					false,
					move || recording.set(Recording(Some(default))),
				);
				rows.push(row(title, "", change).into_element());
			}
			panel = panel.child(divided(rows));
			panel
		})),
	)
}

fn recorder(default: &'static str, title: &'static str) -> View {
	let candidate = signal_with(None::<Bindings>, SignalEquals::Never);
	let message = signal("Press a shortcut. Press Enter to save or Escape to cancel.".to_owned());
	let capture = element_ref();
	spawn(async move {
		next_frame().await;
		capture.focus();
	});
	let record = move |value: String| {
		let mut next = global::<Bindings>().get_untracked();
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
	view()
		.gap(px(7.))
		.py(px(8.))
		.child(body(title))
		.child(
			view()
				.focusable(true)
				.element_ref(&capture)
				.label(format!("Record shortcut for {title}"))
				.capture_keys(KeyCapture::All)
				.bg(rgba(super::accent_fill(0x18)))
				.p(px(8.))
				.rounded(px(6.))
				.focus_visible(|s| s.bg(rgba(super::accent_fill(0x30))))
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
					text(move || message.get()).text_color(rgb(super::ink())).text_size(px(12.5)),
				),
		)
		.child(
			actions()
				.child(action("Restore default", move || record(default.to_owned())))
				.child(action("Cancel", || {
					cancel();
				}))
				.child(
					action("Save", save)
						.disabled(Prop::bind(move || candidate.with(Option::is_none))),
				),
		)
}

#[cfg(test)]
mod tests {
	use super::{Bindings, COMMANDS, Overrides, validate};

	#[test]
	fn refuses_mac_and_duplicate_bindings_without_changing_the_command() {
		let mut state = Bindings::restore(Overrides::default());
		for (command, _, _) in COMMANDS {
			assert!(validate(command).is_ok());
		}
		for rejected in ["mod+q", "cmd+w", "mod+c", "mod+k", "n", "cmd+n mod+k"] {
			assert!(state.assign("mod+e", rejected.to_owned()).is_err());
		}
		assert_eq!(state.keys["mod+e"], "mod+e");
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
