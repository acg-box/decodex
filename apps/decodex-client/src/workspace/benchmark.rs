//! Opt-in, offline desktop performance run. Normal builds have no benchmark entry point.
pub(crate) mod refresh;

mod scenario;

use std::{
	env,
	path::PathBuf,
	process,
	time::{SystemTime, UNIX_EPOCH},
};

use nsh_core::{element, prelude};

use crate::{
	Client,
	workspace::{self, Panels, benchmark::scenario::Step},
};

pub(crate) fn validate_launch() -> Result<(), &'static str> {
	if !flag("--desktop-benchmark") {
		return Ok(());
	}

	let home =
		env::var_os("HOME").map(PathBuf::from).ok_or("The benchmark needs a temporary home.")?;

	if !flag("--headless")
		|| !home.starts_with("/private/tmp")
		|| home.canonicalize().ok().as_ref() != Some(&home)
		|| env::var_os("CFFIXED_USER_HOME").as_deref() != Some(home.as_os_str())
		|| env::var_os("CODEX_HOME").map(PathBuf::from) != Some(home.join(".codex"))
		|| env::var_os("DECODEX_CLIENT_PROFILE").map(PathBuf::from) != Some(home.join(".decodex"))
		|| !home.join(".desktop-benchmark").is_file()
	{
		return Err("Start the isolated desktop benchmark with cargo make benchmark.");
	}

	Ok(())
}

pub(crate) fn start(client: Client) {
	if !flag("--desktop-benchmark") {
		return;
	}

	let mut requests = scenario::start();
	let monitor = env::var_os("NSH_FPS").is_some();

	prelude::spawn(async move {
		let mut samples = 0;

		while let Some(request) = requests.recv().await {
			if monitor && matches!(request.step, Step::Scroll(_)) {
				// Skip the initial reset. Bound each pass for the optional window observer.
				if samples != 0 && matches!(samples % scenario::UPDATES, 1 | 0) {
					let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();

					println!("SCROLL {}", now.as_micros());
				}
				// NSH publishes a rolling reading once a second. Sample only the middle
				// of each 4-second pass, after the preceding transition has ended.
				if matches!(samples % scenario::UPDATES, 120 | 180 | 235)
					&& let Some(frame) = element::perf_stats()
				{
					println!(
						"FRAME {}",
						serde_json::json!({
							"fps": frame.fps,
							"refresh_hz": frame.refresh_rate,
							"over_budget": frame.dropped.0,
						})
					);
				}

				samples += 1;
			}

			let value = execute(client, request.step).await;

			if request.reply.send(value).is_err() {
				return;
			}
		}

		// Keep the optional, display-paced work outside the paired CPU and memory samples.
		if flag("--benchmark-refresh")
			&& let Err(message) = refresh::run(client).await
		{
			eprintln!("Refresh benchmark failed. {message}");

			process::exit(1);
		}

		// The snapshot can arrive before NSH supplies the window state.
		if let Some(state) = client.window.get().and_then(|w| w.state()) {
			let size = state.content_bounds.size;

			println!(
				"WINDOW {}",
				serde_json::json!({
					"width": size.width.0, "height": size.height.0, "scale": state.scale_factor,
				})
			);
		}

		process::exit(0);
	});
}

fn flag(name: &str) -> bool {
	env::args_os().any(|arg| arg == name)
}

async fn execute(client: Client, step: Step) -> i64 {
	match step {
		Step::Ready => client.snapshot.get_untracked().map_or(0, |s| s.work_items.len() as i64),
		Step::NewChat => {
			client.new_chat(None);

			0
		},
		Step::Open(id) => {
			client.open(id.to_owned());

			0
		},
		Step::Entries =>
			client.timeline.get_untracked().iter().map(|p| p.entries.len() as i64).sum(),
		Step::Position => {
			let Some(list) = client.benchmark_list.get() else { return -1 };

			list.measure_scroll_position().await.map_or(-1, |pos| i64::from(pos.index))
		},
		Step::Scroll(offset) => {
			if let Some(list) = client.benchmark_list.get() {
				list.scroll_to_offset(prelude::px(offset as f32), false);
			}

			0
		},
		Step::Draft(value) => {
			client.draft.set(value);

			client.draft.get_untracked().len() as i64
		},
		Step::Sidebar => {
			workspace::toggle_sidebar(client);

			i64::from(client.collapsed.get_untracked())
		},
		Step::Dock => {
			workspace::toggle_dock(client);

			i64::from(prelude::global::<Panels>().get_untracked().show_bottom)
		},
	}
}
