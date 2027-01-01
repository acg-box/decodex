//! Keep each private LayerFS store until its host has released it.
use std::{path::Path, process::Command, thread, time::Duration};

use serde_json::Value;
use tempfile::TempDir;

pub(crate) fn cli(binary: &Path, dir: &Path, args: &[&str]) -> Command {
	let mut command = Command::new(binary);

	command
		.env_clear()
		.env("HOME", dir)
		.env("LAYERFS_ROOT", dir.join("store"))
		.env("LAYERFS_CALLER", "decodex_test")
		.env("LAYERFS_TEST_HOST_IDLE_MS", "1000")
		.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
		.current_dir(dir)
		.args(args)
		.arg("--json");

	command
}

pub(crate) fn wait_for_idle(binary: &Path, root: &Path) -> bool {
	for _ in 0..60 {
		let Ok(out) = cli(binary, root, &["sandbox", "get", "host", "--detail"]).output() else {
			return false;
		};
		let Ok(host) = serde_json::from_slice::<Value>(&out.stdout) else {
			return false;
		};

		if out.status.success()
			&& host["workspaces"] == serde_json::json!([])
			&& host["daemons"].as_array().is_some_and(|daemons| {
				!daemons.is_empty() && daemons.iter().all(|daemon| daemon["ended"] == true)
			}) {
			return true;
		}

		thread::sleep(Duration::from_millis(100));
	}

	false
}

pub(crate) fn finish(home: &mut TempDir, binary: &Path, root: &Path) {
	assert!(wait_for_idle(binary, root), "LayerFS still owns {}", root.display());

	home.disable_cleanup(false);
}
