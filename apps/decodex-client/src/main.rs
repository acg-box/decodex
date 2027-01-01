//! Decodex for macOS. The NSH engine owns UI state and the local service owns execution.
mod accounts;
mod attention;
mod catalog;
mod client;
mod cloudlet;
mod composer;
mod drafts;
mod feedback;
mod islands;
mod menu;
mod motion;
mod option_keys;
mod overlay;
mod prompt;
mod requests;
mod service;
mod settings;
mod sidebar;
mod startup;
mod tabs;
mod timeline;
mod work;
mod workspace;

use std::{cell::RefCell, collections::HashMap, env, process::ExitCode, sync::OnceLock};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use nsh_core::{
	element::{AdaptiveColor, IntoReactive, Root, desktop},
	prelude::{
		self, AnyElement, Component, IntoElement, NoEvent, ParentElement, Scope, Styled, dark,
	},
};
use nsh_platform_macos::{AppOptions, AppSource};
use objc2_foundation::NSUUID;
use tokio::runtime::{Builder, Runtime};

use client::{Client, Section};
use workspace::material;

include!(concat!(env!("OUT_DIR"), "/symbols.rs"));

struct Decodex;
impl Component for Decodex {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		settings::restore();

		let client = Client::new();

		client.book.observe(client);
		client.observe_preview();

		menu::install(client);
		desktop::on_reopen(move || client.show_workspace());

		client.connect(false);

		#[cfg(feature = "desktop-benchmark")]
		workspace::benchmark::start(client);

		workspace::window(client)
	}
}

fn icon(name: &str, size: f32, color: impl IntoReactive<u32>) -> AnyElement {
	thread_local! { static CACHE:RefCell<HashMap<String,String>>=RefCell::new(HashMap::new()); }

	let key = name.trim_end_matches(".png");

	if key == "chevron-right" {
		return prelude::view()
			.scale_x(-1.)
			.child(icon("chevron-left", size, color))
			.into_element();
	}

	let uri = CACHE.with(|cache| {
		let mut cache = cache.borrow_mut();

		if let Some(uri) = cache.get(key) {
			return Some(uri.clone());
		}

		let data = match key.strip_prefix("light/") {
			Some(name) => light_symbol(name).or_else(|| symbol(name)),
			None => symbol(key),
		}?;
		let uri = format!("data:image/png;base64,{}", STANDARD.encode(data));

		cache.insert(key.to_string(), uri.clone());

		Some(uri)
	});
	let color = color.into_reactive().map(|hex| AdaptiveColor::from(prelude::rgb(hex)));

	match uri {
		Some(uri) => prelude::image(uri)
			.w(prelude::px(size))
			.h(prelude::px(size))
			.tint_color(color)
			.into_element(),
		None => prelude::text("…").text_size(prelude::px(size)).text_color(color).into_element(),
	}
}

fn request_id() -> String {
	NSUUID::UUID().UUIDString().to_string().to_ascii_lowercase()
}

fn headless() -> bool {
	cfg!(any(debug_assertions, feature = "desktop-benchmark"))
		&& env::args_os().any(|arg| arg == "--headless")
}

fn main() -> ExitCode {
	#[cfg(feature = "desktop-benchmark")]
	if let Err(error) = workspace::benchmark::validate_launch() {
		eprintln!("{error}");

		return ExitCode::FAILURE;
	}

	nsh_platform_macos::run_app(
		AppSource::Rust(Root::new::<Decodex>(|| ())),
		AppOptions {
			app_id: "box.acg.decodex".into(),
			title: "Decodex".into(),
			keep_alive_on_close: true,
			// Only development and benchmark builds can run below the desktop.
			#[cfg(any(debug_assertions, feature = "desktop-benchmark"))]
			headless: headless(),
			..Default::default()
		},
	)
}

async fn background<T>(f: impl Future<Output = T> + Send + 'static) -> Result<T, String>
where
	T: Send + 'static,
{
	static IO: OnceLock<Result<Runtime, String>> = OnceLock::new();

	let runtime = IO.get_or_init(|| {
		Builder::new_multi_thread()
			.worker_threads(2)
			.thread_name("decodex-io")
			.enable_all()
			.build()
			.map_err(|e| e.to_string())
	});

	runtime.as_ref().map_err(Clone::clone)?.spawn(f).await.map_err(|e| e.to_string())
}
