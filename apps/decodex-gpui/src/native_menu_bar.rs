//! Rust status item, workspace window and system login-item controls.
#[cfg(all(target_os = "macos", not(test)))]
mod macos {
	use crate::native_menu_bar::{LaunchAtLoginState, NativeMenuBarFailure};
	use objc2_foundation::{NSAppleEventManager, NSProcessInfo, NSString};
	use objc2_service_management::{SMAppService, SMAppServiceStatus};

	pub(super) fn state() -> Result<LaunchAtLoginState, NativeMenuBarFailure> {
		let service = unsafe { SMAppService::mainAppService() };

		Ok(read_state(&service))
	}

	pub(super) fn set_enabled(enabled: bool) -> Result<LaunchAtLoginState, NativeMenuBarFailure> {
		let service = unsafe { SMAppService::mainAppService() };
		let state = read_state(&service);

		if state.is_requested() != enabled {
			unsafe {
				if enabled {
					service.registerAndReturnError()
				} else {
					service.unregisterAndReturnError()
				}
			}
			.map_err(|_| NativeMenuBarFailure::LoginItemFailed)?;

			return Ok(read_state(&service));
		}

		Ok(state)
	}

	pub(super) fn open_settings() -> Result<(), NativeMenuBarFailure> {
		unsafe { SMAppService::openSystemSettingsLoginItems() };

		Ok(())
	}

	pub(super) fn login_launch() -> bool {
		NSAppleEventManager::sharedAppleEventManager().currentAppleEvent().is_some_and(|event| {
			event.attributeDescriptorForKeyword(u32::from_be_bytes(*b"lgit")).is_some()
		})
	}

	pub(super) fn keep_status_item_alive() {
		static ONCE: std::sync::Once = std::sync::Once::new();
		ONCE.call_once(|| {
			let process = NSProcessInfo::processInfo();

			process.setAutomaticTerminationSupportEnabled(false);
			process.disableAutomaticTermination(&NSString::from_str(
				"Decodex owns a persistent menu bar status item.",
			));
			process.disableSuddenTermination();
		});
	}

	fn read_state(service: &SMAppService) -> LaunchAtLoginState {
		match unsafe { service.status() } {
			SMAppServiceStatus::NotRegistered => LaunchAtLoginState::NotRegistered,
			SMAppServiceStatus::Enabled => LaunchAtLoginState::Enabled,
			SMAppServiceStatus::RequiresApproval => LaunchAtLoginState::RequiresApproval,
			SMAppServiceStatus::NotFound => LaunchAtLoginState::NotFound,
			_ => LaunchAtLoginState::OperationFailed,
		}
	}
}

#[cfg(all(target_os = "macos", not(test)))] use std::rc::Rc;

use gpui::App;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
	dead_code,
	reason = "failure variants are selected by the production platform and staged-bundle path"
)]
pub(crate) enum NativeMenuBarFailure {
	NotBundled,
	HostUnavailable,
	LoginItemFailed,
	UnsupportedPlatform,
}
impl NativeMenuBarFailure {
	pub(crate) const fn detail(self) -> &'static str {
		match self {
			Self::NotBundled => "Menu bar requires a packaged Decodex.app.",
			Self::HostUnavailable => "Restart Decodex.",
			Self::LoginItemFailed => "macOS could not change the login item.",
			Self::UnsupportedPlatform => "Menu bar is available on macOS only.",
		}
	}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LaunchAtLoginState {
	Unchecked,
	NotRegistered,
	Enabled,
	RequiresApproval,
	NotFound,
	OperationFailed,
}
impl LaunchAtLoginState {
	pub(crate) const fn is_requested(self) -> bool {
		matches!(self, Self::Enabled | Self::RequiresApproval)
	}
}

pub(crate) struct NativeMenuBarHost {
	#[cfg(all(target_os = "macos", not(test)))]
	controller: Rc<crate::menubar_controller::MenuController>,
	#[cfg(all(target_os = "macos", not(test)))]
	login_launch: bool,
	#[cfg(any(test, not(target_os = "macos")))]
	visible: bool,
	#[cfg(any(test, not(target_os = "macos")))]
	launch_at_login: LaunchAtLoginState,
	#[cfg(any(test, not(target_os = "macos")))]
	launched_as_login_item: bool,
}
impl NativeMenuBarHost {
	pub(crate) fn new() -> Self {
		Self {
			#[cfg(all(target_os = "macos", not(test)))]
			controller: Rc::default(),
			#[cfg(all(target_os = "macos", not(test)))]
			login_launch: macos::login_launch(),
			#[cfg(any(test, not(target_os = "macos")))]
			visible: false,
			#[cfg(any(test, not(target_os = "macos")))]
			launch_at_login: LaunchAtLoginState::NotRegistered,
			#[cfg(any(test, not(target_os = "macos")))]
			launched_as_login_item: false,
		}
	}

	pub(crate) fn apply(
		&mut self,
		enabled: bool,
		_cx: &mut App,
	) -> Result<bool, NativeMenuBarFailure> {
		#[cfg(all(target_os = "macos", not(test)))]
		{
			if enabled {
				macos::keep_status_item_alive();
			}

			self.controller.set_enabled(enabled, _cx)
		}

		#[cfg(test)]
		{
			self.visible = enabled;

			Ok(self.visible)
		}
		#[cfg(all(not(test), not(target_os = "macos")))]
		{
			let _ = enabled;

			Err(NativeMenuBarFailure::UnsupportedPlatform)
		}
	}

	pub(crate) fn launch_at_login_state(
		&mut self,
	) -> Result<LaunchAtLoginState, NativeMenuBarFailure> {
		#[cfg(all(target_os = "macos", not(test)))]
		{
			macos::state()
		}
		#[cfg(test)]
		{
			Ok(self.launch_at_login)
		}
		#[cfg(all(not(test), not(target_os = "macos")))]
		{
			Err(NativeMenuBarFailure::UnsupportedPlatform)
		}
	}

	pub(crate) fn set_launch_at_login(
		&mut self,
		enabled: bool,
	) -> Result<LaunchAtLoginState, NativeMenuBarFailure> {
		#[cfg(all(target_os = "macos", not(test)))]
		{
			macos::set_enabled(enabled)
		}

		#[cfg(test)]
		{
			self.launch_at_login = if enabled {
				LaunchAtLoginState::Enabled
			} else {
				LaunchAtLoginState::NotRegistered
			};

			Ok(self.launch_at_login)
		}
		#[cfg(all(not(test), not(target_os = "macos")))]
		{
			let _ = enabled;

			Err(NativeMenuBarFailure::UnsupportedPlatform)
		}
	}

	pub(crate) fn open_login_items_settings(&mut self) -> Result<(), NativeMenuBarFailure> {
		#[cfg(all(target_os = "macos", not(test)))]
		{
			macos::open_settings()
		}
		#[cfg(test)]
		{
			Ok(())
		}
		#[cfg(all(not(test), not(target_os = "macos")))]
		{
			Err(NativeMenuBarFailure::UnsupportedPlatform)
		}
	}

	pub(crate) fn was_launched_as_login_item(&self) -> bool {
		#[cfg(all(target_os = "macos", not(test)))]
		{
			self.login_launch
		}
		#[cfg(any(test, not(target_os = "macos")))]
		{
			self.launched_as_login_item
		}
	}
}
#[cfg(test)]
mod tests {
	use crate::native_menu_bar::{LaunchAtLoginState, NativeMenuBarHost};

	#[gpui::test]
	fn simulated_bridge_applies_visibility_idempotently(cx: &mut gpui::TestAppContext) {
		let mut bridge = NativeMenuBarHost::new();

		assert_eq!(cx.update(|cx| bridge.apply(true, cx)), Ok(true));
		assert_eq!(cx.update(|cx| bridge.apply(true, cx)), Ok(true));
		assert_eq!(cx.update(|cx| bridge.apply(false, cx)), Ok(false));
	}

	#[gpui::test]
	fn simulated_bridge_keeps_login_item_state_separate_from_menu_visibility(
		cx: &mut gpui::TestAppContext,
	) {
		let mut bridge = NativeMenuBarHost::new();

		assert_eq!(bridge.launch_at_login_state(), Ok(LaunchAtLoginState::NotRegistered));
		assert_eq!(bridge.set_launch_at_login(true), Ok(LaunchAtLoginState::Enabled));
		assert_eq!(cx.update(|cx| bridge.apply(false, cx)), Ok(false));
		assert_eq!(bridge.launch_at_login_state(), Ok(LaunchAtLoginState::Enabled));
		assert!(!bridge.was_launched_as_login_item());
		assert!(LaunchAtLoginState::RequiresApproval.is_requested());
		assert!(!LaunchAtLoginState::NotFound.is_requested());
	}
}
