//! Cached host-local presentation preferences.
use std::sync::atomic::{AtomicU8, Ordering};

const MICROPHONE_INPUT_KEY: &str = "DecodexMicrophoneInput";

struct MicrophoneInput(String);

impl gpui::Global for MicrophoneInput {}

pub(crate) fn microphone_input(cx: &mut gpui::App) -> &str {
	if !cx.has_global::<MicrophoneInput>() {
		let input = string(MICROPHONE_INPUT_KEY, None).unwrap_or_default();

		cx.set_global(MicrophoneInput(input));
	}

	&cx.global::<MicrophoneInput>().0
}

pub(crate) fn select_microphone_input(input: &str, cx: &mut gpui::App) {
	string(MICROPHONE_INPUT_KEY, Some(input));

	cx.set_global(MicrophoneInput(input.to_owned()));
}

pub(crate) fn automatic_prompt_suggestions(value: Option<bool>) -> bool {
	static CACHE: AtomicU8 = AtomicU8::new(u8::MAX);

	boolean("DecodexAutomaticPromptSuggestions", &CACHE, value, true)
}

#[cfg(all(target_os = "macos", not(test)))]
use objc2::{
	rc::Retained,
	runtime::{AnyClass, AnyObject},
};

pub(crate) fn boolean(key: &str, cache: &AtomicU8, value: Option<bool>, default: bool) -> bool {
	if let Some(value) = value {
		let _ = stored_boolean(key, Some(value));

		cache.store(u8::from(value), Ordering::Relaxed);

		return value;
	}

	let cached = cache.load(Ordering::Relaxed);

	if cached != u8::MAX {
		return cached != 0;
	}

	let value = stored_boolean(key, None).unwrap_or(default);

	cache.store(u8::from(value), Ordering::Relaxed);

	value
}

pub(crate) fn optional_boolean(key: &str) -> Option<bool> {
	stored_boolean(key, None)
}

// Small host-local presentation receipts, separate from service dispositions.
#[cfg(all(target_os = "macos", not(test)))]
pub(crate) fn string(key: &str, value: Option<&str>) -> Option<String> {
	unsafe {
		let defaults: Retained<AnyObject> = objc2::msg_send![
			AnyClass::get(c"NSUserDefaults").expect("Foundation"),
			standardUserDefaults
		];
		let key = objc2_foundation::NSString::from_str(key);

		if let Some(value) = value {
			let value = objc2_foundation::NSString::from_str(value);
			let _: () = objc2::msg_send![&*defaults, setObject: &*value, forKey: &*key];
		}

		let stored: Option<Retained<objc2_foundation::NSString>> =
			objc2::msg_send![&*defaults, stringForKey: &*key];

		stored.map(|value| value.to_string())
	}
}

#[cfg(not(all(target_os = "macos", not(test))))]
pub(crate) fn string(_: &str, value: Option<&str>) -> Option<String> {
	value.map(str::to_owned)
}

// Host-local presentation settings never change service state.
#[cfg(all(target_os = "macos", not(test)))]
fn stored_boolean(key: &str, value: Option<bool>) -> Option<bool> {
	unsafe {
		let defaults: Retained<AnyObject> = objc2::msg_send![
			AnyClass::get(c"NSUserDefaults").expect("Foundation"),
			standardUserDefaults
		];
		let key = objc2_foundation::NSString::from_str(key);

		if let Some(value) = value {
			let _: () = objc2::msg_send![&*defaults, setBool: value, forKey: &*key];
		}

		let stored: Option<Retained<AnyObject>> = objc2::msg_send![&*defaults, objectForKey: &*key];

		stored.map(|_| objc2::msg_send![&*defaults, boolForKey: &*key])
	}
}

#[cfg(not(all(target_os = "macos", not(test))))]
fn stored_boolean(_: &str, value: Option<bool>) -> Option<bool> {
	value
}

#[cfg(test)]
mod tests {
	#[test]
	fn boolean_defaults_to_enabled_and_retains_an_explicit_disable() {
		let cache = std::sync::atomic::AtomicU8::new(u8::MAX);

		assert!(super::boolean("test-smooth-scroll", &cache, None, true));
		assert!(!super::boolean("test-smooth-scroll", &cache, Some(false), true));
		assert!(!super::boolean("test-smooth-scroll", &cache, None, true));
		assert!(super::boolean("test-smooth-scroll", &cache, Some(true), true));
	}
}
