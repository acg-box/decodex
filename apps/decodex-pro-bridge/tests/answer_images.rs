//! Collect a previously submitted answer through a local extension socket.
//! Read the saved result in a fresh MCP process after the socket is gone.
#![allow(unused_crate_dependencies)]

use std::{
	error::Error,
	fs,
	io::Write as _,
	os::unix::fs::PermissionsExt as _,
	path::Path,
	process::{Command, Stdio},
	time::Duration,
};

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::Value;
use tokio::net::UnixListener;
use tokio_tungstenite::tungstenite::Message;

use decodex_pro_bridge::{Config, Phase, ProBridge, Request, native_host::EXTENSION_ID};

type TestResult<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;

const URL: &str = "https://chatgpt.com/c/fixture";
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";

fn read(root: &Path, arguments: Value) -> TestResult<Value> {
	let mut child = Command::new(env!("CARGO_BIN_EXE_decodex-pro-bridge"))
		.arg("--state-dir")
		.arg(root)
		.arg("mcp")
		.stdin(Stdio::piped())
		.stdout(Stdio::piped())
		.spawn()?;
	let request = serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"pro_result","arguments":arguments}});

	writeln!(child.stdin.take().expect("piped MCP input"), "{request}")?;

	let output = child.wait_with_output()?;

	assert!(output.status.success());

	let response: Value = serde_json::from_slice(&output.stdout)?;
	let result = &response["result"];

	assert_eq!(result["isError"], false);
	assert_eq!(
		serde_json::from_str::<Value>(
			result["content"][0]["text"].as_str().expect("serialized answer")
		)?,
		result["structuredContent"]
	);

	Ok(result.clone())
}

async fn extension(listener: UnixListener, image_result: Value) -> TestResult {
	let (stream, _) = listener.accept().await?;
	let mut socket = tokio_tungstenite::accept_async(stream).await?;
	let mut reads = 0;
	let mut exports = 0;

	while let Some(Ok(Message::Text(text))) = socket.next().await {
		let request: Value = serde_json::from_str(&text)?;
		let result = match request["method"].as_str().expect("request method") {
			"Decodex.ping" => serde_json::json!({"protocol":1,"extensionId":EXTENSION_ID}),
			"Target.getTargets" => serde_json::json!({"targetInfos":[]}),
			"Target.createTarget" => serde_json::json!({"targetId":"fixture"}),
			"Target.attachToTarget" => serde_json::json!({"sessionId":"owned"}),
			"Page.enable"
			| "Runtime.enable"
			| "Network.enable"
			| "Page.navigate"
			| "Page.addScriptToEvaluateOnNewDocument"
			| "Emulation.setFocusEmulationEnabled" => serde_json::json!({}),
			"Page.reload" => {
				for method in ["Network.responseReceived", "Network.loadingFinished"] {
					let event = serde_json::json!({"method":method,"sessionId":"owned","params":{"requestId":"r",
						"response":{"url":"https://chatgpt.com/backend-api/conversation/fixture","status":200}}});

					socket.send(Message::Text(event.to_string().into())).await?;
				}

				serde_json::json!({})
			},
			"Network.getResponseBody" => {
				let reply = serde_json::json!({"id":"a","author":{"role":"assistant"},"metadata":{"model_slug":"fixture-pro"},
					"content":{"parts":["The chart shows a change."]},"end_turn":true});

				serde_json::json!({"body":reply.to_string()})
			},
			"Runtime.evaluate" => {
				let script = request["params"]["expression"].as_str().expect("script expression");
				let value = if script.contains("return {ready,verification") {
					serde_json::json!({"ready":true})
				} else if script.contains("const marker=") {
					reads += 1;

					serde_json::json!({"url":URL,"generating":false,"messages":[
						{"role":"user","id":"u","text":"[Decodex Pro request: chart]\n\nRead it.","complete":true,"codeBlocks":[],"links":[]},
						{"role":"assistant","id":"a","text":"The chart shows a change.","complete":true,"codeBlocks":[],"links":[]}
					]})
				} else if script.contains("toDataURL") {
					assert_eq!(reads, 2);
					assert!(script.contains(URL) && script.contains("\"a\""));

					exports += 1;

					image_result.clone()
				} else {
					assert!(script.contains("editor?.closest"), "unexpected page operation");

					serde_json::json!(false)
				};

				serde_json::json!({"result":{"value":value}})
			},
			other => panic!("unexpected browser operation {other}"),
		};
		let response = serde_json::json!({"id":request["id"],"result":result});

		socket.send(Message::Text(response.to_string().into())).await?;
	}

	assert_eq!(exports, 1);

	Ok(())
}

async fn collect(root: &Path, image_result: Value) -> TestResult<Value> {
	let config =
		Config { poll_interval: Duration::from_millis(5), answer_timeout: Duration::from_secs(3) };
	let bridge = ProBridge::new(config, root)?;

	bridge.prepare(Request {
		id: "chart".into(),
		prompt: "Read it.".into(),
		previous: None,
		project: None,
		context: None,
		delivery: Default::default(),
	})?;

	let path = root.join("chart.json");
	let mut record: Value = serde_json::from_slice(&fs::read(&path)?)?;

	record["receipt"]["phase"] = serde_json::json!("submitted");
	record["receipt"]["conversationUrl"] = serde_json::json!(URL);

	fs::write(&path, record.to_string())?;

	let listener = UnixListener::bind(root.join("extension.sock"))?;
	let worker = tokio::spawn(extension(listener, image_result));
	let receipt = bridge.collect("chart").await?;

	assert_eq!(receipt.phase, Phase::Complete);

	worker.await??;

	let answer = bridge.read("chart")?;

	assert_eq!(answer.text, "The chart shows a change.");

	Ok(serde_json::json!({"receipt":receipt,"answer":answer}))
}

#[tokio::test]
async fn verified_images_survive_reopen_and_never_change_the_saved_answer() -> TestResult {
	let home = tempfile::tempdir()?;
	let root = home.path();
	let expected =
		collect(root, serde_json::json!({"url":URL,"messageId":"a","images":[PNG],"omitted":1}))
			.await?;
	let result = read(root, serde_json::json!({"id":"chart"}))?;

	assert_eq!(
		result["content"][1],
		serde_json::json!({"type":"image","mimeType":"image/png","data":PNG})
	);
	assert_eq!(
		result["structuredContent"]["imageSummary"],
		serde_json::json!({"included":1,"omitted":1})
	);
	assert_eq!(result["structuredContent"]["answer"], expected["answer"]);
	assert_eq!(result["structuredContent"]["receipt"], expected["receipt"]);
	assert!(!result["structuredContent"].to_string().contains(PNG));

	let plain = read(root, serde_json::json!({"id":"chart","includeImages":false}))?;

	assert_eq!(plain["structuredContent"], expected);
	assert_eq!(plain["content"].as_array().expect("MCP content array").len(), 1);

	let file = root.join("chart.images");

	assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o077, 0);

	let mut saved: Value = serde_json::from_slice(&fs::read(&file)?)?;

	saved["data"]["omitted"] = serde_json::json!(0);

	fs::write(file, saved.to_string())?;

	let damaged = read(root, serde_json::json!({"id":"chart"}))?;

	assert_eq!(damaged["structuredContent"]["imageSummary"]["unavailable"], true);
	assert_eq!(damaged["structuredContent"]["answer"], expected["answer"]);
	assert_eq!(damaged["content"].as_array().expect("MCP content array").len(), 1);

	Ok(())
}

#[tokio::test]
async fn changed_page_or_invalid_image_preserves_the_complete_text() -> TestResult {
	for observation in [
		serde_json::json!({"url":URL,"messageId":"other","images":[PNG],"omitted":0}),
		serde_json::json!({"url":"https://chatgpt.com/c/other","messageId":"a","images":[PNG],"omitted":0}),
		serde_json::json!({"url":URL,"messageId":"a","images":["iVBORw0KGgo="],"omitted":0}),
		serde_json::json!({"url":URL,"messageId":"a","images":[PNG,PNG,PNG,PNG,PNG],"omitted":0}),
	] {
		let home = tempfile::tempdir()?;
		let expected = collect(home.path(), observation).await?;
		let result = read(home.path(), serde_json::json!({"id":"chart"}))?;

		assert_eq!(result["structuredContent"], expected);
		assert_eq!(result["content"].as_array().expect("MCP content array").len(), 1);
	}

	Ok(())
}
