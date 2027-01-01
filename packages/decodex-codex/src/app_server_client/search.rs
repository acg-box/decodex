//! Codex owns discovery, ordering and pagination. Only the final page is authoritative.

use std::{collections::HashMap, time::Duration};

use serde_json::Value;
use tokio::{
	sync::{mpsc, oneshot},
	time,
};

use crate::app_server_client::{AppServerClient, ClientError, Outbound, PendingReply, RequestId};

/// Optional batches for a native streaming search on this connection.
pub const SEARCH_PARTIAL_METHOD: &str = "thread/search/partial";

pub(super) const CANCEL: &str = "thread/search/stream/cancel";

impl AppServerClient {
	/// Deliver provisional batches only to this caller. Dropping the future cancels
	/// its exact request on the same connection, even during transport admission.
	pub async fn search_threads<F>(
		&self,
		params: Value,
		mut on_partial: impl FnMut(&[Value]) -> F,
	) -> Result<Value, ClientError>
	where
		F: Future<Output = ()>,
	{
		let (partials, mut batches) = mpsc::channel(4);
		let (reply, mut response) = oneshot::channel();
		let (written, receipt) = oneshot::channel();

		self.outbound
			.send(Outbound::Request {
				method: "thread/search/stream".into(),
				params,
				reply,
				guard: None,
				written: Some(written),
				partials: Some(partials),
			})
			.await
			.map_err(|_| ClientError::Closed)?;

		// Keep the original reply attached until native finishes. The cancellation
		// acknowledgement alone does not mean the search has stopped.
		let (mut deliver, mut page) = oneshot::channel();
		let client = self.clone();

		tokio::spawn(async move {
			tokio::select! {
				biased;

				result = &mut response => {
					let _ = deliver.send(result.unwrap_or(Err(ClientError::Closed)));
				}
				_ = deliver.closed() => {
					if let Ok(id) = receipt.await {
						let _ = time::timeout(Duration::from_secs(3), async {
							let cancel = client.request(CANCEL, serde_json::json!({"requestId": id}));

							tokio::join!(cancel, response)
						}).await;
					}
				}
			}
		});

		let progress = async {
			while let Some(rows) = batches.recv().await {
				on_partial(&rows).await;
			}
		};

		tokio::select! {
			biased;

			result = &mut page => result,
			() = progress => page.await,
		}
		.unwrap_or(Err(ClientError::Closed))
	}
}

pub(super) fn route(mut frame: Value, pending: &HashMap<RequestId, PendingReply>) {
	let Some(params) = frame.get_mut("params") else { return };
	let Some(id) = params["requestId"].as_i64() else { return };
	let Some(tx) = pending.get(&RequestId::Number(id)).and_then(|p| p.partials.as_ref()) else {
		return;
	};

	// Like the native sender, drop advisory batches under pressure.
	if let Value::Array(rows) = params["data"].take()
		&& !rows.is_empty()
	{
		let _ = tx.try_send(rows);
	}
}

#[cfg(test)]
mod tests {
	use std::future;

	use tokio::{
		sync::mpsc,
		time::{self, Duration},
	};

	use crate::app_server_client::{
		ClientError, MAX_PENDING_REQUESTS,
		search::{AppServerClient, SEARCH_PARTIAL_METHOD},
	};

	#[tokio::test]
	async fn cancellation_and_progress_belong_only_to_their_search() {
		let (wire, frames) = mpsc::channel(16);
		let (outbound, mut sent) = mpsc::channel(8);
		let (client, mut events) = AppServerClient::from_framed(41, frames, outbound).unwrap();
		let (seen, mut received) = mpsc::unbounded_channel();
		let search = |term: &'static str| {
			let client = client.clone();
			let seen = seen.clone();

			tokio::spawn(async move {
				client
					.search_threads(serde_json::json!({"searchTerm":term}), |batch| {
						seen.send((term, batch[0]["snippet"].clone())).unwrap();

						async {}
					})
					.await
			})
		};
		let one = search("invoices");
		let first = sent.recv().await.unwrap();
		let two = search("museum");
		let second = sent.recv().await.unwrap();

		assert_eq!(first["method"], "thread/search/stream");
		assert_eq!(first["id"], 41);
		assert_eq!(second["id"], 42);

		let batch = |id, text| {
			Ok(serde_json::json!({"method":SEARCH_PARTIAL_METHOD,
			"params":{"requestId":id,"data":[{"snippet":text}]}}))
		};

		wire.send(batch(43, "unknown")).await.unwrap();
		wire.send(batch(42, "provisional")).await.unwrap();
		wire.send(batch(41, "other")).await.unwrap();

		let mut hits = [received.recv().await.unwrap(), received.recv().await.unwrap()];

		hits.sort_by_key(|h| h.0);

		assert_eq!(
			hits,
			[
				("invoices", serde_json::json!("other")),
				("museum", serde_json::json!("provisional"))
			]
		);

		one.abort();

		assert!(one.await.unwrap_err().is_cancelled());

		let cancel = time::timeout(Duration::from_secs(1), sent.recv()).await.unwrap().unwrap();

		assert_eq!(
			cancel,
			serde_json::json!({"id":43,"method":"thread/search/stream/cancel","params":{"requestId":41}})
		);

		wire.send(Ok(serde_json::json!({"id":43,"result":{}}))).await.unwrap();
		wire.send(Ok(serde_json::json!({"id":41,"error":{"code":-32_600,"message":"cancelled"}})))
			.await
			.unwrap();

		let page = serde_json::json!({"data":[{"snippet":"final"}],"nextCursor":"native"});

		wire.send(Ok(serde_json::json!({"id":42,"result":page}))).await.unwrap();

		assert_eq!(two.await.unwrap().unwrap(), page);

		wire.send(batch(42, "late")).await.unwrap();

		// A subsequent response proves that the late frame passed through the router.
		let (read, ()) =
			tokio::join!(client.request("thread/list", serde_json::json!({})), async {
				assert_eq!(sent.recv().await.unwrap()["method"], "thread/list");

				wire.send(Ok(serde_json::json!({"id":44,"result":{}}))).await.unwrap();
			});

		read.unwrap();

		assert!(events.try_recv().is_err());
		assert!(received.try_recv().is_err());
		assert!(sent.try_recv().is_err());
	}

	#[tokio::test]
	async fn unrelated_requests_cannot_take_the_slot_needed_to_stop_a_scan() {
		let (_wire, frames) = mpsc::channel(4);
		let (outbound, mut sent) = mpsc::channel(4);
		let (client, _events) = AppServerClient::from_framed(1, frames, outbound).unwrap();
		let reader = client.clone();
		let search = tokio::spawn(async move {
			reader.search_threads(serde_json::json!({"searchTerm":"exhibit"}), |_| async {}).await
		});
		let original = sent.recv().await.unwrap();
		let mut pending = tokio::task::JoinSet::new();

		for _ in 2..MAX_PENDING_REQUESTS {
			let reader = client.clone();

			pending.spawn(async move { reader.thread_read(serde_json::json!({})).await });
			sent.recv().await.unwrap();
		}

		assert!(matches!(
			client.thread_read(serde_json::json!({})).await,
			Err(ClientError::RequestQueueFull)
		));

		search.abort();

		assert!(search.await.unwrap_err().is_cancelled());

		let cancel = time::timeout(Duration::from_secs(1), sent.recv()).await.unwrap().unwrap();

		assert_eq!(cancel["method"], super::CANCEL);
		assert_eq!(cancel["params"]["requestId"], original["id"]);

		client.shutdown().await.unwrap();
	}

	#[tokio::test]
	async fn final_page_does_not_wait_for_busy_progress_or_drop_a_turn_notification() {
		let (wire, frames) = mpsc::channel(64);
		let (outbound, mut sent) = mpsc::channel(4);
		let (client, mut events) = AppServerClient::from_framed(7, frames, outbound).unwrap();
		let (started, mut progress) = mpsc::channel(1);
		let future = tokio::spawn(async move {
			client
				.search_threads(serde_json::json!({"searchTerm":"museum"}), |_| {
					started.try_send(()).unwrap();

					future::pending()
				})
				.await
		});

		assert_eq!(sent.recv().await.unwrap()["id"], 7);

		for _ in 0..32 {
			wire.send(Ok(
				serde_json::json!({"method":SEARCH_PARTIAL_METHOD,"params":{"requestId":7,"data":[{}]}}),
			))
			.await
			.unwrap();
		}

		progress.recv().await.unwrap();
		wire.send(Ok(
			serde_json::json!({"method":"turn/completed","params":{"threadId":"unrelated","turn":{"id":"done"}}}),
		))
		.await
		.unwrap();
		wire.send(Ok(serde_json::json!({"id":7,"result":{"data":[],"nextCursor":null}})))
			.await
			.unwrap();

		let end = time::timeout(Duration::from_secs(1), future).await.unwrap().unwrap().unwrap();

		assert_eq!(end["data"], serde_json::json!([]));
		assert!(
			matches!(events.recv().await, Some(super::super::ServerEvent::Notification {method,..}) if method == "turn/completed")
		);
	}
}
