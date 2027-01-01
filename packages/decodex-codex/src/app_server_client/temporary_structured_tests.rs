use tokio::{
	io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader},
	sync::{mpsc, watch},
};

use crate::app_server_client::{
	ClientError, RequestId,
	temporary_structured::{
		self, AppServerClient, MAX_RESPONSE, ServerEvent, TemporaryStructuredOptions,
		TemporaryStructuredThread, Value,
	},
};

fn options() -> TemporaryStructuredOptions {
	TemporaryStructuredOptions {
		model: "model".into(),
		model_provider: "provider".into(),
		cwd: "/tmp".into(),
		active_permission_profile: None,
	}
}

fn message(thread: &str, turn: &str, text: &str) -> ServerEvent {
	ServerEvent::Notification {
		method: "item/completed".into(),
		params: serde_json::json!({"threadId":thread,"turnId":turn,"item":{"type":"agentMessage","text":text}}),
	}
}

fn completed(thread: &str, turn: &str, status: &str) -> ServerEvent {
	ServerEvent::Notification {
		method: "turn/completed".into(),
		params: serde_json::json!({"threadId":thread,"turn":{"id":turn,"status":status}}),
	}
}

#[tokio::test]
async fn temporary_permissions_override_builtin_defaults_but_preserve_custom_profiles() {
	for profile in [None, Some(":workspace"), Some(":read-only"), Some("restricted")] {
		let (local, remote) = io::duplex(16_384);
		let (read, write) = io::split(local);
		let (client, _events) = AppServerClient::from_io(read, write);
		let server = tokio::spawn(async move {
			let (read, mut write) = io::split(remote);
			let mut lines = BufReader::new(read).lines();

			for method in ["thread/start", "thread/unsubscribe"] {
				let req: Value =
					serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

				assert_eq!(req["method"], method);

				let result = match method {
					"thread/start" => {
						let params = &req["params"];

						assert!(
							params.get("approvalPolicy").is_none(),
							"inherit managed approval policy"
						);
						assert!(params["config"].get("approval_policy").is_none());
						assert!(params["config"].get("features.hooks").is_none());
						assert_eq!(params["isolatedDynamicTools"], true);
						assert_eq!(params["environments"], serde_json::json!([]));
						assert_eq!(params["dynamicTools"], serde_json::json!([]));
						assert!(params.get("selectedCapabilityRoots").is_none());

						if profile == Some("restricted") {
							assert_eq!(params["permissions"], "restricted");
							assert!(params.get("sandbox").is_none());
							assert!(params["config"].get("default_permissions").is_none());
						} else {
							assert_eq!(params["sandbox"], "read-only");
							assert!(params.get("permissions").is_none());
							assert_eq!(params["config"]["default_permissions"], ":read-only");
						}

						serde_json::json!({"isolatedDynamicTools":true,"thread":{"id":"temporary","ephemeral":true},
							"sandbox":{"type":"readOnly"},"activePermissionProfile":{"id":profile}})
					},
					_ => serde_json::json!({"status":"unsubscribed"}),
				};

				write
					.write_all(
						format!("{}\n", serde_json::json!({"id":req["id"],"result":result}))
							.as_bytes(),
					)
					.await
					.unwrap();
			}
		});
		let mut options = options();

		options.active_permission_profile = profile.map(str::to_owned);

		client.start_temporary_structured(options).await.unwrap().cancel().await.unwrap();
		server.await.unwrap();
	}
}

#[tokio::test]
async fn collector_keeps_latest_exact_turn_and_rejects_incomplete_or_oversized_results() {
	let (tx, mut rx) = mpsc::channel(8);

	for event in [
		message("other", "turn", "wrong thread"),
		message("thread", "other", "wrong turn"),
		message("thread", "turn", "first"),
		message("thread", "turn", "latest"),
		completed("other", "turn", "completed"),
		completed("thread", "turn", "completed"),
	] {
		tx.send(event).await.unwrap();
	}

	assert_eq!(temporary_structured::collect(&mut rx, "thread", "turn").await.unwrap(), "latest");

	for event in [
		message("thread", "turn", &"x".repeat(MAX_RESPONSE + 1)),
		completed("thread", "turn", "failed"),
		completed("thread", "turn", "completed"),
	] {
		let (tx, mut rx) = mpsc::channel(1);

		tx.send(event).await.unwrap();

		drop(tx);

		assert!(temporary_structured::collect(&mut rx, "thread", "turn").await.is_err());
	}
}

#[tokio::test]
async fn a_withheld_final_answer_cannot_supply_a_structured_result() {
	let (tx, mut rx) = mpsc::channel(3);
	let mut hidden = message("thread", "turn", "withheld");
	let ServerEvent::Notification { params, .. } = &mut hidden else { unreachable!() };

	params["item"]["moderation"] = serde_json::json!({"moderated":true});

	for event in
		[message("thread", "turn", "earlier"), hidden, completed("thread", "turn", "completed")]
	{
		tx.send(event).await.unwrap();
	}

	assert!(temporary_structured::collect(&mut rx, "thread", "turn").await.is_err());
}

#[tokio::test]
async fn a_public_final_result_can_follow_a_withheld_intermediate_message() {
	let (tx, mut rx) = mpsc::channel(3);
	let mut hidden = message("thread", "turn", "withheld");
	let ServerEvent::Notification { params, .. } = &mut hidden else { unreachable!() };

	params["item"]["moderation"] = serde_json::json!({"moderated":true});

	for event in
		[hidden, message("thread", "turn", "final"), completed("thread", "turn", "completed")]
	{
		tx.send(event).await.unwrap();
	}

	assert_eq!(temporary_structured::collect(&mut rx, "thread", "turn").await.unwrap(), "final");
}

#[tokio::test]
async fn cancellation_waits_for_turn_identity_then_interrupts_and_detaches() {
	let (local, remote) = io::duplex(16_384);
	let (read, write) = io::split(local);
	let (client, events) = AppServerClient::from_io(read, write);
	let (cancel, watch) = watch::channel(false);
	let server = tokio::spawn(async move {
		let (read, mut write) = io::split(remote);
		let mut lines = BufReader::new(read).lines();

		for method in ["thread/start", "turn/start", "turn/interrupt", "thread/unsubscribe"] {
			let req: Value =
				serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

			assert_eq!(req["method"], method);

			let result = match method {
				"thread/start" => {
					assert_eq!(req["params"]["ephemeral"], true);
					assert_eq!(req["params"]["dynamicTools"], serde_json::json!([]));

					serde_json::json!({"isolatedDynamicTools":true,"thread":{"id":"temporary","ephemeral":true},"sandbox":{"type":"readOnly"}})
				},
				"turn/start" => {
					cancel.send(true).unwrap();

					serde_json::json!({"turn":{"id":"exact-turn"}})
				},
				"turn/interrupt" => {
					assert_eq!(
						req["params"],
						serde_json::json!({"threadId":"temporary","turnId":"exact-turn"})
					);

					serde_json::json!({})
				},
				_ => {
					assert_eq!(req["params"]["threadId"], "temporary");

					serde_json::json!({"status":"unsubscribed"})
				},
			};

			write
				.write_all(
					format!("{}\n", serde_json::json!({"id":req["id"],"result":result})).as_bytes(),
				)
				.await
				.unwrap();
		}
	});
	let thread = client.start_temporary_structured(options()).await.unwrap();

	assert!(
		thread
			.run("summary".into(), serde_json::json!({"type":"object"}), None, events, watch)
			.await
			.is_err()
	);

	server.await.unwrap();
}

#[tokio::test]
async fn unconfirmed_isolation_and_pre_cancelled_requests_detach_without_inference() {
	for (ack, ephemeral, sandbox, accepted) in [
		(None, true, "readOnly", false),
		(Some(false), true, "readOnly", false),
		(Some(true), false, "readOnly", false),
		(Some(true), true, "dangerFullAccess", false),
		(Some(true), true, "readOnly", true),
	] {
		let (local, remote) = io::duplex(16_384);
		let (read, write) = io::split(local);
		let (client, events) = AppServerClient::from_io(read, write);
		let server = tokio::spawn(async move {
			let (read, mut write) = io::split(remote);
			let mut lines = BufReader::new(read).lines();
			let mut start = serde_json::json!({
				"thread": {"id": "temporary", "ephemeral": ephemeral},
				"sandbox": {"type": sandbox}
			});

			if let Some(ack) = ack {
				start["isolatedDynamicTools"] = ack.into();
			}

			for (method, result) in [
				("thread/start", start),
				("thread/unsubscribe", serde_json::json!({"status":"unsubscribed"})),
			] {
				let req: Value =
					serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

				assert_eq!(req["method"], method);

				if method == "thread/unsubscribe" {
					assert_eq!(req["params"]["threadId"], "temporary");
				}

				write
					.write_all(
						format!("{}\n", serde_json::json!({"id":req["id"],"result":result}))
							.as_bytes(),
					)
					.await
					.unwrap();
			}
		});
		let thread = client.start_temporary_structured(options()).await;

		if accepted {
			let (_cancel, watch) = watch::channel(true);

			assert!(
				thread
					.unwrap()
					.run("summary".into(), serde_json::json!({}), None, events, watch)
					.await
					.is_err()
			);
		} else {
			assert!(matches!(thread, Err(ClientError::InvalidFrame)));
		}

		server.await.unwrap();
	}
}

#[tokio::test]
async fn managed_policy_rejection_stops_the_temporary_request() {
	let (local, remote) = io::duplex(16_384);
	let (read, write) = io::split(local);
	let (client, _events) = AppServerClient::from_io(read, write);
	let (read, mut write) = io::split(remote);
	let mut lines = BufReader::new(read).lines();
	let start = tokio::spawn(async move { client.start_temporary_structured(options()).await });
	let request: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

	assert_eq!(request["method"], "thread/start");

	let refusal = serde_json::json!({
		"id": request["id"],
		"error": {"code": -32_600, "message": "Required managed hook is unavailable"}
	});

	write.write_all(format!("{refusal}\n").as_bytes()).await.unwrap();

	assert!(matches!(start.await.unwrap(), Err(ClientError::Remote(_))));
}

#[tokio::test]
async fn temporary_collector_rejects_tool_approval_and_user_input_requests() {
	for method in [
		"item/tool/call",
		"item/commandExecution/requestApproval",
		"item/permissions/requestApproval",
		"item/tool/requestUserInput",
	] {
		let (tx, mut rx) = mpsc::channel(1);

		tx.send(ServerEvent::Request {
			id: RequestId::Number(91),
			method: method.into(),
			params: serde_json::json!({"threadId":"temporary","turnId":"turn"}),
		})
		.await
		.unwrap();

		assert!(matches!(
			temporary_structured::collect(&mut rx, "temporary", "turn").await,
			Err(crate::app_server_client::ClientError::InvalidFrame)
		));
	}
}

#[tokio::test]
async fn isolated_run_routes_native_events_privately_and_keeps_foreground_events_public() {
	let (local, remote) = io::duplex(16_384);
	let (read, write) = io::split(local);
	let (client, mut events) = AppServerClient::from_io(read, write);
	let foreground = client.question_guard(client.question_revision()).unwrap();
	let server = tokio::spawn(async move {
		let (read, mut write) = io::split(remote);
		let mut lines = BufReader::new(read).lines();

		for method in ["turn/start", "thread/unsubscribe"] {
			let req: Value =
				serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

			assert_eq!(req["method"], method);

			let result = if method == "turn/start" {
				serde_json::json!({"turn":{"id":"title-turn","status":"inProgress"}})
			} else {
				serde_json::json!({"status":"unsubscribed"})
			};

			write
				.write_all(
					format!("{}\n", serde_json::json!({"id":req["id"],"result":result})).as_bytes(),
				)
				.await
				.unwrap();

			if method == "turn/start" {
				for frame in [
					serde_json::json!({"method":"item/completed","params":{"threadId":"temporary","turnId":"title-turn","item":{"id":"private-input","type":"userMessage","content":[{"type":"text","text":"Private title request"}]}}}),
					serde_json::json!({"method":"item/completed","params":{"threadId":"foreground","turnId":"user-turn","item":{"type":"agentMessage","text":"Foreground answer"}}}),
					serde_json::json!({"method":"item/completed","params":{"threadId":"temporary","turnId":"title-turn","item":{"type":"agentMessage","text":"{\"title\":\"Native topic\"}"}}}),
					serde_json::json!({"method":"turn/completed","params":{"threadId":"temporary","turn":{"id":"title-turn","status":"completed"}}}),
				] {
					write.write_all(format!("{frame}\n").as_bytes()).await.unwrap();
				}
			}
		}
	});
	let (_cancel, cancel) = watch::channel(false);
	let temporary = TemporaryStructuredThread::from_ephemeral(client.clone(), "temporary".into());
	let result = temporary
		.run_isolated(
			"Title".into(),
			serde_json::json!({"type":"object"}),
			Some("low".into()),
			cancel,
		)
		.await
		.unwrap();

	assert!(result.contains("Native topic"));
	assert!(foreground.is_live(), "private inference must not invalidate foreground reviews");
	assert!(
		matches!(events.recv().await,Some(ServerEvent::Notification {params,..}) if params["threadId"]=="foreground")
	);

	server.await.unwrap();

	while let Ok(event) = events.try_recv() {
		assert!(
			!matches!(event,ServerEvent::Notification {params,..}|ServerEvent::Request {params,..} if params["threadId"]=="temporary")
		);
	}
}
