//! Local macOS controls and NSH rendering preferences.
use nsh_core::prelude::{
	Appearance, FluentBuilder, IntoElement, ParentElement, Styled, View, dynamic, fps_enabled,
	global, px, run_on_main_thread, set_color_scheme, set_fps_enabled, signal, view,
};
use objc2_service_management::{SMAppService, SMAppServiceStatus};

use super::{
	Client, HiddenMenuBar, Request, action, actions, choice_button, column, divided, group,
	menu_bar_visible, preference, row, toggle, updates, worker,
};

pub(super) fn panel(client: Client) -> View {
	let power = Request::new();
	let check = Request::new();
	let isolated = super::isolated();
	if !isolated {
		read_sleep(power, None);
	}
	column()
		.child(startup(isolated))
		.child(super::shortcuts::panel())
		.child(group("Microphone", crate::composer::voice::preferences(client)))
		.when(!isolated, |v| {
			v.child(group(
				"Background",
				dynamic(move || {
					let current = power.data.get();
					view()
						.child(toggle(
							"Prevent system sleep",
							"Changes your Mac’s sleep setting on battery and external power, even after Decodex quits.",
							current.unwrap_or_default(),
							!power.active() && current.is_some(),
							move |on| read_sleep(power, Some(on)),
						))
						.child(power.feedback())
						.when(power.error.get().is_some(), |v| {
							v.child(
								actions()
									.pb(px(8.))
									.child(action("Retry", move || read_sleep(power, None))),
							)
						})
				}),
			))
		})
		.child(group(
			"Notifications",
			dynamic(|| {
				use crate::islands::status;
				divided(vec![
					toggle(
						"Show notification count",
						"",
						status::show_count(),
						true,
						status::set_show_count,
					)
					.into_element(),
					toggle(
						"Notify when a conversation needs input",
						"",
						status::show_questions(),
						true,
						status::set_show_questions,
					)
					.into_element(),
				])
			}),
		))
		.child(group(
			"Diagnostics",
			dynamic(|| {
				toggle(
					"Debug mode",
					"Show the performance gauge in the title bar.",
					crate::islands::debug_enabled(),
					true,
					crate::islands::set_debug,
				)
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

fn startup(isolated: bool) -> View {
	let login = (!isolated && updates::bundled_library().is_some()).then(|| {
		let request = Request::new();
		read_login(request, None);
		request
	});
	group(
		"Startup",
		dynamic(move || {
			let mut rows = Vec::new();
			if let Some(login) = login {
				rows.push(login_item(login).into_element());
			}
			rows.push(
				toggle("Show Decodex in the menu bar", "", menu_bar_visible(), true, |on| {
					preference("DecodexMenuBarVisible", Some(if on { "shown" } else { "hidden" }));
					global::<HiddenMenuBar>().set(HiddenMenuBar(!on));
				})
				.into_element(),
			);
			divided(rows)
		}),
	)
}

fn login_item(login: Request<Login>) -> View {
	let current = login.data.get();
	let description = if current == Some(Login::Approval) {
		"Allow Decodex in System Settings to finish setup."
	} else {
		"Open Decodex when you sign in to your Mac."
	};
	view()
		.child(toggle(
			"Launch at login",
			description,
			current.is_some_and(|s| s != Login::Off),
			!login.active() && current.is_some(),
			move |on| read_login(login, Some(on)),
		))
		.child(login.feedback())
		.when(current == Some(Login::Approval), |v| {
			v.child(
				actions()
					.pb(px(8.))
					.child(action("Open Login Items", || {
						drop(run_on_main_thread(|| unsafe {
							SMAppService::openSystemSettingsLoginItems()
						}));
					}))
					.child(action("Check again", move || read_login(login, None))),
			)
		})
}

#[derive(Clone, Copy, PartialEq)]
enum Login {
	Off,
	On,
	Approval,
}

fn read_login(request: Request<Login>, desired: Option<bool>) {
	request.run("Checking Login Items…", async move {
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
				_ => Err("macOS could not find the Decodex login item.".to_owned()),
			}
		})
		.await
		.map_err(|e| e.to_string())?
	});
}

fn read_sleep(request: Request<bool>, desired: Option<bool>) {
	request.run("Checking the sleep setting…", worker(move || desired.map_or_else(read, set)));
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
	set_fps_enabled(preference("DecodexFrameRate", None).as_deref() == Some("shown"));
}

pub(super) fn appearance() -> View {
	let current = signal(scheme());
	column()
		.child(group(
			"Display",
			dynamic(move || {
				divided(vec![
					row(
						"Color scheme",
						"System follows your Mac’s appearance.",
						actions().children(
							[
								(Appearance::System, "System"),
								(Appearance::Light, "Light"),
								(Appearance::Dark, "Dark"),
							]
							.map(|(value, label)| {
								choice_button(
									label,
									format!("Color scheme ({label})"),
									current.get() == value,
									move || {
										preference("appearance", Some(&label.to_ascii_lowercase()));
										current.set(value);
										set_color_scheme(value);
									},
								)
							}),
						),
					)
					.into_element(),
					super::appearance::motion().into_element(),
				])
			}),
		))
		.child(super::appearance::themes())
		.child(super::appearance::fonts())
		.child(super::cursor::controls())
		.child(super::appearance::panels())
		.child(group("Materials", dynamic(materials)))
		.child(group(
			"Rendering",
			dynamic(|| {
				toggle("Show frame rate", "", fps_enabled(), true, |enabled| {
					preference("DecodexFrameRate", Some(if enabled { "shown" } else { "hidden" }));
					set_fps_enabled(enabled);
				})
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
	use super::{ClearGlass, GLASS, MENU_MATERIAL, Material, Materials, SURFACES};
	let values = global::<Materials>();
	let mut rows = Vec::new();
	for (index, (label, key)) in SURFACES.into_iter().enumerate() {
		rows.push(
			row(
				label,
				"",
				actions().children(
					[
						(Material::Thin, "Thin"),
						(Material::LiquidGlass, "Liquid Glass"),
						(Material::ClassicGlass, "Classic Glass"),
					]
					.into_iter()
					.filter(|(kind, _)| key != MENU_MATERIAL || *kind != Material::ClassicGlass)
					.map(|(kind, name)| {
						choice_button(
							name,
							format!("{label} ({name})"),
							values.get().0[index] == kind,
							move || {
								preference(key, Some(kind.saved()));
								values.update(|v| v.0[index] = kind);
							},
						)
					}),
				),
			)
			.into_element(),
		);
	}
	let styles = global::<ClearGlass>();
	for (index, (label, key)) in GLASS.into_iter().enumerate() {
		rows.push(
			toggle(
				label,
				"Show more of the background through Liquid Glass.",
				styles.get().0[index],
				true,
				move |clear| {
					if !super::isolated() {
						objc2_foundation::NSUserDefaults::standardUserDefaults()
							.setBool_forKey(clear, &objc2_foundation::NSString::from_str(key));
					}
					styles.update(|v| v.0[index] = clear);
				},
			)
			.into_element(),
		);
	}
	divided(rows)
}

#[cfg(test)]
mod tests {
	use super::parse_sleep_disabled;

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
