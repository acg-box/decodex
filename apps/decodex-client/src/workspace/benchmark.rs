//! Opt-in, offline desktop performance run. Normal builds have no benchmark entry point.
mod scenario;

use std::{env, path::PathBuf, process};

use nsh_core::{
	element::perf_stats,
	prelude::{global, px, spawn},
};
use scenario::Step;

use super::{Panels, toggle_dock, toggle_sidebar};
use crate::Client;

fn flag(name: &str) -> bool {
	env::args_os().any(|arg| arg == name)
}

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
	spawn(async move {
		let mut samples = 0;
		while let Some(request) = requests.recv().await {
			if matches!(request.step, Step::Scroll(_)) {
				// NSH publishes a rolling reading once a second. Sample only the middle
				// of each 4-second pass, after the preceding transition has ended.
				if matches!(samples % scenario::UPDATES, 120 | 180 | 235)
					&& let Some(frame) = perf_stats()
				{
					println!(
						"FRAME {}",
						serde_json::json!({
						   "fps":frame.fps,"refresh_hz":frame.refresh_rate,"over_budget":frame.dropped.0,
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
				list.scroll_to_offset(px(offset as f32), false);
			}
			0
		},
		Step::Draft(value) => {
			client.draft.set(value);
			client.draft.get_untracked().len() as i64
		},
		Step::Sidebar => {
			toggle_sidebar(client);
			i64::from(client.collapsed.get_untracked())
		},
		Step::Dock => {
			toggle_dock(client);
			i64::from(global::<Panels>().get_untracked().show_bottom)
		},
	}
}
