use tokio::sync::mpsc;

use crate::app_server_client::{
	AppServerClient, MAX_BUFFERED_EVENTS, MCP_PROGRESS_METHOD, ServerEvent, mcp_progress,
};

#[test]
fn progress_is_public_single_line_and_bounded_before_display() {
	assert_eq!(
		mcp_progress::public_message(" \n 扫描\u{202e}\t12/30 \r").as_deref(),
		Some("扫描 12/30")
	);
	assert_eq!(
		mcp_progress::public_message(&"图".repeat(180)).unwrap(),
		format!("{}…", "图".repeat(120))
	);

	for unsafe_text in [
		"  \n ",
		"\u{202a}",
		&"x".repeat(4_097),
		&format!("{} Bearer abcdef12345678901234567890", "a".repeat(180)),
	] {
		assert_eq!(mcp_progress::public_message(unsafe_text), None);
	}
}

#[tokio::test]
async fn bursts_update_only_the_started_call_and_never_displace_completion() {
	let (tx, rx) = mpsc::channel(32);
	let (outgoing, _commands) = mpsc::channel(1);
	let (client, mut events) = AppServerClient::from_framed(1, rx, outgoing).unwrap();
	let item = |method| serde_json::json!({"method":method,"params":{"threadId":"t","turnId":"u","item":{"type":"mcpToolCall","id":"i"}}});
	let progress = |message: &str| serde_json::json!({"method":MCP_PROGRESS_METHOD,"params":{"threadId":"t","turnId":"u","itemId":"i","message":message}});
	let barrier = serde_json::json!({"method":"thread/name/updated","params":{"threadId":"other","threadName":"barrier"}});
	let read = || client.mcp_progress("t", "u", "i");

	tx.send(Ok(progress("too early"))).await.unwrap();
	tx.send(Ok(item("item/started"))).await.unwrap();

	assert!(
		matches!(events.recv().await, Some(ServerEvent::Notification {method,..}) if method == "item/started")
	);
	assert_eq!(read(), None);

	client.report_local_mcp_progress("t", "u", "i", "West ready, East writing");
	client.report_local_mcp_progress("t", "other", "i", "Wrong assignment");

	assert_eq!(read().as_deref(), Some("West ready, East writing"));

	for index in 0..=MAX_BUFFERED_EVENTS {
		tx.send(Ok(progress(&index.to_string()))).await.unwrap();
	}
	for key in ["threadId", "turnId", "itemId"] {
		let mut wrong = progress("wrong call");

		wrong["params"][key] = "other".into();

		tx.send(Ok(wrong)).await.unwrap();
	}

	tx.send(Ok(progress("\n"))).await.unwrap();
	tx.send(Ok(barrier.clone())).await.unwrap();

	assert!(
		matches!(events.recv().await, Some(ServerEvent::Notification {method,..}) if method == "thread/name/updated")
	);
	assert_eq!(read(), Some(MAX_BUFFERED_EVENTS.to_string()));

	tx.send(Ok(item("item/completed"))).await.unwrap();
	tx.send(Ok(progress("too late"))).await.unwrap();
	tx.send(Ok(barrier.clone())).await.unwrap();

	assert!(
		matches!(events.recv().await, Some(ServerEvent::Notification {method,..}) if method == "item/completed")
	);

	events.recv().await.unwrap();
	client.report_local_mcp_progress("t", "u", "i", "Already closed");

	assert_eq!(read(), None);

	for end in [Some("turn/completed"), Some("turn/started"), Some("thread/closed"), None] {
		tx.send(Ok(item("item/started"))).await.unwrap();
		tx.send(Ok(progress("reading"))).await.unwrap();
		tx.send(Ok(barrier.clone())).await.unwrap();
		events.recv().await.unwrap();
		events.recv().await.unwrap();

		assert_eq!(read().as_deref(), Some("reading"));

		if let Some(method) = end {
			tx.send(Ok(
				serde_json::json!({"method":method,"params":{"threadId":"t","turn":{"id":"u"}}}),
			))
			.await
			.unwrap();
			events.recv().await.unwrap();

			assert_eq!(read(), None);
		}
	}

	drop(tx);

	assert!(matches!(events.recv().await, Some(ServerEvent::Closed(_))));
	assert_eq!(read(), None);

	let (tx, rx) = mpsc::channel(4);
	let (outgoing, _commands) = mpsc::channel(1);
	let (reconnected, mut events) = AppServerClient::from_framed(1, rx, outgoing).unwrap();

	tx.send(Ok(progress("stale"))).await.unwrap();
	tx.send(Ok(barrier)).await.unwrap();
	events.recv().await.unwrap();

	assert_eq!(reconnected.mcp_progress("t", "u", "i"), None);
}
