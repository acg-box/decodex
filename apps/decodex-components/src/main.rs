//! Select official release candidates or prepare a locked component.
use std::{env, fs, path::Path};

use reqwest as _;
use semver as _;
use serde as _;
use serde_json::Value;
use sha2 as _;
use tempfile as _;

use decodex_codex as _;
use decodex_components::{Channel, ComponentStore, InstallProgress, RuntimeLock, ragflow::Action};

const USAGE: &str = concat!(
	"Usage: decodex-components ragflow update|restore-previous [--store DIR]",
	" | prepare LOCK [--store DIR] | pin daily|release OUTPUT BASELINE REVIEW",
	" | check-release LOCK BASELINE",
);

fn main() -> Result<(), String> {
	let arguments = env::args().skip(1).collect::<Vec<_>>();
	let args = arguments.iter().map(String::as_str).collect::<Vec<_>>();

	match args.as_slice() {
		["ragflow", operation] => ragflow(operation, ComponentStore::for_user()?),
		["ragflow", operation, "--store", store] =>
			ragflow(operation, ComponentStore::new(store.into())),
		["prepare", lock] => prepare(lock, ComponentStore::for_user()?),
		["prepare", lock, "--store", store] => prepare(lock, ComponentStore::new(store.into())),
		["check-release", lock, baseline] => RuntimeLock::read(Path::new(lock))?
			.validate_release(&RuntimeLock::read(Path::new(baseline))?),
		["pin", channel, output, baseline, review] => pin(channel, output, baseline, review),
		_ => Err(USAGE.into()),
	}
}

fn pin(channel: &str, output: &str, baseline: &str, review: &str) -> Result<(), String> {
	let channel = match channel {
		"daily" => Channel::Daily,
		"release" => Channel::Release,
		_ => return Err("Choose daily or release.".into()),
	};
	let version = env::var("DECODEX_CODEX_RELEASE").ok();
	let baseline = RuntimeLock::read(Path::new(baseline))?;
	let review: Value = serde_json::from_slice(&fs::read(review).map_err(|e| e.to_string())?)
		.map_err(|e| e.to_string())?;
	let reviewed = review["end_inclusive"]
		.as_str()
		.filter(|_| review["source_review_complete"] == true)
		.ok_or("The source review has no certified end revision.")?;
	let lock = decodex_components::pin_release(
		channel,
		version.as_deref(),
		&baseline,
		reviewed,
		progress,
	)?;

	if channel == Channel::Release {
		lock.validate_release(&baseline)?;
	}

	lock.write(Path::new(output))?;

	if lock == baseline {
		println!("No eligible upgrade. Keeping Codex {}.", lock.version);
	} else {
		println!("Selected official Codex {} for qualification.", lock.version);
	}

	Ok(())
}

fn prepare(path: &str, store: ComponentStore) -> Result<(), String> {
	let runtime = store.ensure(&RuntimeLock::read(Path::new(path))?, progress)?;

	println!("{}", runtime.executable.display());

	Ok(())
}

fn progress(phase: InstallProgress) {
	if !matches!(phase, InstallProgress::Downloading { .. }) {
		eprintln!("Codex: {phase:?}");
	}
}

fn ragflow(operation: &str, store: ComponentStore) -> Result<(), String> {
	match operation {
		"update" => {
			let result = store.apply_ragflow(Action::Update, "", |status| eprintln!("{status}"))?;

			if let Some(installed) = result.filter(|i| i.installed) {
				println!("RAGFlow {}", installed.version);
			} else {
				println!("RAGFlow is not installed.");
			}

			Ok(())
		},
		"restore-previous" => store.restore_previous_ragflow(),
		_ => Err("Choose update or restore-previous.".into()),
	}
}
