//! Local macOS controls and NSH rendering preferences.
use nsh_base::SliderValue;
use nsh_core::prelude::{
	Appearance, FluentBuilder, Interactive, IntoElement, ParentElement, Signal, Styled, View,
	computed, dynamic, global, px, rgb, rgba, run_on_main_thread, set_color_scheme, signal, view,
};
use objc2_service_management::{SMAppService, SMAppServiceStatus};

use super::{
	ClearGlass, Client, FROST_KEYS, GLASS, HiddenMenuBar, Material, Materials, Request, SURFACES,
	SoftFrost, WindowTint, action, actions, body, card, column, divided, group, menu_bar_visible,
	muted, preference, row, segmented, toggle, updates, worker,
};

pub(super) fn panel(client: Client) -> View {
	let power = Request::new();
	let check = Request::new();
	let isolated = super::isolated();
	if !isolated {
		read_sleep(power, None);
	}
	let reading_power = super::delayed_progress(computed(move || power.active()));
	column()
		.child(startup(isolated))
		.child(group(
			"Notifications",
			dynamic(|| {
				use crate::islands::status;
				divided(vec![
					toggle(
						"Quiet mode",
						status::QUIET_HINT,
						status::quiet(),
						true,
						status::set_quiet,
					)
					.into_element(),
					toggle(
						"Show notification count",
						"",
						status::show_count(),
						true,
						status::set_show_count,
					)
					.into_element(),
					toggle(
						"Agent questions",
						"Show new questions that let an agent keep working while you reply.",
						status::show_questions(),
						true,
						status::set_show_questions,
					)
					.into_element(),
				])
			}),
		))
		.child(group("Audio", crate::composer::voice::preferences(client)))
		.child(group(
			"Background",
			dynamic(move || {
				divided(vec![
					super::recaps::control().into_element(),
					power_item(power, isolated, reading_power).into_element(),
				])
			}),
		))
		.child(group(
			"Updates",
			dynamic(move || {
				view()
					.child(row(
						"Decodex",
						format!("Version {}", env!("CARGO_PKG_VERSION")),
						action("Check for updates", move || {
							check.run("Checking for updates…", updates::check())
						})
						.disabled(check.active() || isolated),
					))
					.child(check.feedback())
			}),
		))
}

// Reserve the switch target while macOS reads the setting. An unknown value must
// never look or sound like a confirmed "off", even during a short check.
fn system_switch<T>(
	title: &'static str,
	value: Option<bool>,
	request: Request<T>,
	progress: Signal<bool>,
	set: impl Fn(bool) + 'static,
) -> View {
	let mut slot = view().w(px(34.)).h(px(24.)).items_center().justify_center();
	if let Some(message) = request.busy.get()
		&& progress.get()
	{
		slot = slot.child(crate::motion::loading(message, muted()));
	} else if let Some(on) = value {
		slot = slot.child(super::switch(title, on, !request.active(), set));
	}
	slot
}

fn power_item(power: Request<bool>, isolated: bool, progress: Signal<bool>) -> View {
	let title = "Prevent system sleep";
	let detail = if isolated {
		"System power settings are unavailable in an isolated profile."
	} else {
		"Changes your Mac’s sleep setting on battery and external power, even after Decodex quits."
	};
	view()
		.child(row(
			title,
			detail,
			system_switch(title, power.data.get(), power, progress, move |on| {
				read_sleep(power, Some(on))
			}),
		))
		.children(power.error.get().map(|message| {
			notice(message, true).child(action("Retry", move || read_sleep(power, None)))
		}))
}

fn notice(message: impl Into<String>, error: bool) -> View {
	let (symbol, color, fill) = if error {
		("bell-error", 0xee9799, 0xee97990c)
	} else {
		("account-warning-amber", 0xe0bc88, 0xe0bc880c)
	};
	actions()
		.w_full()
		.gap(px(10.))
		.min_h(px(36.))
		.content_center()
		.mb(px(8.))
		.px(px(8.))
		.py(px(6.))
		.rounded(px(4.))
		.bg(rgba(fill))
		.child(crate::icon(symbol, 13., color))
		.child(view().flex_1().min_w(px(110.)).child(body(message).text_color(|| rgb(muted()))))
}

fn startup(isolated: bool) -> View {
	let login = Request::new();
	let description = if isolated {
		"Login items are unavailable in an isolated profile."
	} else if updates::bundled_library().is_none() {
		"Open the installed Decodex app to change its login item."
	} else {
		read_login(login, None);
		""
	};
	let progress = super::delayed_progress(computed(move || login.active()));
	group(
		"Startup",
		dynamic(move || {
			divided(vec![
				login_item(login, description, progress).into_element(),
				toggle("Show in menu bar", "", menu_bar_visible(), true, |on| {
					preference("DecodexMenuBarVisible", Some(if on { "shown" } else { "hidden" }));
					global::<HiddenMenuBar>().set(HiddenMenuBar(!on));
				})
				.into_element(),
			])
		}),
	)
}

fn login_item(login: Request<Login>, description: &str, progress: Signal<bool>) -> View {
	let title = "Launch at login";
	let current = login.data.get();
	let open = || {
		action("Open Login Items", || {
			drop(run_on_main_thread(|| unsafe { SMAppService::openSystemSettingsLoginItems() }));
		})
	};
	if current == Some(Login::Missing) && !login.active() && login.error.get().is_none() {
		return row(title, "", actions().child(super::note("Login item not found")).child(open()));
	}
	let on = current.filter(|value| *value != Login::Missing).map(|value| value != Login::Off);
	view()
		.child(row(
			title,
			description,
			system_switch(title, on, login, progress, move |on| read_login(login, Some(on))),
		))
		.children(login.error.get().map(|message| {
			notice(message, true).child(action("Retry", move || read_login(login, None)))
		}))
		.when(current == Some(Login::Approval) && login.error.get().is_none(), |v| {
			v.child(
				notice("Allow in System Settings > General > Login Items.", false)
					.child(open())
					.child(
						action("Check again", move || read_login(login, None))
							.disabled(login.active()),
					),
			)
		})
}

#[derive(Clone, Copy, PartialEq)]
enum Login {
	Off,
	On,
	Missing,
	Approval,
}

fn read_login(request: Request<Login>, desired: Option<bool>) {
	let status = if desired.is_some() { "Updating login item" } else { "Checking login item" };
	request.run(status, async move {
		run_on_main_thread(move || {
			// SAFETY: use the main app's service and read back its status on the AppKit thread.
			let service = unsafe { SMAppService::mainAppService() };
			if let Some(enable) = desired {
				unsafe {
					if enable {
						service.registerAndReturnError()
					} else {
						service.unregisterAndReturnError()
					}
				}
				.map_err(
					|_| "macOS could not change the login item. Check Login Items in System Settings.",
				)?;
			}
			match unsafe { service.status() } {
				SMAppServiceStatus::Enabled => Ok(Login::On),
				SMAppServiceStatus::NotRegistered => Ok(Login::Off),
				SMAppServiceStatus::RequiresApproval => Ok(Login::Approval),
				SMAppServiceStatus::NotFound => Ok(Login::Missing),
				_ => Err("macOS could not find the Decodex login item.".to_owned()),
			}
		})
		.await
		.map_err(|e| e.to_string())?
	});
}

fn read_sleep(request: Request<bool>, desired: Option<bool>) {
	let status =
		if desired.is_some() { "Updating sleep setting" } else { "Checking sleep setting" };
	request.run(status, worker(move || desired.map_or_else(read, set)));
}

fn scheme() -> Appearance {
	match preference("appearance", None).as_deref() {
		Some("dark") => Appearance::Dark,
		Some("light") => Appearance::Light,
		_ => Appearance::System,
	}
}

pub(super) fn apply_appearance() {
	set_color_scheme(scheme());
}

pub(super) fn appearance() -> View {
	let current = signal(scheme());
	column()
		.child(card(dynamic(move || {
			row(
				"Color scheme",
				"System follows your Mac’s appearance.",
				segmented(
					"Color scheme",
					&[
						(Appearance::System, "System"),
						(Appearance::Light, "Light"),
						(Appearance::Dark, "Dark"),
					],
					current.get(),
					None,
					move |value, label| {
						preference("appearance", Some(&label.to_ascii_lowercase()));
						current.set(value);
						set_color_scheme(value);
					},
				),
			)
		})))
		.child(super::appearance::fonts())
		.child(super::appearance::themes())
		.child(group("Materials", dynamic(materials)))
		.child(super::appearance::panels())
		.child(super::cursor::controls())
		.child(group("Motion", dynamic(super::appearance::motion)))
		.child(group(
			"Advanced rendering",
			dynamic(|| {
				toggle(
					"Show frame rate and GPU usage",
					"",
					crate::islands::debug_enabled(),
					true,
					crate::islands::set_debug,
				)
			}),
		))
}

fn parse_sleep_disabled(text: &str) -> Result<bool, String> {
	text.lines()
		.find_map(|line| {
			let mut words = line.split_whitespace();

			(words.next() == Some("SleepDisabled")).then(|| match words.next() {
				Some("0") => Ok(false),
				Some("1") => Ok(true),
				_ => Err("Unknown macOS sleep setting.".into()),
			})
		})
		.unwrap_or_else(|| Err("Could not read macOS sleep setting.".into()))
}

#[cfg(target_os = "macos")]
fn read() -> Result<bool, String> {
	let result = std::process::Command::new("/usr/bin/pmset")
		.arg("-g")
		.output()
		.map_err(|_| "macOS power service unavailable.".to_string())?;

	if !result.status.success() {
		return Err("macOS power service unavailable.".into());
	}

	parse_sleep_disabled(&String::from_utf8_lossy(&result.stdout))
}

#[cfg(not(target_os = "macos"))]
fn read() -> Result<bool, String> {
	Err("Sleep control is available on macOS.".into())
}

#[cfg(target_os = "macos")]
fn set(enabled: bool) -> Result<bool, String> {
	let value = if enabled { "1" } else { "0" };
	// Use an existing authorization when available; never request a password in our UI.
	let direct = std::process::Command::new("/usr/bin/sudo")
		.args(["-n", "/usr/bin/pmset", "-a", "disablesleep", value])
		.output();

	if !direct.as_ref().is_ok_and(|result| result.status.success()) {
		let script = format!(
			"do shell script \"/usr/bin/pmset -a disablesleep {value}\" with administrator privileges"
		);
		let result = std::process::Command::new("/usr/bin/osascript")
			.args(["-e", &script])
			.output()
			.map_err(|_| "Could not request administrator approval.".to_string())?;

		if !result.status.success() {
			if String::from_utf8_lossy(&result.stderr).contains("(-128)") {
				return read();
			}

			return Err("Sleep setting unchanged. Administrator approval required.".into());
		}
	}

	let actual = read()?;

	if actual != enabled {
		return Err("Could not confirm the macOS sleep setting.".into());
	}

	Ok(actual)
}

#[cfg(not(target_os = "macos"))]
fn set(_: bool) -> Result<bool, String> {
	read()
}

fn materials() -> View {
	let values = global::<Materials>();
	let mut rows = Vec::new();
	let options = [
		(Material::Thin, "Thin"),
		(Material::ClassicGlass, "Classic Glass"),
		(Material::LiquidGlass, "Liquid Glass"),
	];
	let menu = [options[0], options[2]];
	for (index, (label, key)) in SURFACES.into_iter().enumerate() {
		let (description, style) = match index {
			0 => ("", Some(0)),
			1 => ("", None),
			2 => ("Applies to dialogs, panels, menus, and previews.", Some(1)),
			_ => ("", Some(2)),
		};
		let choices = if key == super::MENU_MATERIAL { &menu[..] } else { &options[..] };
		let selected = values.get().0[index];
		rows.push(
			row(
				label,
				description,
				segmented(label, choices, selected, None, move |kind, _| {
					preference(key, Some(kind.saved()));
					values.update(|v| v.0[index] = kind);
				}),
			)
			.into_element(),
		);

		if show_style(style, selected) {
			rows.push(glass_style(index, style, selected).into_element());
		}
		if index == 0 && selected == Material::LiquidGlass {
			rows.push(window_tint().into_element());
		}
	}
	divided(rows)
}

fn window_tint() -> View {
	let tint = global::<WindowTint>();
	let value = |v: &SliderValue| WindowTint(v.end().round().clamp(0., 100.) as u8);

	row(
		"Window tint",
		"",
		view()
			.w(px(268.))
			.max_w_full()
			.h(px(28.))
			.flex_row()
			.items_center()
			.gap(px(12.))
			.child(
				view().flex_1().min_w_0().child(
					super::slider()
						.accessibility_label("Window tint")
						.value(move || SliderValue::Single(f64::from(tint.get().0)))
						.on_change(move |next: &SliderValue| tint.set(value(next)))
						.on_change_end(move |next: &SliderValue| value(next).save()),
				),
			)
			.child(
				view()
					.w(px(super::control_size(36.)))
					.items_end()
					.tooltip(crate::overlay::hint("At 0%, only the glass is visible."))
					.child(
						nsh_core::prelude::text(move || format!("{}%", tint.get().0))
							.font_family(super::font_family)
							.text_size(px(11.5))
							.line_height(px(18.))
							.text_color(|| rgb(super::ink())),
					),
			),
	)
}

// Thin has no variant. The input bar uses regular Liquid Glass.
fn show_style(scope: Option<usize>, material: Material) -> bool {
	material == Material::ClassicGlass || (scope.is_some() && material == Material::LiquidGlass)
}

fn glass_style(surface: usize, scope: Option<usize>, material: Material) -> View {
	let label = scope.map_or("Input bar style", |i| GLASS[i].0);
	let frost = material == Material::ClassicGlass && surface < FROST_KEYS.len();
	let (options, key, current) = if frost {
		(
			[(true, "Soft"), (false, "Frosted")],
			FROST_KEYS[surface],
			global::<SoftFrost>().get().0[surface],
		)
	} else {
		let index = scope.expect("Liquid Glass style");
		(
			[(false, "Regular"), (true, "Clear")],
			GLASS[index].1,
			global::<ClearGlass>().get().0[index],
		)
	};
	row(
		label,
		"",
		segmented(label, &options, current, Some(64.), move |value, _| {
			if !super::isolated() {
				objc2_foundation::NSUserDefaults::standardUserDefaults()
					.setBool_forKey(value, &objc2_foundation::NSString::from_str(key));
			}
			if frost {
				global::<SoftFrost>().update(|v| v.0[surface] = value);
			} else if let Some(index) = scope {
				global::<ClearGlass>().update(|v| v.0[index] = value);
			}
		}),
	)
}

#[cfg(test)]
mod tests {
	use super::{parse_sleep_disabled, show_style};
	use crate::settings::Material;

	#[test]
	fn reading_system_settings_reserves_the_controls_without_reporting_false_values() {
		use nsh_core::{ApproxTextEngine, Core, MountBatch, MountItem, element::Root, prelude::*};

		#[component]
		fn Checks() -> impl IntoElement {
			let login = super::Request::new();
			let power = super::Request::new();
			login.busy.set(Some("Checking login item"));
			power.busy.set(Some("Checking sleep setting"));
			let slow = signal(false);
			view()
				.child(dynamic(move || super::login_item(login, "", slow)))
				.child(dynamic(move || super::power_item(power, false, slow)))
				.child(view().size(px(20.)).label("Delay").on_press(move || slow.set(true)))
				.child(view().size(px(20.)).label("Finish").on_press(move || {
					login.data.set(Some(super::Login::On));
					login.busy.set(None);
					power.data.set(Some(true));
					power.busy.set(None);
				}))
		}
		let mut core = Core::new(ApproxTextEngine, size(px(600.), px(300.)));
		core.mount_root(&Root::of::<Checks>());
		let first = core.commit().unwrap();
		let find = |batch: &MountBatch, label: &str| {
			batch.items.iter().find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some(label) =>
					Some(*id),
				_ => None,
			})
		};
		let delay = find(&first, "Delay").unwrap();
		let end = find(&first, "Finish").unwrap();
		let bottom = core.measure(end).unwrap().page.y;
		assert!(find(&first, "Launch at login").is_none());
		assert!(find(&first, "Prevent system sleep").is_none());
		assert!(find(&first, "Checking login item").is_none());
		assert!(core.component_event(delay, EventKind::Press, &EventPayload::None));
		let waiting = core.commit().unwrap();
		assert!(find(&waiting, "Checking login item").is_some());
		assert!(find(&waiting, "Checking sleep setting").is_some());
		assert_eq!(core.measure(end).unwrap().page.y, bottom);
		assert!(core.component_event(end, EventKind::Press, &EventPayload::None));
		let ready = core.commit().unwrap();
		assert!(find(&ready, "Launch at login").is_some());
		assert!(find(&ready, "Prevent system sleep").is_some());
		assert_eq!(core.measure(end).unwrap().page.y, bottom);
	}

	#[test]
	fn only_materials_with_a_choice_get_a_style_row() {
		assert!(show_style(None, Material::ClassicGlass));
		assert!(!show_style(None, Material::LiquidGlass));

		for scope in [None, Some(0), Some(1), Some(2)] {
			assert!(!show_style(scope, Material::Thin));
			assert_eq!(show_style(scope, Material::LiquidGlass), scope.is_some());
		}
	}

	#[test]
	fn reads_only_the_global_sleep_policy() {
		assert_eq!(
			parse_sleep_disabled("System-wide power settings:\n SleepDisabled\t1\n sleep 0"),
			Ok(true)
		);
		assert_eq!(parse_sleep_disabled("SleepDisabled 0\n sleep 1"), Ok(false));
		assert!(parse_sleep_disabled("sleep 0 (prevented by ChatGPT)").is_err());
		assert!(parse_sleep_disabled("SleepDisabled unknown").is_err());
	}
}
