//! Exact-thread archive membership. Native thread/read has no archived field.
use std::{
	collections::{HashMap, HashSet},
	time::Duration,
};

use serde_json::{Map, Value};
use tokio::time;

use crate::app_server_client::{AppServerClient, ClientError};

/// Codex checks references in active and archived history before it deletes
/// a thread. Leave time for those scans and the host's final verification.
pub const THREAD_DELETE_TIMEOUT: Duration = Duration::from_secs(45);

// Codex thread/list applies includedThreadIds before pagination and accepts at most 100.
const ID_LIMIT: usize = 100;

/// Observed native list membership, never inferred from a path or error message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThreadArchiveState {
	/// Present only in the active list.
	Active,
	/// Present only in the archived list.
	Archived,
	/// Not found in either complete list. This does not prove deletion.
	NotFound,
	/// Appeared in both lists during inspection; another client may have moved it.
	Changed,
}

impl AppServerClient {
	/// Keep positive matches across page failures. A missing observation leaves
	/// the previous visibility unchanged until both lists and any attachment check finish.
	pub async fn observe_thread_archives(
		&self,
		threads: &HashSet<String>,
	) -> HashMap<String, ThreadArchiveState> {
		let mut pending: Vec<_> = threads.iter().map(String::as_str).collect();
		let mut observed = HashMap::new();

		pending.sort_unstable();

		for (archived, state) in
			[(false, ThreadArchiveState::Active), (true, ThreadArchiveState::Archived)]
		{
			let mut unlisted = Vec::new();

			for batch in pending.chunks(ID_LIMIT) {
				let result = self
					.visit_archive_catalog(batch, None, archived, |id| {
						observed.insert(id.to_owned(), state);
					})
					.await;

				if result.is_ok() {
					unlisted.extend(batch.iter().copied().filter(|id| !observed.contains_key(*id)));
				}
			}

			pending = unlisted;
		}

		// A Work parent can have a newer native revision. Group unlisted chats
		// only by the source Codex reports for each exact fork.
		let mut forks: HashMap<String, Vec<_>> = HashMap::new();

		for thread in pending {
			let metadata = match self.read_archive_metadata(thread).await {
				Err(ClientError::Remote(_)) => self.read_archive_metadata(thread).await,
				result => result,
			};

			match metadata {
				Ok((cwd, Some(parent))) => forks.entry(parent).or_default().push((thread, cwd)),
				Ok((_, None)) => {
					observed.insert(thread.to_owned(), ThreadArchiveState::NotFound);
				},
				Err(_) => {},
			}
		}
		for (parent, bindings) in forks {
			for batch in bindings.chunks(ID_LIMIT) {
				let ids: Vec<_> = batch.iter().map(|(thread, _)| *thread).collect();
				let Ok(states) = self.archive_states(&ids, Some(&parent)).await else { continue };

				for (thread, cwd) in batch {
					if let Ok(state) =
						self.confirm_archive_state(thread, cwd, Some(&parent), &states).await
					{
						observed.insert((*thread).to_owned(), state);
					}
				}
			}
		}

		observed
	}

	/// Inspect both lists with explicit provider/source filters and bounded pagination.
	/// An incomplete scan is an error, never evidence that a thread is absent.
	pub async fn thread_archive_state(
		&self,
		thread: &str,
	) -> Result<ThreadArchiveState, ClientError> {
		self.archive_state_for(thread, None).await
	}

	/// Observe a fork only through its exact native attachment source, including empty forks.
	pub async fn attached_thread_archive_state(
		&self,
		thread: &str,
		parent: &str,
	) -> Result<ThreadArchiveState, ClientError> {
		valid_id(parent)?;

		self.archive_state_for(thread, Some(parent)).await
	}

	async fn archive_state_for(
		&self,
		thread: &str,
		attached_to: Option<&str>,
	) -> Result<ThreadArchiveState, ClientError> {
		valid_id(thread)?;

		time::timeout(Duration::from_secs(8), async {
			let (cwd, parent) = self.read_archive_metadata(thread).await?;

			if attached_to.is_some_and(|source| parent.as_deref() != Some(source)) {
				return Err(ClientError::InvalidFrame);
			}

			let mut states = self.archive_states(&[thread], attached_to).await?;

			if states.is_empty() && attached_to.is_none() && parent.is_some() {
				states = self.archive_states(&[thread], parent.as_deref()).await?;
			}

			self.confirm_archive_state(thread, &cwd, parent.as_deref(), &states).await
		})
		.await
		.map_err(|_| ClientError::Io)?
	}

	// Exact mutations and attached chats require complete, non-conflicting membership.
	async fn archive_states(
		&self,
		threads: &[&str],
		attached_to: Option<&str>,
	) -> Result<HashMap<String, ThreadArchiveState>, ClientError> {
		let mut states = HashMap::new();

		for (archived, state) in
			[(true, ThreadArchiveState::Archived), (false, ThreadArchiveState::Active)]
		{
			self.visit_archive_catalog(threads, attached_to, archived, |id| {
				states
					.entry(id.to_owned())
					.and_modify(|s| *s = ThreadArchiveState::Changed)
					.or_insert(state);
			})
			.await?;
		}

		Ok(states)
	}

	async fn confirm_archive_state(
		&self,
		thread: &str,
		cwd: &str,
		parent: Option<&str>,
		states: &HashMap<String, ThreadArchiveState>,
	) -> Result<ThreadArchiveState, ClientError> {
		let (directory, source) = self.read_archive_metadata(thread).await?;

		if directory != cwd || source.as_deref() != parent {
			return Ok(ThreadArchiveState::Changed);
		}

		Ok(states.get(thread).copied().unwrap_or(ThreadArchiveState::NotFound))
	}

	async fn read_archive_thread(&self, thread: &str) -> Result<Value, ClientError> {
		let response = time::timeout(
			Duration::from_secs(8),
			self.thread_read(serde_json::json!({"threadId":thread,"includeTurns":false})),
		)
		.await
		.map_err(|_| ClientError::Io)??;

		if response["thread"]["id"].as_str() != Some(thread) {
			return Err(ClientError::InvalidFrame);
		}

		Ok(response)
	}

	async fn read_archive_metadata(
		&self,
		thread: &str,
	) -> Result<(String, Option<String>), ClientError> {
		let response = self.read_archive_thread(thread).await?;
		let cwd = response["thread"]["cwd"]
			.as_str()
			.filter(|cwd| !cwd.is_empty() && cwd.len() <= 16_384)
			.ok_or(ClientError::InvalidFrame)?;
		let parent = match &response["thread"]["forkedFromId"] {
			Value::Null => None,
			Value::String(parent) => {
				valid_id(parent)?;

				Some(parent.clone())
			},
			_ => return Err(ClientError::InvalidFrame),
		};

		Ok((cwd.to_owned(), parent))
	}

	async fn visit_archive_catalog(
		&self,
		threads: &[&str],
		attached_to: Option<&str>,
		archived: bool,
		mut observe: impl FnMut(&str),
	) -> Result<(), ClientError> {
		let mut remaining: HashSet<_> = threads.iter().copied().collect();
		let mut cursor: Option<String> = None;
		let mut cursors = HashSet::new();

		for id in threads {
			valid_id(id)?;
		}

		loop {
			let mut params = serde_json::json!({
				"includedThreadIds":threads, "archived":archived, "cursor":cursor,
				"limit":ID_LIMIT, "modelProviders":[], "useStateDbOnly":true,
				"sortKey":"updated_at",
				"sourceKinds":["cli","vscode","exec","appServer","subAgent","subAgentReview","subAgentCompact","subAgentThreadSpawn","subAgentOther","unknown"]
			});

			if let Some(parent) = attached_to {
				params["attachedToThreadId"] = Value::from(parent);
			}

			let receipt = self.read_state_batch();
			let page = time::timeout(Duration::from_secs(8), self.request("thread/list", params))
				.await
				.map_err(|_| ClientError::Io)??;
			let data = page["data"].as_array().ok_or(ClientError::InvalidFrame)?;

			if data.len() > remaining.len() {
				return Err(ClientError::InvalidFrame);
			}

			let mut page_ids = Vec::with_capacity(data.len());

			// An older server may ignore includedThreadIds. Reject unrelated or
			// repeated rows before publishing any observation from this page.
			for item in data {
				let id = item["id"].as_str().ok_or(ClientError::InvalidFrame)?;

				if !remaining.remove(id) {
					return Err(ClientError::InvalidFrame);
				}

				page_ids.push(id);
			}

			// A continuation must make progress, bounding the scan by the requested IDs.
			cursor = match page.get("nextCursor") {
				Some(Value::Null) => None,
				Some(Value::String(next))
					if !data.is_empty()
						&& !next.is_empty()
						&& next.len() <= 4_096
						&& cursors.insert(next.clone()) =>
					Some(next.clone()),
				_ => return Err(ClientError::InvalidFrame),
			};

			self.observe_read_states(receipt, &page, &page_ids);

			for id in page_ids {
				observe(id);
			}

			if cursor.is_none() || remaining.is_empty() {
				return Ok(());
			}
		}
	}

	/// Submit one explicit restore. Native unarchive is not idempotent: callers must
	/// inspect desired state before submission and reconcile it after uncertain replies.
	pub async fn thread_unarchive(&self, thread: &str) -> Result<(), ClientError> {
		valid_id(thread)?;

		let response = time::timeout(
			Duration::from_secs(8),
			self.request("thread/unarchive", serde_json::json!({"threadId":thread})),
		)
		.await
		.map_err(|_| ClientError::Io)??;

		if response["thread"]["id"].as_str() != Some(thread) {
			return Err(ClientError::InvalidFrame);
		}

		Ok(())
	}

	/// Reconcile an explicit deletion of a previously observed archived thread.
	/// Require the exact native missing-record response and two complete negative ID lookups.
	pub async fn archived_thread_absent(&self, thread: &str) -> Result<bool, ClientError> {
		valid_id(thread)?;

		// Ordinary lists omit attached chats. Only thread/read checks both live
		// and persisted records (including archived attachments) for this ID.
		match self.read_archive_thread(thread).await {
			Ok(_) => return Ok(false),
			Err(ClientError::Remote(error))
				if error.code == -32_600
					&& error.data.is_none()
					&& error.message == format!("thread not loaded: {thread}") => {},
			Err(error) => return Err(error),
		}

		for archived in [false, true] {
			let mut present = false;

			self.visit_archive_catalog(&[thread], None, archived, |_| present = true).await?;

			if present {
				return Ok(false);
			}
		}

		Ok(true)
	}

	/// Delete one native root and let Codex enforce descendant and ownership rules.
	pub async fn thread_delete(&self, thread: &str) -> Result<(), ClientError> {
		valid_id(thread)?;

		let response = time::timeout(
			THREAD_DELETE_TIMEOUT,
			self.request("thread/delete", serde_json::json!({"threadId":thread})),
		)
		.await
		.map_err(|_| ClientError::Io)??;

		if !response.as_object().is_some_and(Map::is_empty) {
			return Err(ClientError::InvalidFrame);
		}

		Ok(())
	}
}

fn valid_id(id: &str) -> Result<(), ClientError> {
	if id.is_empty() || id.len() > 512 || id.chars().any(char::is_control) {
		Err(ClientError::InvalidFrame)
	} else {
		Ok(())
	}
}

#[cfg(test)]
mod tests {
	use std::collections::{HashMap, HashSet};

	use tokio::{
		io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader},
		time,
	};

	use crate::app_server_client::archive::{
		AppServerClient, ClientError, ThreadArchiveState, Value,
	};

	fn page(ids: &[&str], next: Value) -> Value {
		serde_json::json!({"data":ids.iter().map(|id|serde_json::json!({"id":id})).collect::<Vec<_>>(),"nextCursor":next})
	}

	fn assert_catalog_request(request: &Value, archived: bool, ids: &[&str]) {
		assert_eq!(request["method"], "thread/list");

		let params = &request["params"];

		assert_eq!(params["includedThreadIds"], serde_json::json!(ids));
		assert_eq!(params["archived"], archived);
		assert_eq!(params["sortKey"], "updated_at");
		assert_eq!(params["useStateDbOnly"], true);
		assert_eq!(params["modelProviders"], serde_json::json!([]));
		assert_eq!(params["sourceKinds"].as_array().unwrap().len(), 10);
		assert_eq!(params["limit"], 100);
		assert!(params.get("projectId").is_none());
		assert!(params.get("cwd").is_none());
		assert!(params.get("attachedToThreadId").is_none());
	}

	#[tokio::test]
	async fn attached_archive_observation_uses_exact_source_and_keeps_failed_reads_unknown() {
		for (mode, expected) in [
			("attached", Some(ThreadArchiveState::Archived)),
			("unavailable list", None),
			("transient read error", Some(ThreadArchiveState::Archived)),
			("unavailable metadata", None),
			("source changed", Some(ThreadArchiveState::Changed)),
			("invalid source", None),
		] {
			let (local, remote) = io::duplex(65_536);
			let (r, w) = io::split(local);
			let (client, _events) = AppServerClient::from_io(r, w);
			let server = tokio::spawn(async move {
				let (r, mut w) = io::split(remote);
				let mut lines = BufReader::new(r).lines();
				let mut reads = 0;
				let mut checked_source = false;

				while let Some(line) = lines.next_line().await.unwrap() {
					let request: Value = serde_json::from_str(&line).unwrap();

					if request["method"] == "thread/list" {
						assert_eq!(
							request["params"]["includedThreadIds"],
							serde_json::json!(["fork"])
						);
						assert!(request["params"].get("cwd").is_none());
					}
					if request["method"] == "thread/read" {
						assert_eq!(request["params"]["threadId"], "fork");
						assert_eq!(request["params"]["includeTurns"], false);

						reads += 1;

						if mode == "unavailable metadata"
							|| mode == "transient read error" && reads == 1
						{
							w.write_all(
								format!(
									"{}\n",
									serde_json::json!({"id":request["id"],"error":{"code":-32_600,"message":"unavailable"}})
								)
								.as_bytes(),
							)
							.await
							.unwrap();

							continue;
						}
					}

					let result = match request["method"].as_str().unwrap() {
						"thread/read" => {
							let parent = match mode {
								"source changed" if checked_source => "other",
								"invalid source" => "",
								_ => "source",
							};

							serde_json::json!({"thread":{"id":"fork","cwd":"/workspace","forkedFromId":parent}})
						},
						"thread/list" =>
							if !request["params"]["attachedToThreadId"].is_null() {
								assert_eq!(request["params"]["attachedToThreadId"], "source");
								assert!(request["params"].get("ancestorThreadId").is_none());

								checked_source = true;

								if mode == "unavailable list" {
									return;
								}
								if request["params"]["archived"] == true {
									page(&["fork"], Value::Null)
								} else {
									page(&[], Value::Null)
								}
							} else {
								page(&[], Value::Null)
							},
						_ => panic!("unexpected mutation"),
					};

					w.write_all(
						format!("{}\n", serde_json::json!({"id":request["id"],"result":result}))
							.as_bytes(),
					)
					.await
					.unwrap();
				}
			});
			let observed = client.observe_thread_archives(&HashSet::from(["fork".into()])).await;

			assert_eq!(observed.get("fork").copied(), expected, "{mode}");

			client.close();
			server.await.unwrap();
		}
	}

	#[tokio::test]
	async fn attached_archive_checks_share_both_lists_only_within_a_verified_parent() {
		let (local, remote) = io::duplex(65_536);
		let (r, w) = io::split(local);
		let (client, _events) = AppServerClient::from_io(r, w);
		let ids = ["active", "archived", "changed", "other"];
		let server = tokio::spawn(async move {
			let (r, mut w) = io::split(remote);
			let mut lines = BufReader::new(r).lines();
			let mut reads = HashMap::new();
			let mut lists = HashSet::new();

			while let Some(line) = lines.next_line().await.unwrap() {
				let request: Value = serde_json::from_str(&line).unwrap();
				let params = &request["params"];
				let result = match request["method"].as_str().unwrap() {
					"thread/read" => {
						let id = params["threadId"].as_str().unwrap();
						let parent = if id == "other" { "source-b" } else { "source-a" };

						*reads.entry(id.to_owned()).or_insert(0) += 1;

						serde_json::json!({"thread":{"id":id,"cwd":"/workspace","forkedFromId":parent}})
					},
					"thread/list" => {
						let parent = params["attachedToThreadId"].as_str();
						let archived = params["archived"].as_bool().unwrap();

						assert!(lists.insert((parent.map(str::to_owned), archived)));

						match parent {
							None => {
								assert_catalog_request(&request, archived, &ids);

								page(&[], Value::Null)
							},
							Some("source-a") => {
								assert_eq!(
									params["includedThreadIds"],
									serde_json::json!(&ids[..3])
								);

								page(
									&[if archived { "archived" } else { "active" }, "changed"],
									Value::Null,
								)
							},
							Some("source-b") => {
								assert_eq!(
									params["includedThreadIds"],
									serde_json::json!(["other"])
								);

								page(&[], Value::Null)
							},
							_ => panic!("unexpected attachment source"),
						}
					},
					_ => panic!("unexpected mutation"),
				};
				let response = serde_json::json!({"id":request["id"],"result":result});

				w.write_all(format!("{response}\n").as_bytes()).await.unwrap();
			}

			assert_eq!(lists.len(), 6);
			assert_eq!(reads, HashMap::from(ids.map(|id| (id.to_owned(), 2))));
		});
		let observed = client.observe_thread_archives(&HashSet::from(ids.map(str::to_owned))).await;

		assert_eq!(
			observed,
			HashMap::from([
				("active".into(), ThreadArchiveState::Active),
				("archived".into(), ThreadArchiveState::Archived),
				("changed".into(), ThreadArchiveState::Changed),
				("other".into(), ThreadArchiveState::NotFound),
			])
		);

		client.close();
		server.await.unwrap();
	}

	async fn next_request(
		lines: &mut tokio::io::Lines<impl tokio::io::AsyncBufRead + Unpin>,
	) -> Value {
		serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap()
	}

	#[tokio::test]
	async fn observes_external_archive_and_restore_on_the_same_connection() {
		let (local, remote) = io::duplex(65_536);
		let (r, w) = io::split(local);
		let (client, _events) = AppServerClient::from_io(r, w);
		let server = tokio::spawn(async move {
			let (r, mut w) = io::split(remote);
			let mut lines = BufReader::new(r).lines();
			let all = ["root", "target"];

			for (archived, ids) in [
				(false, &all[..]),
				(false, &["root"][..]),
				(true, &["target"][..]),
				(false, &all[..]),
			] {
				let request = next_request(&mut lines).await;

				assert_catalog_request(
					&request,
					archived,
					if archived { &["target"] } else { &all },
				);

				let response = page(ids, Value::Null);

				w.write_all(
					format!("{}\n", serde_json::json!({"id":request["id"],"result":response}))
						.as_bytes(),
				)
				.await
				.unwrap();
			}
		});
		let threads = HashSet::from(["root".to_owned(), "target".to_owned()]);

		for expected in
			[ThreadArchiveState::Active, ThreadArchiveState::Archived, ThreadArchiveState::Active]
		{
			let observed = client.observe_thread_archives(&threads).await;

			assert_eq!(observed.get("root"), Some(&ThreadArchiveState::Active));
			assert_eq!(observed.get("target"), Some(&expected));
			assert_eq!(observed.len(), 2);
		}

		client.close();
		server.await.unwrap();
	}

	#[tokio::test]
	async fn progressing_archive_lists_confirm_absent_bindings_after_eight_seconds() {
		let (local, remote) = io::duplex(65_536);
		let (r, w) = io::split(local);
		let (client, _events) = AppServerClient::from_io(r, w);
		let server = tokio::spawn(async move {
			let (r, mut w) = io::split(remote);
			let mut lines = BufReader::new(r).lines();

			for (archived, ids, cursor, next) in [
				(false, vec!["active"], Value::Null, Value::Null),
				(true, vec!["archived"], Value::Null, serde_json::json!("last")),
				(true, vec![], serde_json::json!("last"), Value::Null),
			] {
				let request = next_request(&mut lines).await;

				assert_catalog_request(
					&request,
					archived,
					if archived {
						&["archived", "missing"]
					} else {
						&["active", "archived", "missing"]
					},
				);

				assert_eq!(request["params"]["cursor"], cursor);

				// Every page progresses within its deadline, but the catalog takes nine seconds.
				time::sleep(std::time::Duration::from_secs(3)).await;

				w.write_all(
					format!(
						"{}\n",
						serde_json::json!({"id":request["id"],"result":page(&ids, next)})
					)
					.as_bytes(),
				)
				.await
				.unwrap();
			}

			let request = next_request(&mut lines).await;

			assert_eq!(request["method"], "thread/read");
			assert_eq!(
				request["params"],
				serde_json::json!({"threadId":"missing","includeTurns":false})
			);

			let response = serde_json::json!({"id":request["id"],"result":{"thread":{"id":"missing","cwd":"/workspace"}}});

			w.write_all(format!("{response}\n").as_bytes()).await.unwrap();
		});
		let observed = client
			.observe_thread_archives(&HashSet::from([
				"active".into(),
				"archived".into(),
				"missing".into(),
			]))
			.await;

		assert_eq!(
			observed,
			HashMap::from([
				("active".into(), ThreadArchiveState::Active),
				("archived".into(), ThreadArchiveState::Archived),
				("missing".into(), ThreadArchiveState::NotFound),
			])
		);

		client.close();
		server.await.unwrap();
	}

	#[tokio::test]
	async fn failed_later_page_preserves_positive_observations_without_inferring_missing_state() {
		for second in [
			serde_json::json!({"data":null,"nextCursor":null}),
			page(&["missing"], serde_json::json!("next")),
			page(&["active"], Value::Null),
		] {
			let (local, remote) = io::duplex(65_536);
			let (r, w) = io::split(local);
			let (client, _events) = AppServerClient::from_io(r, w);
			let server = tokio::spawn(async move {
				let (r, mut w) = io::split(remote);
				let mut lines = BufReader::new(r).lines();

				for response in [page(&["active"], serde_json::json!("next")), second] {
					let request = next_request(&mut lines).await;

					assert_catalog_request(&request, false, &["active", "missing"]);

					w.write_all(
						format!("{}\n", serde_json::json!({"id":request["id"],"result":response}))
							.as_bytes(),
					)
					.await
					.unwrap();
				}
			});
			let observed = client
				.observe_thread_archives(&HashSet::from([
					"active".to_owned(),
					"missing".to_owned(),
				]))
				.await;

			assert_eq!(
				observed,
				HashMap::from([("active".to_owned(), ThreadArchiveState::Active)])
			);

			client.close();
			server.await.unwrap();
		}
	}

	#[tokio::test]
	async fn batches_active_then_only_unmatched_ids_across_large_archives() {
		let (local, remote) = io::duplex(65_536);
		let (r, w) = io::split(local);
		let (client, _events) = AppServerClient::from_io(r, w);
		let ids: Vec<_> = (0..10_301).map(|i| format!("thread-{i:05}")).collect();
		let threads: HashSet<_> = ids.iter().cloned().collect();
		let server = tokio::spawn(async move {
			let (r, mut w) = io::split(remote);
			let mut lines = BufReader::new(r).lines();
			let all: Vec<_> = ids.iter().map(String::as_str).collect();
			let archived: Vec<_> = all.iter().step_by(100).copied().collect();

			for (is_archive, scope) in [(false, &all), (true, &archived)] {
				for batch in scope.chunks(100) {
					let request = next_request(&mut lines).await;

					assert_catalog_request(&request, is_archive, batch);

					let matches = if is_archive { batch } else { &batch[1..] };
					let response =
						serde_json::json!({"id":request["id"],"result":page(matches, Value::Null)});

					w.write_all(format!("{response}\n").as_bytes()).await.unwrap();
				}
			}
		});
		let observed = client.observe_thread_archives(&threads).await;

		assert_eq!(observed.len(), threads.len());

		for id in threads {
			let expected = if id.ends_with("00") {
				ThreadArchiveState::Archived
			} else {
				ThreadArchiveState::Active
			};

			assert_eq!(observed[&id], expected);
		}

		client.close();
		server.await.unwrap();
	}

	#[tokio::test]
	async fn failed_batch_keeps_other_batches_and_never_falls_back_to_a_wide_scan() {
		let (local, remote) = io::duplex(65_536);
		let (r, w) = io::split(local);
		let (client, _events) = AppServerClient::from_io(r, w);
		let ids: Vec<_> = (0..101).map(|i| format!("thread-{i:03}")).collect();
		let threads = ids.iter().cloned().collect();
		let server = tokio::spawn(async move {
			let (r, mut w) = io::split(remote);
			let mut lines = BufReader::new(r).lines();
			let all: Vec<_> = ids.iter().map(String::as_str).collect();

			for (batch, matched) in
				[(&all[..100], &["thread-000", "foreign"][..]), (&all[100..], &all[100..])]
			{
				let request = next_request(&mut lines).await;

				assert_catalog_request(&request, false, batch);

				let response =
					serde_json::json!({"id":request["id"],"result":page(matched, Value::Null)});

				w.write_all(format!("{response}\n").as_bytes()).await.unwrap();
			}
		});

		assert_eq!(
			client.observe_thread_archives(&threads).await,
			HashMap::from([("thread-100".to_owned(), ThreadArchiveState::Active)])
		);

		client.close();
		server.await.unwrap();
	}

	async fn inspect(pages: Vec<Value>) -> Result<ThreadArchiveState, ClientError> {
		inspect_with_directories(pages, "/fixture", "/fixture").await
	}

	async fn inspect_with_directories(
		pages: Vec<Value>,
		before: &'static str,
		after: &'static str,
	) -> Result<ThreadArchiveState, ClientError> {
		let (local, remote) = io::duplex(65_536);
		let (r, w) = io::split(local);
		let (client, _events) = AppServerClient::from_io(r, w);
		let server = tokio::spawn(async move {
			let (r, mut w) = io::split(remote);
			let mut lines = BufReader::new(r).lines();
			let mut pages = std::collections::VecDeque::from(pages);
			let mut reads = 0;
			let mut lists = 0;

			while let Some(line) = lines.next_line().await.unwrap() {
				let request: Value = serde_json::from_str(&line).unwrap();
				let page = if request["method"] == "thread/read" {
					assert_eq!(request["params"]["threadId"], "target");
					assert_eq!(request["params"]["includeTurns"], false);

					reads += 1;

					serde_json::json!({"thread":{"id":"target","cwd":if reads==1 {before} else {after}}})
				} else {
					lists += 1;

					assert_catalog_request(&request, lists == 1, &["target"]);

					let Some(page) = pages.pop_front() else { break };

					page
				};

				w.write_all(
					format!("{}\n", serde_json::json!({"id":request["id"],"result":page}))
						.as_bytes(),
				)
				.await
				.unwrap();
			}
		});
		let result = client.thread_archive_state("target").await;

		client.close();
		server.await.unwrap();

		result
	}

	#[tokio::test]
	async fn moved_directory_is_not_reported_as_missing_or_active() {
		assert_eq!(
			inspect_with_directories(
				vec![page(&[], Value::Null), page(&["target"], Value::Null)],
				"/before",
				"/after"
			)
			.await
			.unwrap(),
			ThreadArchiveState::Changed
		);
	}

	#[tokio::test]
	async fn archive_membership_requires_positive_exact_identity_and_complete_absence() {
		for (a, b, want) in [
			(true, false, ThreadArchiveState::Archived),
			(false, true, ThreadArchiveState::Active),
			(false, false, ThreadArchiveState::NotFound),
			(true, true, ThreadArchiveState::Changed),
		] {
			let result = inspect(vec![
				page(if a { &["target"] } else { &[] }, Value::Null),
				page(if b { &["target"] } else { &[] }, Value::Null),
			])
			.await
			.unwrap();

			assert_eq!(result, want);
		}
	}

	#[tokio::test]
	async fn incomplete_and_malformed_lists_never_become_active_or_missing() {
		for pages in [
			vec![serde_json::json!({"data":[]})],
			vec![page(&[], serde_json::json!(""))],
			vec![page(&["target", "target"], Value::Null)],
			vec![page(&["foreign"], Value::Null)],
			vec![page(&[], serde_json::json!("no-progress"))],
			vec![
				page(&["target"], Value::Null),
				serde_json::json!({"data":null,"nextCursor":null}),
			],
		] {
			assert!(matches!(inspect(pages).await, Err(ClientError::InvalidFrame)));
		}

		assert!(matches!(inspect(vec![]).await, Err(ClientError::Closed)));
	}

	#[tokio::test]
	async fn unarchive_is_one_exact_mutation_and_rejects_a_foreign_reply() {
		let (local, remote) = io::duplex(65_536);
		let (r, w) = io::split(local);
		let (client, _events) = AppServerClient::from_io(r, w);
		let server = tokio::spawn(async move {
			let (r, mut w) = io::split(remote);
			let mut lines = BufReader::new(r).lines();
			let request: Value =
				serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

			assert_eq!(request["method"], "thread/unarchive");
			assert_eq!(request["params"], serde_json::json!({"threadId":"target"}));

			w.write_all(
				format!(
					"{}\n",
					serde_json::json!({"id":request["id"],"result":{"thread":{"id":"foreign"}}})
				)
				.as_bytes(),
			)
			.await
			.unwrap();
		});

		assert!(matches!(client.thread_unarchive("target").await, Err(ClientError::InvalidFrame)));

		server.await.unwrap();
	}

	#[tokio::test]
	async fn deletion_rejects_transient_or_mismatched_reads_before_checking_ordinary_lists() {
		for mut reply in [
			serde_json::json!({"result":{"thread":{"id":"other"}}}),
			serde_json::json!({"error":{"code":-32_600,"message":"unavailable"}}),
			serde_json::json!({"error":{"code":-32_600,"message":"thread not found"}}),
			serde_json::json!({"error":{"code":-32_600,"message":"thread not loaded: other"}}),
			serde_json::json!({"error":{"code":-32_600,"message":"thread not loaded: target (lookup failed)"}}),
			serde_json::json!({"error":{"code":-32_603,"message":"thread not loaded: target"}}),
			serde_json::json!({"error":{"code":-32_600,"message":"thread not loaded: target","data":{"reason":"serverShuttingDown"}}}),
		] {
			let (local, remote) = io::duplex(65_536);
			let (r, w) = io::split(local);
			let (client, _events) = AppServerClient::from_io(r, w);
			let server = tokio::spawn(async move {
				let (r, mut w) = io::split(remote);
				let mut lines = BufReader::new(r).lines();
				let read = next_request(&mut lines).await;

				assert_eq!(read["method"], "thread/read");

				reply["id"] = read["id"].clone();

				w.write_all(format!("{reply}\n").as_bytes()).await.unwrap();

				assert!(lines.next_line().await.unwrap().is_none());
			});

			assert!(matches!(
				client.archived_thread_absent("target").await,
				Err(ClientError::Remote(_) | ClientError::InvalidFrame)
			));

			client.close();
			server.await.unwrap();
		}
	}

	#[tokio::test]
	async fn deletion_requires_an_exact_missing_read_and_two_complete_negative_id_lookups() {
		let empty = page(&[], Value::Null);
		let present = page(&["target"], Value::Null);

		for (pages, expected) in [
			(vec![], Some(false)),
			(vec![present.clone()], Some(false)),
			(vec![empty.clone(), present], Some(false)),
			(vec![empty.clone(), page(&[], serde_json::json!("more"))], None),
			(vec![empty.clone(), page(&["foreign"], Value::Null)], None),
			(vec![empty.clone(), empty], Some(true)),
		] {
			let (local, remote) = io::duplex(65_536);
			let (r, w) = io::split(local);
			let (client, _events) = AppServerClient::from_io(r, w);
			let server = tokio::spawn(async move {
				let (r, mut w) = io::split(remote);
				let mut lines = BufReader::new(r).lines();
				let read = next_request(&mut lines).await;

				assert_eq!(read["method"], "thread/read");
				assert_eq!(
					read["params"],
					serde_json::json!({"threadId":"target","includeTurns":false})
				);

				let reply = if pages.is_empty() {
					serde_json::json!({"id":read["id"],"result":{"thread":{"id":"target"}}})
				} else {
					serde_json::json!({"id":read["id"],"error":{"code":-32_600,"message":"thread not loaded: target"}})
				};

				w.write_all(format!("{reply}\n").as_bytes()).await.unwrap();

				for (archived, response) in [false, true].into_iter().zip(pages) {
					let request = next_request(&mut lines).await;

					assert_catalog_request(&request, archived, &["target"]);

					let reply = serde_json::json!({"id":request["id"],"result":response});

					w.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
				}
			});

			assert_eq!(client.archived_thread_absent("target").await.ok(), expected);

			client.close();
			server.await.unwrap();
		}
	}

	#[tokio::test(start_paused = true)]
	async fn deletion_uses_native_empty_response_and_rejects_malformed_success() {
		for result in
			[serde_json::json!({}), serde_json::json!({"threadId":"foreign"}), Value::Null]
		{
			let (local, remote) = io::duplex(65_536);
			let (r, w) = io::split(local);
			let (client, _events) = AppServerClient::from_io(r, w);
			let expected = result.is_object() && result.as_object().unwrap().is_empty();
			let server = tokio::spawn(async move {
				let (r, mut w) = io::split(remote);
				let mut lines = BufReader::new(r).lines();
				let request: Value =
					serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

				assert_eq!(request["method"], "thread/delete");
				assert_eq!(request["params"], serde_json::json!({"threadId":"target"}));

				// A large history can take longer than the metadata read timeout.
				time::sleep(std::time::Duration::from_secs(20)).await;

				w.write_all(
					format!("{}\n", serde_json::json!({"id":request["id"],"result":result}))
						.as_bytes(),
				)
				.await
				.unwrap();
			});

			assert_eq!(client.thread_delete("target").await.is_ok(), expected);

			server.await.unwrap();
		}
	}
}
