//! Native read receipts. Reading does not acknowledge a conversation.
use std::{
	collections::{BTreeMap, HashMap, HashSet},
	time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::time;

use crate::app_server_client::{AppServerClient, ClientError, HistoryGuard};

/// The first unread position in a durable native conversation.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum NativeUnreadPosition {
	/// An explicit unread mark, including an empty conversation.
	ThreadStart,
	/// The earliest unseen terminal result.
	Turn {
		/// Exact native turn identity.
		#[serde(rename = "turnId")]
		turn_id: String,
	},
}

/// A native receipt. Its revision has meaning only within this thread and source.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeReadState {
	/// Required nullable position; missing metadata must not mean read.
	#[serde(deserialize_with = "Option::deserialize")]
	pub first_unread: Option<NativeUnreadPosition>,
	/// Native compare-and-set token.
	pub revision: String,
}

// One connection observes only the bounded set of conversations in the current directory.
// Use local request order to discard stale pages. Native revisions have no ordering.
#[derive(Default)]
pub(super) struct ReadStates {
	order: u64,
	rows: HashMap<String, DirectoryEntry>,
}
impl ReadStates {
	fn next(&mut self) -> u64 {
		self.order = self.order.saturating_add(1);

		self.order
	}

	fn record(&mut self, order: u64, thread: &str, value: &Value) {
		if let Some(entry) = self.rows.get_mut(thread)
			&& order > entry.order
		{
			entry.order = order;
			entry.unread = parse_state(value)
				.ok()
				.and_then(|state| state.first_unread.map(|_| state.revision));
		}
	}

	pub(super) fn changed(&mut self, thread: &str, value: &Value) {
		let order = self.next();

		self.record(order, thread, value);
	}

	pub(super) fn clear(&mut self) {
		self.rows.clear();
	}
}

#[derive(Default)]
struct DirectoryEntry {
	order: u64,
	unread: Option<String>,
	title: Option<String>,
}

impl AppServerClient {
	/// Observe the current root bindings and return their confirmed unread revisions.
	/// A missing hint cannot authorize a mark or prove that a conversation was read.
	pub fn observe_unread_threads<'a>(
		&self,
		threads: impl Iterator<Item = &'a str>,
	) -> BTreeMap<String, String> {
		let threads: HashSet<_> = threads.filter(|id| valid_id(id)).collect();
		let Ok(mut states) = self.server_requests.read_states().lock() else {
			return BTreeMap::new();
		};

		states.rows.retain(|id, _| threads.contains(id.as_str()));

		let order = states.order;

		for id in threads {
			if !states.rows.contains_key(id) {
				states.rows.insert(id.to_owned(), DirectoryEntry { order, ..Default::default() });
			}
		}

		states
			.rows
			.iter()
			.filter_map(|(id, row)| row.unread.as_ref().map(|r| (id.clone(), r.clone())))
			.collect()
	}

	/// Display label from the existing bounded native list for this connection.
	pub fn observed_directory_title(&self, thread: &str) -> Option<String> {
		self.server_requests.read_states().lock().ok()?.rows.get(thread)?.title.clone()
	}

	pub(super) fn read_state_batch(&self) -> u64 {
		self.server_requests.read_states().lock().map_or(0, |mut states| states.next())
	}

	pub(super) fn observe_read_states(&self, order: u64, page: &Value, ids: &[&str]) {
		if let Ok(mut states) = self.server_requests.read_states().lock() {
			let rows = page["data"].as_array();

			for (i, &id) in ids.iter().enumerate() {
				if let Some(entry) = states.rows.get_mut(id)
					&& order > entry.order
					&& let Some(row) = rows.and_then(|r| r.get(i))
					&& row["id"] == id
				{
					entry.title = directory_title(row);
				}

				states.record(order, id, &page["readStates"][id]);
			}
		}
	}

	/// Read metadata without loading turns, starting a turn, or marking anything read.
	pub async fn thread_read_state(
		&self,
		thread: &str,
	) -> Result<Option<NativeReadState>, ClientError> {
		if !valid_id(thread) {
			return Err(ClientError::InvalidFrame);
		}

		let result = time::timeout(
			Duration::from_secs(20),
			self.request(
				"thread/read",
				serde_json::json!({"threadId":thread,"includeTurns":false}),
			),
		)
		.await
		.map_err(|_| ClientError::Io)??;

		if result["thread"]["id"] != thread {
			return Err(ClientError::InvalidFrame);
		}

		let Some(state) = result.get("readState").filter(|v| !v.is_null()) else {
			return Ok(None);
		};

		parse_state(state).map(Some)
	}

	/// Submit one revision-bound change. Conflicts and transport failures are never replayed.
	pub async fn update_thread_read_state(
		&self,
		thread: &str,
		revision: &str,
		read: bool,
		guard: HistoryGuard,
	) -> Result<NativeReadState, ClientError> {
		let params = serde_json::json!({"threadId":thread,"expectedRevision":revision,"operation":{"type":if read {"read"} else {"unread"}}});

		if !is_thread_read_state_update(&params) {
			return Err(ClientError::InvalidFrame);
		}

		let result = time::timeout(
			Duration::from_secs(20),
			self.request_with_history("thread/readState/update", params, guard),
		)
		.await
		.map_err(|_| ClientError::Io)??;

		parse_state(&result["readState"])
	}
}

/// Admit only explicit, revision-bound native receipt writes.
pub fn is_thread_read_state_update(value: &Value) -> bool {
	value.as_object().is_some_and(|v| v.len() == 3)
		&& value["threadId"].as_str().is_some_and(valid_id)
		&& value["expectedRevision"].as_str().is_some_and(valid_id)
		&& matches!(value["operation"]["type"].as_str(), Some("read" | "unread"))
		&& value["operation"].as_object().is_some_and(|v| v.len() == 1)
}

// Reuse the catalog entry while the service waits for a generated conversation name.
// Never publish the prompt as a native rename or show a credential in navigation.
fn directory_title(row: &Value) -> Option<String> {
	let name = row["name"]
		.as_str()
		.map(str::trim)
		.filter(|name| !matches!(*name, "" | "New Agent" | "Assistant" | "New conversation"));
	let text = name.or_else(|| row["preview"].as_str())?.trim();

	if text.is_empty() || decodex_core::contains_credential_material(text) {
		return None;
	}

	let line: String = text.lines().next()?.chars().filter(|c| !c.is_control()).take(64).collect();

	(!line.is_empty()).then_some(line)
}

fn valid_id(value: &str) -> bool {
	!value.is_empty() && value.len() <= 512 && !value.chars().any(char::is_control)
}

fn parse_state(value: &Value) -> Result<NativeReadState, ClientError> {
	let state = NativeReadState::deserialize(value).map_err(|_| ClientError::InvalidFrame)?;

	if !valid_id(&state.revision)
		|| matches!(&state.first_unread,Some(NativeUnreadPosition::Turn{turn_id}) if !valid_id(turn_id))
	{
		return Err(ClientError::InvalidFrame);
	}

	Ok(state)
}

#[cfg(test)]
mod tests {
	use std::collections::BTreeMap;

	use tokio::sync::mpsc;

	use crate::app_server_client::{AppServerClient, ServerEvent, read_state};

	#[test]
	fn missing_or_unknown_read_positions_never_mean_read() {
		for value in [
			serde_json::json!({"revision":"a"}),
			serde_json::json!({"revision":"a","firstUnread":{"type":"future"}}),
			serde_json::json!({"revision":"","firstUnread":null}),
		] {
			assert!(read_state::parse_state(&value).is_err());
		}

		assert!(
			read_state::parse_state(&serde_json::json!({"revision":"a","firstUnread":null}))
				.unwrap()
				.first_unread
				.is_none()
		);
	}

	#[tokio::test]
	async fn directory_read_states_share_the_list_and_ignore_late_pages() {
		let (incoming, input) = mpsc::channel(8);
		let (output, mut outgoing) = mpsc::channel(8);
		let (client, mut events) = AppServerClient::from_framed(1, input, output).unwrap();
		let directory = || client.observe_unread_threads(["venue", "menu", "guest"].into_iter());

		assert!(directory().is_empty());

		let ids = ["venue", "menu"].map(String::from).into_iter().collect();
		let list = client.observe_thread_archives(&ids);
		let reply = async {
			let request = outgoing.recv().await.unwrap();

			assert_eq!(request["method"], "thread/list");

			incoming
				.send(Ok(serde_json::json!({
					"method":"thread/readState/changed",
					"params":{"threadId":"venue","readState":{
						"revision":"a","firstUnread":{"type":"turn","turnId":"new"}
					}}
				})))
				.await
				.unwrap();
			incoming
				.send(Ok(serde_json::json!({
					"id":request["id"],
					"result":{"data":[{"id":"venue"},{"id":"menu","name":"New Agent","preview":"Two ocean books\nMore"}],"nextCursor":null,
						"readStates":{
							"venue":{"revision":"z","firstUnread":null},
							"menu":{"revision":"m","firstUnread":{"type":"threadStart"}},
							"guest":{"revision":"g","firstUnread":{"type":"threadStart"}}
						}
					}
				})))
				.await
				.unwrap();
		};
		let (observed, ()) = tokio::join!(list, reply);

		assert_eq!(observed.len(), 2);
		assert_eq!(client.observed_directory_title("menu").as_deref(), Some("Two ocean books"));
		assert!(matches!(events.recv().await, Some(ServerEvent::Notification { .. })));
		assert_eq!(
			directory(),
			BTreeMap::from([("venue".into(), "a".into()), ("menu".into(), "m".into())])
		);

		let earlier = client.read_state_batch();

		incoming
			.send(Ok(serde_json::json!({
				"method":"thread/readState/changed",
				"params":{"threadId":"menu","readState":{"revision":"n","firstUnread":null}}
			})))
			.await
			.unwrap();

		assert!(matches!(events.recv().await, Some(ServerEvent::Notification { .. })));

		client.observe_read_states(
			earlier,
			&serde_json::json!({
				"readStates":{"menu":{"revision":"m","firstUnread":{"type":"threadStart"}}}
			}),
			&["menu"],
		);

		assert_eq!(directory(), BTreeMap::from([("venue".into(), "a".into())]));
		assert!(outgoing.try_recv().is_err(), "listing and receiving notifications never write");

		client.close();

		assert!(directory().is_empty(), "the next connection must rehydrate its own hints");
	}

	#[tokio::test]
	async fn directory_read_states_require_valid_current_bindings() {
		let (_incoming, input) = mpsc::channel(1);
		let (output, _outgoing) = mpsc::channel(1);
		let (client, _events) = AppServerClient::from_framed(1, input, output).unwrap();
		let directory = || client.observe_unread_threads(["venue", "menu"].into_iter());
		let page = serde_json::json!({"readStates":{
			"venue":{"revision":"r1","firstUnread":{"type":"threadStart"}},
			"menu":{"revision":"r2","firstUnread":{"type":"future"}}
		}});

		assert!(directory().is_empty());

		let old = client.read_state_batch();

		client.observe_unread_threads(["replacement"].into_iter());

		assert!(directory().is_empty());

		client.observe_read_states(old, &page, &["venue", "menu"]);

		assert!(directory().is_empty(), "a removed binding cannot reuse an old response");

		client.observe_read_states(client.read_state_batch(), &page, &["venue", "menu"]);

		assert_eq!(directory(), BTreeMap::from([("venue".into(), "r1".into())]));

		client.observe_read_states(
			client.read_state_batch(),
			&serde_json::json!({"readStates":{}}),
			&["venue"],
		);

		assert!(directory().is_empty(), "ineligible rows have no native hint");
	}
}
