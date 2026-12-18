//! Shared access to the packaged native style and media library.
use std::{
	env,
	ffi::{CStr, CString, c_void},
	fs, mem,
	os::unix::ffi::OsStrExt as _,
	path::{Path, PathBuf},
	sync::OnceLock,
};

use libc::{RTLD_LOCAL, RTLD_NOW};

pub(crate) fn material_available() -> bool {
	static AVAILABLE: OnceLock<bool> = OnceLock::new();

	*AVAILABLE.get_or_init(|| register_material().is_some())
}

pub(crate) fn bundled_library_path(executable: &Path) -> Option<PathBuf> {
	let macos = executable.parent()?;

	if macos.file_name().and_then(|name| name.to_str()) != Some("MacOS") {
		return None;
	}

	let contents = macos.parent()?;

	if contents.file_name().and_then(|name| name.to_str()) != Some("Contents") {
		return None;
	}

	Some(contents.join("Frameworks/libDecodexMenuBar.dylib"))
}

pub(crate) unsafe fn symbol<T>(image: *mut c_void, name: &CStr) -> Option<T>
where
	T: Copy,
{
	// SAFETY: `image` comes from `dlopen`, and `name` is a static nul-terminated symbol name.
	let address = unsafe { libc::dlsym(image, name.as_ptr()) };

	if address.is_null() || mem::size_of::<T>() != mem::size_of::<*mut c_void>() {
		return None;
	}

	// SAFETY: the caller selects the exact exported C function type after the size check.
	Some(unsafe { mem::transmute_copy(&address) })
}

fn register_material() -> Option<()> {
	let path = bundled_library_path(&env::current_exe().ok()?)?;

	if !fs::symlink_metadata(&path).ok()?.file_type().is_file() {
		return None;
	}

	let path = CString::new(path.as_os_str().as_bytes()).ok()?;

	// Objective-C classes from this image are registered for the process lifetime.
	unsafe {
		let image = libc::dlopen(path.as_ptr(), RTLD_NOW | RTLD_LOCAL);

		if image.is_null() {
			return None;
		}

		let version: unsafe extern "C" fn() -> u32 =
			symbol(image, c"decodex_native_material_abi_version")?;

		(version() == 2).then_some(())
	}
}
