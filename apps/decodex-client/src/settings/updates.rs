//! Main-thread bridge to Sparkle in the signed native framework.

#[cfg(all(target_os = "macos", not(test)))]
mod platform {
	use std::ffi::{CStr, CString, c_void};

	type Create = unsafe extern "C" fn() -> *mut c_void;

	type Check = unsafe extern "C" fn(*mut c_void) -> bool;

	type Destroy = unsafe extern "C" fn(*mut c_void);

	pub(super) struct Bridge {
		_image: *mut c_void,
		host: *mut c_void,
		check: Check,
		destroy: Destroy,
	}
	impl Bridge {
		pub(super) fn load() -> Result<Self, String> {
			let path = super::bundled_library().ok_or("App installation requires Decodex.app.")?;
			let path =
				CString::new(path.as_os_str().as_encoded_bytes()).map_err(|e| e.to_string())?;
			// SAFETY: the library belongs to the running signed app. It remains loaded.
			let image = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };

			if image.is_null() {
				return Err("Updater unavailable.".into());
			}

			// SAFETY: the checked non-null symbols have these exact C ABIs in UpdateHost.swift.
			let (create, check, destroy): (Create, Check, Destroy) = unsafe {
				(
					std::mem::transmute::<*mut c_void, Create>(symbol(
						image,
						c"decodex_update_create",
					)?),
					std::mem::transmute::<*mut c_void, Check>(symbol(
						image,
						c"decodex_update_check",
					)?),
					std::mem::transmute::<*mut c_void, Destroy>(symbol(
						image,
						c"decodex_update_destroy",
					)?),
				)
			};
			// SAFETY: creation occurs on the AppKit main thread.
			let host = unsafe { create() };

			if host.is_null() {
				return Err(
					"This build cannot update the app. You can still update Codex in Components."
						.into(),
				);
			}

			Ok(Self { _image: image, host, check, destroy })
		}

		pub(super) fn check(&mut self) -> Result<(), String> {
			// SAFETY: host is retained and calls stay on the main thread.
			if unsafe { (self.check)(self.host) } {
				Ok(())
			} else {
				Err("Update check in progress.".into())
			}
		}
	}

	impl Drop for Bridge {
		fn drop(&mut self) {
			// SAFETY: exactly one main-thread owner releases the retained Swift object.
			unsafe { (self.destroy)(self.host) };
		}
	}

	unsafe fn symbol(image: *mut c_void, name: &CStr) -> Result<*mut c_void, String> {
		// SAFETY: image is a retained dlopen handle; the symbol name is nul-terminated.
		let address = unsafe { libc::dlsym(image, name.as_ptr()) };

		if address.is_null() { Err("Updater version incompatible.".into()) } else { Ok(address) }
	}
}

#[cfg(not(test))] use std::cell::RefCell;
use std::{env, path::PathBuf};

use nsh_core::prelude;

pub(super) fn bundled_library() -> Option<PathBuf> {
	let executable = env::current_exe().ok()?;
	let macos = executable.parent().filter(|dir| dir.ends_with("Contents/MacOS"))?;

	Some(macos.parent()?.join("Frameworks/libDecodexMenuBar.dylib"))
}

pub(super) fn start() {
	if !super::isolated() && bundled_library().is_some() {
		drop(prelude::run_on_main_thread(|| updater(false)));
	}
}

pub(super) async fn check() -> Result<(), String> {
	prelude::run_on_main_thread(|| updater(true)).await.map_err(|e| e.to_string())?
}

#[cfg(not(test))]
fn updater(check: bool) -> Result<(), String> {
	thread_local! {
		static UPDATER: RefCell<Option<platform::Bridge>> = const { RefCell::new(None) };
	}

	UPDATER.with_borrow_mut(|slot| {
		if slot.is_none() {
			*slot = Some(platform::Bridge::load()?);
		}
		if check {
			slot.as_mut().ok_or("The updater is unavailable.")?.check()?;
		}

		Ok(())
	})
}

#[cfg(test)]
fn updater(_: bool) -> Result<(), String> {
	Err("This build cannot check for updates.".into())
}
