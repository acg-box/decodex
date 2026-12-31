use std::str;

use reqwest::Proxy;
use serde_json::Value;
use tokio::{
	io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
	net::TcpListener,
	task::{self, JoinHandle},
};

use crate::system_proxy::{self, RefreshTransport, Route};

async fn server(reply: Option<&'static str>) -> (String, JoinHandle<String>) {
	let listener = TcpListener::bind("127.0.0.1:0").await.expect("fixture listener");
	let url = format!("http://{}", listener.local_addr().expect("fixture address"));
	let task = tokio::spawn(async move {
		let (socket, _) = listener.accept().await.expect("fixture request");
		let mut reader = BufReader::new(socket);
		let mut request = String::new();
		let mut length = 0;

		loop {
			let mut line = String::new();

			assert!(reader.read_line(&mut line).await.expect("header") > 0);

			if line == "\r\n" {
				break;
			}

			if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
				length = value.trim().parse::<usize>().expect("body length");
			}

			request.push_str(&line);
		}

		assert!(length < 4_096);

		let mut body = vec![0; length];

		reader.read_exact(&mut body).await.expect("request body");
		request.push_str(str::from_utf8(&body).expect("form body"));

		if let Some(reply) = reply {
			reader.get_mut().write_all(reply.as_bytes()).await.expect("response");
		}

		request
	});

	(url, task)
}

#[tokio::test]
async fn refresh_connection_failure_uses_same_destination_proxy_and_oauth_grant() {
	let (proxy, request) =
		server(Some("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")).await;
	let response = task::spawn_blocking(move || {
		let transport =
			RefreshTransport { client: RefreshTransport::client(Some(Route::Direct)).unwrap() };

		transport
			.refresh_with_route(
				"http://127.0.0.1:0/oauth/token",
				"fixture-refresh",
				|destination| {
					assert_eq!(destination, "http://127.0.0.1:0/oauth/token");

					Ok(Route::Proxy(Box::new(Proxy::all(proxy).unwrap())))
				},
			)
			.unwrap()
			.status()
	})
	.await
	.unwrap();

	assert_eq!(response, reqwest::StatusCode::OK);

	let request = request.await.unwrap();

	assert!(request.starts_with("POST http://127.0.0.1:0/oauth/token HTTP/1.1"));
	assert!(request.contains("application/json"));
	assert!(request.contains("originator: codex_cli_rs"));

	let grant: Value = serde_json::from_str(request.lines().last().unwrap()).unwrap();

	assert_eq!(
		grant,
		serde_json::json!({"client_id": crate::OAUTH_CLIENT_ID,"grant_type":"refresh_token","refresh_token":"fixture-refresh"})
	);
}

#[tokio::test]
async fn refresh_never_replays_after_response_loss_redirect_or_provider_error() {
	for reply in [
		None,
		Some(
			"HTTP/1.1 307 Temporary Redirect\r\nLocation: http://127.0.0.1:1/other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
		),
		Some("HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
	] {
		let (url, request) = server(reply).await;
		let outcome = task::spawn_blocking(move || {
			let transport =
				RefreshTransport { client: RefreshTransport::client(Some(Route::Direct)).unwrap() };

			transport
				.refresh_with_route(&format!("{url}/oauth/token"), "fixture-refresh", |_| {
					panic!("must not replay a dispatched refresh through another route")
				})
				.map(|response| response.status())
		})
		.await
		.unwrap();

		match reply {
			None => assert_eq!(outcome, Err(system_proxy::RefreshTransportError::Ambiguous)),
			Some(reply) if reply.contains("307") => assert_eq!(outcome.unwrap().as_u16(), 307),
			Some(_) => assert_eq!(outcome.unwrap().as_u16(), 503),
		}

		assert!(request.await.unwrap().contains("fixture-refresh"));
	}
}
