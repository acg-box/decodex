use std::{
	future, str,
	sync::atomic::{AtomicUsize, Ordering},
	time::{Duration, Instant},
};

use reqwest::Proxy;
use serde_json::Value;
use tokio::{
	io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
	net::TcpListener,
	sync::oneshot,
	task::{self, JoinHandle},
};
use url::Url;

use crate::{
	Cancellation, Config, Error,
	system_proxy::{self, RefreshTransport, Route},
};

fn config(url: &str) -> Config {
	let mut config = Config::test(Url::parse(url).expect("issuer URL"), 1, Duration::from_secs(5))
		.expect("config");

	config.system_proxy_fallback = true;

	config
}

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
async fn connection_failure_retries_once_using_the_destination_route() {
	for direct in [false, true] {
		let (url, request) =
			server(Some("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}"))
				.await;
		let config = config(if direct { &url } else { "http://127.0.0.1:0" });
		let initial = system_proxy::client(
			&config,
			Some(Route::Proxy(Box::new(
				Proxy::all("http://127.0.0.1:0").expect("unreachable proxy"),
			))),
		)
		.expect("initial client");
		let expected_url = format!("{}/oauth/token", config.issuer.as_str().trim_end_matches('/'));
		let response = system_proxy::exchange_with_route(
			&config,
			&initial,
			"code=once&grant_type=authorization_code",
			&Cancellation::default(),
			Instant::now() + Duration::from_secs(5),
			|target| async move {
				assert_eq!(target, expected_url);

				Ok(if direct {
					Route::Direct
				} else {
					Route::Proxy(Box::new(Proxy::all(url).expect("proxy")))
				})
			},
		)
		.await
		.expect("fallback response");

		assert_eq!(response.status(), 200);

		let request = request.await.expect("server completed");

		assert!(request.starts_with("POST "));
		assert!(request.contains("/oauth/token HTTP/1.1"));
		assert!(request.contains("content-type: application/x-www-form-urlencoded"));
		assert!(request.ends_with("code=once&grant_type=authorization_code"));
	}
}

#[tokio::test]
async fn responses_and_post_delivery_failures_never_resolve_a_fallback() {
	for reply in [
		Some("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}"),
		Some("HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n"),
		Some(
			"HTTP/1.1 307 Temporary Redirect\r\nLocation: http://127.0.0.1:0\r\nContent-Length: 0\r\n\r\n",
		),
		None,
	] {
		let (url, request) = server(reply).await;
		let config = config(&url);
		let initial = system_proxy::client(&config, Some(Route::Direct)).expect("initial client");
		let result = system_proxy::exchange_with_route(
			&config,
			&initial,
			"code=once",
			&Cancellation::default(),
			Instant::now() + Duration::from_secs(5),
			|_| async { panic!("must not replay a delivered code") },
		)
		.await;

		if reply.is_some() {
			assert!(result.is_ok());
		} else {
			assert!(matches!(result, Err(Error::Unavailable)));
		}

		assert!(request.await.expect("server completed").ends_with("code=once"));
	}
}

#[tokio::test]
async fn disabled_fallback_and_cancelled_resolution_do_not_send_a_second_post() {
	let mut config = config("http://127.0.0.1:0");
	let initial = system_proxy::client(&config, Some(Route::Direct)).expect("initial client");

	config.system_proxy_fallback = false;

	let result = system_proxy::exchange_with_route(
		&config,
		&initial,
		"code=once",
		&Cancellation::default(),
		Instant::now() + Duration::from_secs(5),
		|_| async { panic!("disabled resolver") },
	)
	.await;

	assert!(matches!(result, Err(Error::Unavailable)));

	config.system_proxy_fallback = true;

	let cancellation = Cancellation::default();
	let result = system_proxy::exchange_with_route(
		&config,
		&initial,
		"code=once",
		&cancellation,
		Instant::now() + Duration::from_secs(5),
		|_| async {
			cancellation.cancel();

			future::pending().await
		},
	)
	.await;

	assert!(matches!(result, Err(Error::Cancelled)));
}

#[tokio::test]
async fn a_response_timeout_never_replays_the_authorization_code() {
	const REQUEST_LINE: &[u8] = b"POST /oauth/token HTTP/1.1\r\n";

	let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
	let mut config = config(&format!("http://{}", listener.local_addr().expect("address")));

	config.http_timeout = Duration::from_secs(1);

	let initial = system_proxy::client(&config, Some(Route::Direct)).expect("client");
	let (sent, received) = oneshot::channel();
	let server = tokio::spawn(async move {
		let (mut socket, _) = listener.accept().await.expect("request");
		let mut bytes = [0; REQUEST_LINE.len()];

		socket.read_exact(&mut bytes).await.expect("complete POST request line");

		assert_eq!(&bytes, REQUEST_LINE);

		sent.send(()).expect("request witness");

		future::pending::<()>().await;
	});
	let result = system_proxy::exchange_with_route(
		&config,
		&initial,
		"code=once",
		&Cancellation::default(),
		Instant::now() + Duration::from_secs(5),
		|_| async { panic!("response timeout must not retry") },
	)
	.await;

	received.await.expect("POST was sent");

	assert!(matches!(result, Err(Error::Unavailable)));

	server.abort();
}

#[tokio::test]
async fn a_failed_fallback_is_terminal() {
	let config = config("http://127.0.0.1:0");
	let initial = system_proxy::client(&config, Some(Route::Direct)).expect("client");
	let resolutions = AtomicUsize::new(0);
	let result = system_proxy::exchange_with_route(
		&config,
		&initial,
		"code=once",
		&Cancellation::default(),
		Instant::now() + Duration::from_secs(5),
		|_| async {
			resolutions.fetch_add(1, Ordering::SeqCst);

			Ok(Route::Direct)
		},
	)
	.await;

	assert!(matches!(result, Err(Error::Unavailable)));
	assert_eq!(resolutions.load(Ordering::SeqCst), 1);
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
