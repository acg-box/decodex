//! The signed Swift host owns permission and device discovery. NSH runs its
//! calls on the AppKit thread and hands only the selected device to audio I/O.
use std::{
	env,
	ffi::{CStr, CString, c_char, c_void},
	fs, mem,
	os::unix::ffi::OsStrExt as _,
	path::{Path, PathBuf},
	ptr::NonNull,
	sync::{
		Arc, OnceLock,
		atomic::{AtomicBool, Ordering},
	},
	time::Duration,
};

use block2::RcBlock;
use libc::{RTLD_LOCAL, RTLD_NOW};
use nsh_core::prelude::{self};
use objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{NSWorkspace, NSWorkspaceWillSleepNotification};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol, NSOperationQueue};
use serde_json::Value;

const UNAVAILABLE: &str = "Microphone access requires the signed Decodex app.";

pub(super) struct Sleep {
	center: Retained<NSNotificationCenter>,
	token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
	asleep: Arc<AtomicBool>,
}
impl Sleep {
	pub(super) fn observe() -> Self {
		let center = NSWorkspace::sharedWorkspace().notificationCenter();
		let asleep = Arc::new(AtomicBool::new(false));
		let flag = asleep.clone();
		let block = RcBlock::new(move |_: NonNull<NSNotification>| {
			flag.store(true, Ordering::Release);
		});
		// SAFETY: The block captures only an atomic flag and can run on the notifying thread.
		let token = unsafe {
			center.addObserverForName_object_queue_usingBlock(
				Some(NSWorkspaceWillSleepNotification),
				None,
				None,
				&block,
			)
		};

		Self { center, token, asleep }
	}

	pub(super) fn detected(&self) -> bool {
		self.asleep.load(Ordering::Acquire)
	}
}

impl Drop for Sleep {
	fn drop(&mut self) {
		// SAFETY: The token belongs to this notification center.
		unsafe { self.center.removeObserver((*self.token).as_ref()) };
	}
}

struct Api {
	create: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
	command: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool,
	poll: unsafe extern "C" fn(*mut c_void) -> *const c_char,
	destroy: unsafe extern "C" fn(*mut c_void),
}

// NSH carries this opaque token between main-thread tasks. It never calls
// the host from the engine thread, including when a task is cancelled.
struct Host {
	api: &'static Api,
	address: usize,
}
impl Host {
	fn request(request: &Value) -> Result<Self, String> {
		static API: OnceLock<Option<Api>> = OnceLock::new();

		let api = API.get_or_init(load).as_ref().ok_or(UNAVAILABLE)?;
		let mtm = MainThreadMarker::new().ok_or(UNAVAILABLE)?;
		let view = nsh_platform_macos::presenting_view(mtm).ok_or(UNAVAILABLE)?;
		let request = CString::new(request.to_string()).map_err(|_| UNAVAILABLE)?;
		// SAFETY: NSH retains this window's view through the synchronous creation call.
		let pointer = unsafe { (api.create)(Retained::as_ptr(&view).cast_mut().cast()) };

		if pointer.is_null() {
			return Err(UNAVAILABLE.into());
		}

		let host = Self { api, address: pointer as usize };

		// SAFETY: The retained host copies the command on this thread.
		if !unsafe { (api.command)(pointer, request.as_ptr()) } {
			return Err("Could not start the microphone.".into());
		}

		Ok(host)
	}

	fn poll(&self, _: MainThreadMarker) -> Result<Option<Value>, String> {
		// SAFETY: Copy the event before the next poll or destruction.
		unsafe {
			let address = (self.api.poll)(self.address as *mut c_void);

			if address.is_null() {
				return Ok(None);
			}

			let event: Value = serde_json::from_slice(CStr::from_ptr(address).to_bytes())
				.map_err(|_| "Invalid microphone response.")?;

			if let Some(message) = event["message"].as_str() {
				return Err(message.to_owned());
			}

			Ok(Some(event))
		}
	}
}

impl Drop for Host {
	fn drop(&mut self) {
		let address = self.address;
		let destroy = self.api.destroy;
		// SAFETY: The sole retained reference is consumed exactly once on the main queue.
		let release = move || unsafe { destroy(address as *mut c_void) };

		if MainThreadMarker::new().is_some() {
			release();
		} else {
			let block = RcBlock::new(release);

			// SAFETY: NSOperationQueue copies the block, which owns its captures.
			unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
		}
	}
}

pub(super) async fn authorize(
	input: String,
	live: bool,
	current: impl Fn() -> bool,
) -> Result<Option<u32>, String> {
	let operation = if live { "start" } else { "dictate" };
	let mut host = prelude::run_on_main_thread(move || {
		Host::request(&serde_json::json!({"operation":operation, "input":input}))
	})
	.await
	.map_err(|_| UNAVAILABLE)??;

	while current() {
		let (pending, response) = prelude::run_on_main_thread(move || {
			let response = host.poll(MainThreadMarker::new().expect("AppKit thread"));

			(host, response)
		})
		.await
		.map_err(|_| UNAVAILABLE)?;

		host = pending;

		if let Some(event) = response? {
			let expected = if live { "voice_authorized" } else { "dictation_authorized" };

			if event["type"] == expected
				&& let Some(device) = event["device"].as_u64().and_then(|id| u32::try_from(id).ok())
			{
				return Ok(current().then_some(device));
			}

			return Err("Could not configure the microphone.".into());
		}

		prelude::timer(Duration::from_millis(50)).await;
	}

	Ok(None)
}

pub(super) async fn inputs() -> Result<Vec<String>, String> {
	prelude::run_on_main_thread(|| {
		let host = Host::request(&serde_json::json!({"operation":"devices"}))?;
		let event = host
			.poll(MainThreadMarker::new().ok_or(UNAVAILABLE)?)?
			.ok_or("Could not list microphones. Reopen the picker to try again.")?;

		Ok(event["inputs"]
			.as_array()
			.ok_or(UNAVAILABLE)?
			.iter()
			.filter_map(|value| value.as_str().map(str::to_owned))
			.collect())
	})
	.await
	.map_err(|_| UNAVAILABLE)?
}

fn bundled_library_path(executable: &Path) -> Option<PathBuf> {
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

unsafe fn symbol<T>(image: *mut c_void, name: &CStr) -> Option<T>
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

fn load() -> Option<Api> {
	let path = bundled_library_path(&env::current_exe().ok()?)?;

	if !fs::symlink_metadata(&path).ok()?.file_type().is_file() {
		return None;
	}

	let path = CString::new(path.as_os_str().as_bytes()).ok()?;

	// SAFETY: Only the signed bundle's exact versioned exports are accepted.
	// Keep the image loaded for the full lifetime of all native callbacks.
	unsafe {
		let image = libc::dlopen(path.as_ptr(), RTLD_NOW | RTLD_LOCAL);

		if image.is_null() {
			return None;
		}

		let version: unsafe extern "C" fn() -> u32 =
			symbol(image, c"decodex_voice_media_abi_version")?;

		if version() != 4 {
			return None;
		}

		Some(Api {
			create: symbol(image, c"decodex_voice_media_create")?,
			command: symbol(image, c"decodex_voice_media_command")?,
			poll: symbol(image, c"decodex_voice_media_poll")?,
			destroy: symbol(image, c"decodex_voice_media_destroy")?,
		})
	}
}

#[cfg(test)]
mod tests {
	use std::path::Path;

	#[test]
	fn media_loads_only_from_the_app_bundle() {
		assert_eq!(
			super::bundled_library_path(Path::new(
				"/Applications/Decodex.app/Contents/MacOS/Decodex"
			))
			.as_deref(),
			Some(Path::new(
				"/Applications/Decodex.app/Contents/Frameworks/libDecodexMenuBar.dylib"
			))
		);
		assert!(super::bundled_library_path(Path::new("/tmp/MacOS/Decodex")).is_none());
	}
}
