//! Local Work must survive daemon restarts before a model runtime or account is available.
use super::{RunningDaemon, SIGTERM, fixture};
use serde_json::{Value, json};
use std::{fs, panic, path::Path, process::Command};

fn agent(home: &Path, args: &[&str]) -> Value {
	let result = Command::new(env!("CARGO_BIN_EXE_decodex"))
		.env("HOME", home)
		.env("PATH", home.join("bin"))
		.args(["--output", "json", "agent"])
		.args(args)
		.output()
		.expect("call local service");
	assert!(result.status.success(), "{args:?}: {result:?}");
	serde_json::from_slice(&result.stdout).expect("service JSON")
}

fn with_service(home: &Path, run: impl FnOnce() + panic::UnwindSafe) {
	let daemon = RunningDaemon::start(home);
	let result = panic::catch_unwind(run);
	assert!(daemon.signal(SIGTERM).success());
	if let Err(error) = result {
		panic::resume_unwind(error);
	}
}

#[test]
fn local_work_survives_restart_without_a_model_or_account() {
	let (_dir, home, socket) = fixture();
	let save = |id: &str, command: Value| {
		let file = home.join("command.json");
		fs::write(&file, command.to_string()).expect("save local command");
		agent(
			&home,
			&[
				"work-manage",
				"--agent-id",
				"coordinator",
				"--command-file",
				file.to_str().expect("path"),
				"--idempotency-key",
				id,
			],
		);
	};
	with_service(&home, || {
		agent(
			&home,
			&["assistant-init", "--agent-id", "coordinator", "--idempotency-key", "setup"],
		);
		let create = json!({"operation":"create","work":{
			"id":"field-trip","title":"Check field trip capacity","project_id":null,
			"owner_agent_id":"coordinator","state":"open","user_hold":false,
			"requirements":{"id":"r1","goal":"Fit the whole class","criteria":"Confirm the head count","source":"user"}
		}});
		save("create", create.clone());
		save("create", create);
		save(
			"ask",
			json!({"operation":"ask_decision","id":"capacity","work_id":"field-trip","expected_requirements":"r1","question":"How many students?"}),
		);

		save(
			"block",
			json!({"operation":"set_state","work_id":"field-trip",
            "expected_requirements":"r1","state":"blocked",
            "reason":"The head count changed.","resume_condition":"Confirm the new capacity."}),
		);
		save(
			"pause",
			json!({"operation":"set_hold","work_id":"field-trip",
            "expected_requirements":"r1","held":true}),
		);
	});
	assert!(!socket.exists());
	with_service(&home, || {
		let page = agent(&home, &["work", "--search", "CAPACITY", "--filter", "paused"]);
		assert_eq!(page["works"].as_array().unwrap().len(), 1);
		assert_eq!(page["works"][0]["next"], "paused");
		let detail = agent(&home, &["work", "--id", "field-trip"]);
		assert_eq!(detail["works"][0]["requirements"]["id"], "r1");
		assert_eq!(detail["works"][0]["reason"], "The head count changed.");
		assert!(!agent(&home, &["status"]).to_string().contains("Check field trip capacity"));
		save(
			"resume",
			json!({"operation":"set_hold","work_id":"field-trip","expected_requirements":"r1","held":false}),
		);
		let choices = agent(&home, &["work", "--filter", "decision"]);
		assert_eq!(choices["works"][0]["question"], "How many students?");
		save(
			"answer",
			json!({"operation":"answer_decision","id":"capacity","work_id":"field-trip","expected_requirements":"r1","answer":"Include all 80 students."}),
		);
		assert_eq!(
			agent(&home, &["work", "--id", "field-trip"])["decisions"][0]["answer"],
			"Include all 80 students."
		);
		let blocked = agent(&home, &["work", "--filter", "blocked"]);
		assert_eq!(blocked["works"][0]["resume_condition"], "Confirm the new capacity.");
		assert_eq!(agent(&home, &["work", "--filter", "paused"])["works"], json!([]));
	});
	assert!(!socket.exists());
}
