//! Read exact turns or ordered streams of native history without resuming the thread.

use std::{
	collections::{HashSet, VecDeque},
	mem,
	time::Duration,
};

use serde_json::Value;
use tokio::time;

use crate::app_server_client::{AppServerClient, ClientError, MAX_FRAME_BYTES, transcript};

/// Keep sixteen 64 KiB native command outputs below the 8 MiB frame limit
/// even if JSON escapes each byte as six characters. Leave room for metadata.
pub const HISTORY_ITEM_PAGE_SIZE: usize = 16;

const MAX_PAGES: usize = 128;
const PAGE_SIZE: usize = 100;
const MAX_TURN_ITEMS: usize = MAX_PAGES * PAGE_SIZE;
const MAX_ITEM_PAGES: usize = MAX_TURN_ITEMS.div_ceil(HISTORY_ITEM_PAGE_SIZE);

/// Match an ordered item stream to native turn headers, including empty turns.
/// Callers impose a deadline on the complete read and can stop at a turn boundary.
pub struct ThreadMessageItems<'a> {
	client: &'a AppServerClient,
	thread: &'a str,
	newest_first: bool,
	pages: Pages,
	pending: VecDeque<Value>,
	more: bool,
}
impl ThreadMessageItems<'_> {
	async fn fetch(&mut self) -> Result<(), ClientError> {
		let mut page = self
			.client
			.request(
				"thread/items/list",
				serde_json::json!({
					"threadId":self.thread, "cursor":self.pages.cursor, "limit":HISTORY_ITEM_PAGE_SIZE,
					"sortDirection":if self.newest_first {"desc"} else {"asc"},
					"deferImages":true
				}),
			)
			.await?;

		if page["nextCursor"].as_str().is_some_and(|s| s.len() > 4_096) {
			return Err(ClientError::InvalidFrame);
		}

		self.more = self.pages.advance_cursor(&page)?;

		let rows =
			page.get_mut("data").and_then(Value::as_array_mut).ok_or(ClientError::InvalidFrame)?;

		if rows.len() > HISTORY_ITEM_PAGE_SIZE {
			return Err(ClientError::InvalidFrame);
		}

		self.pending = mem::take(rows).into();

		Ok(())
	}

	/// Keep full legacy turns inline. Hydrate paginated headers in native order.
	pub async fn load(&mut self, turn: &mut Value) -> Result<(), ClientError> {
		if turn["items"].is_array() && turn.get("itemsView").is_none_or(|view| view == "full") {
			return Ok(());
		}

		let id = turn["id"].as_str().ok_or(ClientError::InvalidFrame)?;

		turn["items"] = self.read_turn(id).await?;

		Ok(())
	}

	/// Supply turn IDs in the requested order. Items within each turn are chronological.
	pub async fn read_turn(&mut self, id: &str) -> Result<Value, ClientError> {
		if [self.thread, id].iter().any(|s| s.is_empty() || s.len() > 512) {
			return Err(ClientError::InvalidFrame);
		}

		// Only the current turn and a single bounded response are held in memory.
		let mut budget = MAX_FRAME_BYTES;
		// One extra page can be necessary to see that the next row belongs to another turn.
		let mut pages = MAX_ITEM_PAGES + 1;
		let mut items = Vec::new();
		let mut ids = HashSet::new();

		loop {
			while self.pending.is_empty() && self.more {
				pages = pages.checked_sub(1).ok_or(ClientError::CapacityExceeded)?;

				self.fetch().await?;
			}

			let Some(entry) = self.pending.front_mut() else { break };
			let turn = entry["turnId"]
				.as_str()
				.filter(|s| !s.is_empty() && s.len() <= 512)
				.ok_or(ClientError::InvalidFrame)?;

			if turn != id {
				break;
			}
			if items.len() >= MAX_TURN_ITEMS {
				return Err(ClientError::CapacityExceeded);
			}

			charge(entry, &mut budget)?;

			let item = entry["item"].take();
			let item_id =
				item["id"].as_str().filter(|s| !s.is_empty()).ok_or(ClientError::InvalidFrame)?;

			if !ids.insert(item_id.to_owned()) {
				return Err(ClientError::InvalidFrame);
			}

			items.push(item);
			self.pending.pop_front();
		}

		if self.newest_first {
			items.reverse();
		}

		Ok(Value::Array(items))
	}

	/// Unmatched rows after the last header indicate an unknown or out-of-order turn.
	pub fn finish(self) -> Result<(), ClientError> {
		if !self.pending.is_empty() {
			return Err(ClientError::InvalidFrame);
		}

		Ok(())
	}
}

#[derive(Default)]
struct Pages {
	cursor: Option<String>,
	seen: HashSet<String>,
	cursor_bytes: usize,
}
impl Pages {
	fn advance(&mut self, page: &Value) -> Result<bool, ClientError> {
		let more = self.advance_cursor(page)?;

		if self.seen.len() >= MAX_PAGES {
			return Err(ClientError::CapacityExceeded);
		}

		Ok(more)
	}

	// Streamed turns have separate page limits but share cursor-cycle detection.
	fn advance_cursor(&mut self, page: &Value) -> Result<bool, ClientError> {
		match page.get("nextCursor") {
			Some(Value::Null) => Ok(false),
			Some(Value::String(next)) if !next.is_empty() => {
				if !self.seen.insert(next.clone()) {
					return Err(ClientError::InvalidFrame);
				}

				self.cursor_bytes += next.len() + mem::size_of::<String>();

				if self.cursor_bytes > MAX_FRAME_BYTES {
					return Err(ClientError::CapacityExceeded);
				}

				self.cursor = Some(next.clone());

				Ok(true)
			},
			_ => Err(ClientError::InvalidFrame),
		}
	}
}

impl AppServerClient {
	/// Read ordered items across turns. Keep command and tool output, but defer image bytes.
	pub fn thread_message_items<'a>(
		&'a self,
		thread: &'a str,
		newest_first: bool,
	) -> ThreadMessageItems<'a> {
		ThreadMessageItems {
			client: self,
			thread,
			newest_first,
			pages: Pages::default(),
			pending: VecDeque::new(),
			more: true,
		}
	}

	/// Read one native page of recent task history without resuming or executing the thread.
	/// The caller must retain the exact thread identity when using the opaque next cursor.
	/// Oversized, incomplete, repeated-cursor, or mismatched responses are errors.
	pub async fn thread_history_page(
		&self,
		thread: &str,
		cursor: Option<&str>,
		limit: u32,
	) -> Result<Value, ClientError> {
		if !(1..=20).contains(&limit)
			|| thread.is_empty()
			|| thread.len() > 512
			|| cursor.is_some_and(|value| value.is_empty() || value.len() > 4_096)
		{
			return Err(ClientError::InvalidFrame);
		}

		time::timeout(Duration::from_secs(20), async {
			let metadata = self.thread_read(serde_json::json!({"threadId":thread})).await?;

			validate_thread(&metadata, thread)?;

			let page = self
				.request(
					"thread/turns/list",
					serde_json::json!({
						"threadId":thread,"cursor":cursor,"limit":limit,
						"sortDirection":"desc","itemsView":"full"
					}),
				)
				.await?;
			let mut budget = MAX_FRAME_BYTES;

			charge(&metadata, &mut budget)?;
			charge(&page, &mut budget)?;

			let turns = data(&page)?;

			if turns.len() > limit as usize {
				return Err(ClientError::InvalidFrame);
			}

			let mut ids = HashSet::new();

			for turn in turns {
				let id = turn["id"]
					.as_str()
					.filter(|id| !id.is_empty() && id.len() <= 512)
					.ok_or(ClientError::InvalidFrame)?;

				if !ids.insert(id)
					|| !turn["items"].is_array()
					|| turn.get("itemsView").is_some_and(|view| view.as_str() != Some("full"))
				{
					return Err(ClientError::InvalidFrame);
				}
			}

			match page.get("nextCursor") {
				Some(Value::Null) => {},
				Some(Value::String(next))
					if !next.is_empty() && next.len() <= 4_096 && Some(next.as_str()) != cursor => {},
				_ => return Err(ClientError::InvalidFrame),
			}

			Ok(
				serde_json::json!({"thread":metadata["thread"],"turns":turns,"nextCursor":page["nextCursor"]}),
			)
		})
		.await
		.map_err(|_| ClientError::Io)?
	}

	/// Read thread metadata and the requested turn only. Paginated threads use native
	/// turn/item pages; legacy threads retain their supported full-history read.
	/// Missing turns remain absent. Incomplete or mismatched pages return an error,
	/// never partial evidence represented as complete history.
	pub async fn thread_read_turn(&self, thread: &str, turn: &str) -> Result<Value, ClientError> {
		time::timeout(Duration::from_secs(60), self.read_turn_history(thread, turn))
			.await
			.map_err(|_| ClientError::Io)?
	}

	/// Read every item of one exact turn in native order, including earlier pages.
	pub async fn thread_read_turn_items(
		&self,
		thread: &str,
		turn: &str,
	) -> Result<Value, ClientError> {
		if [thread, turn].iter().any(|id| id.is_empty() || id.len() > 512) {
			return Err(ClientError::InvalidFrame);
		}

		time::timeout(Duration::from_secs(20), async {
			let mut budget = MAX_FRAME_BYTES;

			self.read_turn_items(thread, turn, &mut budget).await
		})
		.await
		.map_err(|_| ClientError::Io)?
	}

	/// Read turn headers newer than an exact baseline, in chronological order.
	/// Missing baselines and incomplete pages are errors, never empty recovery.
	pub async fn thread_turns_since(
		&self,
		thread: &str,
		baseline: Option<&str>,
	) -> Result<Vec<Value>, ClientError> {
		time::timeout(Duration::from_secs(60), self.turn_headers(thread, baseline, false))
			.await
			.map_err(|_| ClientError::Io)?
	}

	/// Export complete persisted conversation text in chronological order. This does not
	/// resume the thread. Incomplete history is an error, never a partial transcript.
	pub async fn thread_markdown_transcript(&self, thread: &str) -> Result<String, ClientError> {
		time::timeout(Duration::from_secs(60), async {
			let mut turns = self.turn_headers(thread, None, false).await?;
			let mut items = self.thread_message_items(thread, false);
			let mut budget = MAX_FRAME_BYTES;

			for turn in &mut turns {
				items.load(turn).await?;

				charge(turn, &mut budget)?;
			}

			items.finish()?;

			transcript::render(&turns)
		})
		.await
		.map_err(|_| ClientError::Io)?
	}

	/// Read only the latest turn identity for a new voice call's recovery baseline.
	pub async fn thread_latest_turn_id(&self, thread: &str) -> Result<Option<String>, ClientError> {
		let turns = time::timeout(Duration::from_secs(60), self.turn_headers(thread, None, true))
			.await
			.map_err(|_| ClientError::Io)??;

		Ok(turns.last().and_then(|turn| turn["id"].as_str()).map(str::to_owned))
	}

	/// Read the newest header on an already identified thread. Only the server
	/// knows which turn is active. A missing or malformed ID cannot authorize input.
	pub async fn thread_latest_turn_header(
		&self,
		thread: &str,
	) -> Result<Option<Value>, ClientError> {
		let page = self
			.request(
				"thread/turns/list",
				serde_json::json!({
					"threadId":thread,"cursor":null,"limit":1,
					"sortDirection":"desc","itemsView":"notLoaded"
				}),
			)
			.await?;

		match data(&page)?.as_slice() {
			[] if page["nextCursor"].is_null() => Ok(None),
			[turn] if turn["id"].as_str().is_some_and(|id| !id.is_empty() && id.len() <= 512) =>
				Ok(Some(turn.clone())),
			_ => Err(ClientError::InvalidFrame),
		}
	}

	async fn turn_headers(
		&self,
		thread: &str,
		baseline: Option<&str>,
		latest: bool,
	) -> Result<Vec<Value>, ClientError> {
		let history = self.read_history_metadata(thread).await?;

		match history.pointer("/thread/historyMode").and_then(Value::as_str) {
			Some("legacy") => {
				let turns = history
					.pointer("/thread/turns")
					.and_then(Value::as_array)
					.ok_or(ClientError::InvalidFrame)?;
				let mut ids = HashSet::new();

				for turn in turns {
					let id = turn["id"]
						.as_str()
						.filter(|id| !id.is_empty())
						.ok_or(ClientError::InvalidFrame)?;

					if !ids.insert(id) {
						return Err(ClientError::InvalidFrame);
					}
				}

				if latest {
					return Ok(turns.last().cloned().into_iter().collect());
				}

				let start = match baseline {
					Some(id) =>
						turns
							.iter()
							.position(|turn| turn["id"].as_str() == Some(id))
							.ok_or(ClientError::InvalidFrame)?
							+ 1,
					None => 0,
				};

				Ok(turns[start..].to_vec())
			},
			Some("paginated") if latest =>
				Ok(self.thread_latest_turn_header(thread).await?.into_iter().collect()),
			Some("paginated") => {
				let mut pages = Pages::default();
				let mut budget = MAX_FRAME_BYTES;
				let mut turns = Vec::new();
				let mut ids = HashSet::new();

				loop {
					let page = self.request("thread/turns/list", serde_json::json!({"threadId":thread,"cursor":pages.cursor,"limit":PAGE_SIZE,"sortDirection":"desc","itemsView":"notLoaded"})).await?;

					charge(&page, &mut budget)?;

					for turn in data(&page)? {
						let id = turn["id"]
							.as_str()
							.filter(|id| !id.is_empty())
							.ok_or(ClientError::InvalidFrame)?;

						if !ids.insert(id.to_owned()) {
							return Err(ClientError::InvalidFrame);
						}
						if Some(id) == baseline {
							turns.reverse();

							return Ok(turns);
						}

						turns.push(turn.clone());
					}

					if !pages.advance(&page)? {
						if baseline.is_some() {
							return Err(ClientError::InvalidFrame);
						}

						turns.reverse();

						return Ok(turns);
					}
				}
			},
			_ => Err(ClientError::InvalidFrame),
		}
	}

	/// Migration may change the mode between metadata and the legacy full read.
	/// Consumers must choose pagination from the returned response, not the first snapshot.
	async fn read_history_metadata(&self, thread: &str) -> Result<Value, ClientError> {
		let mut history = self.thread_read(serde_json::json!({"threadId":thread})).await?;

		validate_thread(&history, thread)?;

		let mode = history.pointer("/thread/historyMode");

		if mode == Some(&serde_json::json!("legacy")) {
			history = self
				.thread_read(serde_json::json!({"threadId":thread,"includeTurns":true}))
				.await?;

			validate_thread(&history, thread)?;
		}

		Ok(history)
	}

	async fn read_turn_history(&self, thread: &str, turn: &str) -> Result<Value, ClientError> {
		let mut history = self.read_history_metadata(thread).await?;
		let mode = history.pointer("/thread/historyMode");

		if mode == Some(&serde_json::json!("legacy")) {
			return Ok(history);
		}
		if mode != Some(&serde_json::json!("paginated")) {
			return Err(ClientError::InvalidFrame);
		}

		let mut budget = MAX_FRAME_BYTES;
		let mut pages = Pages::default();
		let mut selected = None;

		loop {
			let page = self
				.request(
					"thread/turns/list",
					serde_json::json!({
						"threadId":thread,"cursor":pages.cursor,"limit":PAGE_SIZE,
						"sortDirection":"desc","itemsView":"notLoaded"
					}),
				)
				.await?;

			charge(&page, &mut budget)?;

			let entries = data(&page)?;

			for entry in entries {
				let id = entry["id"].as_str().ok_or(ClientError::InvalidFrame)?;

				if id == turn {
					if selected.is_some() {
						return Err(ClientError::InvalidFrame);
					}

					selected = Some(entry.clone());
				}
			}

			if selected.is_some() || !pages.advance(&page)? {
				break;
			}
		}

		history["thread"]["turns"] = match selected {
			Some(mut selected) => {
				selected["items"] = self.read_turn_items(thread, turn, &mut budget).await?;
				selected["itemsView"] = serde_json::json!("full");

				serde_json::json!([selected])
			},
			None => serde_json::json!([]),
		};

		Ok(history)
	}

	async fn read_turn_items(
		&self,
		thread: &str,
		turn: &str,
		budget: &mut usize,
	) -> Result<Value, ClientError> {
		let mut pages = Pages::default();
		let mut items = Vec::new();
		let mut ids = HashSet::new();

		loop {
			let page = self
				.request(
					"thread/items/list",
					serde_json::json!({
						"threadId":thread,"turnId":turn,"cursor":pages.cursor,
					"limit":HISTORY_ITEM_PAGE_SIZE,"sortDirection":"asc"
					}),
				)
				.await?;

			charge(&page, budget)?;

			let rows = data(&page)?;

			if rows.len() > HISTORY_ITEM_PAGE_SIZE {
				return Err(ClientError::InvalidFrame);
			}

			for entry in rows {
				if entry["turnId"].as_str() != Some(turn) {
					return Err(ClientError::InvalidFrame);
				}

				let item = &entry["item"];
				let id = item["id"].as_str().ok_or(ClientError::InvalidFrame)?;

				if !ids.insert(id.to_owned()) {
					return Err(ClientError::InvalidFrame);
				}

				items.push(item.clone());
			}

			if !pages.advance_cursor(&page)? {
				return Ok(Value::Array(items));
			}
			if pages.seen.len() >= MAX_ITEM_PAGES {
				return Err(ClientError::CapacityExceeded);
			}
		}
	}
}

/// Follow the native display decision. A missing decision on a moderated answer
/// or an unsupported display version cannot authorize its text.
pub fn answer_is_visible(moderation: &Value) -> bool {
	let display = &moderation["display"];

	moderation.is_null()
		|| (display.is_null() && moderation["moderated"] == false)
		|| (display["version"] == 1 && display["mode"] == "show")
}

/// Keep the item identity and position even if Codex withholds its text.
pub fn assistant_text(item: &Value) -> Option<&str> {
	let text = item["text"].as_str()?;

	Some(if answer_is_visible(&item["moderation"]) { text } else { "" })
}

fn validate_thread(history: &Value, thread: &str) -> Result<(), ClientError> {
	if history.pointer("/thread/id").and_then(Value::as_str) != Some(thread) {
		return Err(ClientError::InvalidFrame);
	}

	Ok(())
}

fn data(page: &Value) -> Result<&Vec<Value>, ClientError> {
	page["data"].as_array().ok_or(ClientError::InvalidFrame)
}

fn charge(page: &Value, budget: &mut usize) -> Result<(), ClientError> {
	*budget = budget.checked_sub(page.to_string().len()).ok_or(ClientError::CapacityExceeded)?;

	Ok(())
}

#[cfg(test)]
mod tests {
	use tokio::{
		io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader},
		time,
	};

	use crate::app_server_client::history::{
		self, AppServerClient, ClientError, MAX_PAGES, Pages, Value,
	};

	fn metadata() -> Value {
		serde_json::json!({"thread":{"id":"thread/opaque","historyMode":"paginated","status":{"type":"idle"},"turns":[]}})
	}

	fn turn_page() -> Value {
		serde_json::json!({"data":[{"id":"target","status":"completed","items":[],"itemsView":"notLoaded"}],"nextCursor":null})
	}

	#[test]
	fn malformed_and_unbounded_pages_never_look_complete() {
		let mut pages = Pages::default();

		assert!(pages.advance(&serde_json::json!({})).is_err());
		assert!(pages.advance(&serde_json::json!({"nextCursor":42})).is_err());

		for index in 0..MAX_PAGES - 1 {
			assert!(pages.advance(&serde_json::json!({"nextCursor":index.to_string()})).unwrap());
		}

		assert!(matches!(
			pages.advance(&serde_json::json!({"nextCursor":"last"})),
			Err(ClientError::CapacityExceeded)
		));
		assert!(matches!(
			history::charge(&serde_json::json!({"data":["large"]}), &mut 1),
			Err(ClientError::CapacityExceeded)
		));
	}

	async fn read(pages: Vec<(&'static str, Value)>) -> (Result<Value, ClientError>, Vec<Value>) {
		run(pages, None).await
	}

	async fn run(
		pages: Vec<(&'static str, Value)>,
		mode: Option<Option<&str>>,
	) -> (Result<Value, ClientError>, Vec<Value>) {
		let (local, remote) = io::duplex(65_536);
		let (reader, writer) = io::split(local);
		let (client, _events) = AppServerClient::from_io(reader, writer);
		let server = tokio::spawn(async move {
			let (reader, mut writer) = io::split(remote);
			let mut lines = BufReader::new(reader).lines();
			let mut requests = Vec::new();

			for (method, response) in pages.into_iter().map(|(m, r)| (m.to_owned(), r)) {
				let request: Value =
					serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

				assert_eq!(request["method"], method);

				writer
					.write_all(
						format!("{}\n", serde_json::json!({"id":request["id"],"result":response}))
							.as_bytes(),
					)
					.await
					.unwrap();
				requests.push(request);
			}

			requests
		});
		let result = match mode {
			Some(Some("__page_test__")) =>
				client.thread_history_page("thread/opaque", Some("before"), 2).await,
			Some(Some("__stream_test__")) =>
				async {
					let mut items = client.thread_message_items("thread/opaque", false);

					items.read_turn("old").await?;
					items.read_turn("new").await?;
					items.finish()?;

					Ok(Value::Null)
				}
				.await,
			Some(Some("__export_test__")) =>
				client.thread_markdown_transcript("thread/opaque").await.map(Value::String),
			Some(Some("__latest_test__")) =>
				client.thread_latest_turn_id("thread/opaque").await.map(|id| serde_json::json!(id)),
			None => client.thread_read_turn("thread/opaque", "target").await,
			Some(baseline) =>
				client.thread_turns_since("thread/opaque", baseline).await.map(Value::Array),
		};

		(
			result,
			time::timeout(std::time::Duration::from_secs(2), server)
				.await
				.expect("history reader did not send the expected requests")
				.unwrap(),
		)
	}

	#[tokio::test]
	async fn markdown_export_reads_one_ordered_stream_across_turns_and_pages() {
		let (result, requests) = run(vec![
			("thread/read", metadata()),
			("thread/turns/list", serde_json::json!({"data":[{"id":"new","itemsView":"notLoaded"}],"nextCursor":"older"})),
			("thread/turns/list", serde_json::json!({"data":[{"id":"empty","itemsView":"notLoaded"},{"id":"old","itemsView":"notLoaded"}],"nextCursor":null})),
			("thread/items/list", serde_json::json!({"data":[
				{"turnId":"old","item":{"id":"a","type":"userMessage","content":[
					{"type":"text","text":"First question"},
					{"type":"image","imageRef":{"turnId":"old","itemId":"a","index":0}}
				]}}
			],"nextCursor":"next"})),
			("thread/items/list", serde_json::json!({"data":[
				{"turnId":"old","item":{"id":"b","type":"agentMessage","text":"First answer"}},
				{"turnId":"new","item":{"id":"c","type":"commandExecution","command":"wc notes","aggregatedOutput":"20 lines"}},
				{"turnId":"new","item":{"id":"d","type":"agentMessage","text":"Last answer"}}
			],"nextCursor":null})),
		], Some(Some("__export_test__"))).await;
		let result = result.unwrap();
		let text = result.as_str().unwrap();
		let question = text.find("First question").expect("exported first question");
		let first_answer = text.find("First answer").expect("exported first answer");
		let last_answer = text.find("Last answer").expect("exported last answer");

		assert!(question < first_answer);
		assert!(first_answer < last_answer);
		assert!(text.contains("[Image attachment]"));
		assert!(text.contains("wc notes\n20 lines"));
		assert_eq!(requests[2]["params"]["cursor"], "older");
		assert_eq!(requests[4]["params"]["cursor"], "next");

		for request in &requests[3..] {
			assert_eq!(request["params"]["sortDirection"], "asc");
			assert_eq!(request["params"]["deferImages"], true);
			assert!(request["params"].get("turnId").is_none());
			assert!(request["params"].get("deferOutput").is_none());
		}
	}

	#[tokio::test]
	async fn markdown_export_rejects_items_outside_the_listed_turns() {
		let (result, _) = run(
			vec![
				("thread/read", metadata()),
				(
					"thread/turns/list",
					serde_json::json!({"data":[{"id":"original","itemsView":"notLoaded"}],"nextCursor":null}),
				),
				(
					"thread/items/list",
					serde_json::json!({"data":[
				{"turnId":"original","item":{"id":"a","type":"agentMessage","text":"Original answer"}},
				{"turnId":"added","item":{"id":"b","type":"agentMessage","text":"Later answer"}}
			],"nextCursor":null}),
				),
			],
			Some(Some("__export_test__")),
		)
		.await;

		assert!(matches!(result, Err(ClientError::InvalidFrame)));
	}

	#[tokio::test]
	async fn ordered_item_pages_reject_unmatched_repeated_and_incomplete_rows() {
		let row = |turn: &str, id: &str| {
			serde_json::json!({
				"turnId":turn,"item":{"id":id,"type":"agentMessage","text":"Evidence"}
			})
		};
		let earlier = row("old", "a");
		let later = row("new", "b");
		let oversized: Vec<_> =
			(0..=history::HISTORY_ITEM_PAGE_SIZE).map(|n| row("new", &n.to_string())).collect();

		for page in [
			serde_json::json!({"data":[row("unknown", "c")],"nextCursor":null}),
			serde_json::json!({"data":[later,row("old", "c")],"nextCursor":null}),
			serde_json::json!({"data":[earlier],"nextCursor":null}),
			serde_json::json!({"data":[row("new", "")],"nextCursor":null}),
			serde_json::json!({"data":[later],"nextCursor":"again"}),
			serde_json::json!({"data":[later]}),
			serde_json::json!({"data":oversized,"nextCursor":null}),
		] {
			let (result, _) = run(
				vec![
					(
						"thread/items/list",
						serde_json::json!({"data":[earlier],"nextCursor":"again"}),
					),
					("thread/items/list", page),
				],
				Some(Some("__stream_test__")),
			)
			.await;

			assert!(matches!(result, Err(ClientError::InvalidFrame)));
		}
	}

	#[tokio::test]
	async fn escaped_command_output_across_two_turns_fits_the_native_transport() {
		// Codex caps durable command output at 64 KiB before JSON encoding.
		// Each turn fits, but 24 such outputs in a single reply would exceed 9 MiB.
		let output = "\0".repeat(64 * 1_024);
		let rows: Vec<_> = (0..24)
			.map(|i| {
				serde_json::json!({
					"turnId":if i < 12 {"old"} else {"new"},
					"item":{"id":i.to_string(),"type":"commandExecution","aggregatedOutput":output}
				})
			})
			.collect();
		let pages = rows
			.chunks(history::HISTORY_ITEM_PAGE_SIZE)
			.enumerate()
			.map(|(i, chunk)| {
				let next = (i == 0).then_some("second");

				("thread/items/list", serde_json::json!({"data":chunk,"nextCursor":next}))
			})
			.collect();
		let (result, requests) = run(pages, Some(Some("__stream_test__"))).await;

		result.unwrap();

		assert_eq!(requests.len(), 2);
		assert_eq!(requests[0]["params"]["limit"], history::HISTORY_ITEM_PAGE_SIZE);
		assert_eq!(requests[1]["params"]["cursor"], "second");
	}

	#[tokio::test]
	async fn smaller_stream_pages_keep_the_exact_turn_item_limit() {
		for next_turn in ["new", "old"] {
			let mut pages = Vec::new();

			for start in (0..history::MAX_TURN_ITEMS).step_by(history::HISTORY_ITEM_PAGE_SIZE) {
				let data = (start..start + history::HISTORY_ITEM_PAGE_SIZE)
					.map(|id| serde_json::json!({"turnId":"old","item":{"id":id.to_string()}}))
					.collect::<Vec<_>>();

				pages.push((
					"thread/items/list",
					serde_json::json!({"data":data,"nextCursor":start.to_string()}),
				));
			}

			pages.push((
				"thread/items/list",
				serde_json::json!({"data":[{"turnId":next_turn,"item":{"id":"last"}}],"nextCursor":null}),
			));

			let (result, _) = run(pages, Some(Some("__stream_test__"))).await;

			if next_turn == "new" {
				assert!(result.is_ok());
			} else {
				assert!(matches!(result, Err(ClientError::CapacityExceeded)));
			}
		}
	}

	#[tokio::test]
	async fn markdown_export_preserves_legacy_full_history() {
		let header =
			serde_json::json!({"thread":{"id":"thread/opaque","historyMode":"legacy","turns":[]}});
		let history = serde_json::json!({"thread":{"id":"thread/opaque","historyMode":"legacy","turns":[{"id":"one","items":[{"id":"a","type":"agentMessage","text":"Legacy **Markdown**"}]}]}});
		let (result, requests) = run(
			vec![("thread/read", header), ("thread/read", history)],
			Some(Some("__export_test__")),
		)
		.await;

		assert!(result.unwrap().as_str().unwrap().contains("Legacy **Markdown**"));
		assert_eq!(requests[1]["params"]["includeTurns"], true);
	}

	#[tokio::test]
	async fn task_page_preserves_native_items_and_uses_only_read_requests() {
		let turns = serde_json::json!([{"id":"recent","itemsView":"full","items":[
			{"id":"message","type":"agentMessage","text":"answer","phase":"final_answer"},
			{"id":"output","type":"functionCallOutput","output":"evidence"}
		]}]);
		let (result, requests) = run(
			vec![
				("thread/read", metadata()),
				("thread/turns/list", serde_json::json!({"data":turns,"nextCursor":"older"})),
			],
			Some(Some("__page_test__")),
		)
		.await;
		let page = result.unwrap();

		assert_eq!(page["turns"], turns);
		assert_eq!(page["nextCursor"], "older");
		assert_eq!(requests.len(), 2);
		assert_eq!(
			requests[1]["params"],
			serde_json::json!({"threadId":"thread/opaque",
			"cursor":"before","limit":2,"sortDirection":"desc","itemsView":"full"})
		);
	}

	#[tokio::test]
	async fn task_page_rejects_incomplete_or_ambiguous_native_pages() {
		let full = serde_json::json!({"id":"one","items":[],"itemsView":"full"});

		for page in [
			serde_json::json!({"data":[full.clone(),full.clone()],"nextCursor":null}),
			serde_json::json!({"data":[{"id":"one","items":[],"itemsView":"notLoaded"}],"nextCursor":null}),
			serde_json::json!({"data":[{"id":"one"}],"nextCursor":null}),
			serde_json::json!({"data":[full.clone()],"nextCursor":"before"}),
			serde_json::json!({"data":[full.clone()]}),
			serde_json::json!({"data":[full,{"id":"two","items":[]},{"id":"three","items":[]}],"nextCursor":null}),
		] {
			let (result, _) = run(
				vec![("thread/read", metadata()), ("thread/turns/list", page)],
				Some(Some("__page_test__")),
			)
			.await;

			assert!(matches!(result, Err(ClientError::InvalidFrame)));
		}
	}

	#[tokio::test]
	async fn task_page_rejects_wrong_thread_before_reading_turns() {
		let (result, requests) = run(
			vec![("thread/read", serde_json::json!({"thread":{"id":"another"}}))],
			Some(Some("__page_test__")),
		)
		.await;

		assert!(matches!(result, Err(ClientError::InvalidFrame)));
		assert_eq!(requests.len(), 1);
	}

	#[tokio::test]
	async fn paginated_history_preserves_mixed_image_references_and_detail() {
		let content = serde_json::json!([
			{"type":"text","text":"Compare these images"},
			{"type":"image","url":"data:image/png;base64,aW5saW5l","detail":"low"},
			{"type":"image","fileId":"file-opaque/second","detail":"original"},
			{"type":"image","url":"https://example.test/third.png","detail":"high"}
		]);
		let output = serde_json::json!({"id":"later-input","type":"userMessage","content":[
			{"type":"image","fileId":"file-later-input","detail":"original"}
		]});
		let (result, requests) = read(vec![
            ("thread/read", metadata()),
            ("thread/turns/list", turn_page()),
            ("thread/items/list", serde_json::json!({"data":[{"turnId":"target","item":{"id":"input-images","type":"userMessage","content":content}}],"nextCursor":"next-images"})),
            ("thread/items/list", serde_json::json!({"data":[{"turnId":"target","item":output}],"nextCursor":null})),
        ]).await;
		let history = result.unwrap();
		let items = history["thread"]["turns"][0]["items"].as_array().unwrap();

		assert_eq!(items.len(), 2);
		assert_eq!(items[0]["content"], content);
		assert_eq!(items[1], output);
		assert_eq!(requests[3]["params"]["cursor"], "next-images");
	}

	#[tokio::test]
	async fn exact_turn_and_all_item_pages_preserve_order_and_metadata() {
		let (result, requests) = read(vec![
			("thread/read", metadata()),
			("thread/turns/list", serde_json::json!({"data":[{"id":"other"}],"nextCursor":"turn cursor"})),
			("thread/turns/list", turn_page()),
			("thread/items/list", serde_json::json!({"data":[{"turnId":"target","item":{"id":"one","type":"agentMessage","text":"progress","phase":"commentary"}}],"nextCursor":"item cursor"})),
			("thread/items/list", serde_json::json!({"data":[{"turnId":"target","item":{"id":"two","type":"agentMessage","text":"done","phase":"final_answer","delivery":"async"}}],"nextCursor":null})),
		]).await;
		let history = result.unwrap();

		assert_eq!(history["thread"]["turns"].as_array().unwrap().len(), 1);
		assert_eq!(history["thread"]["turns"][0]["itemsView"], "full");
		assert_eq!(history["thread"]["turns"][0]["items"][1]["text"], "done");
		assert_eq!(history["thread"]["turns"][0]["items"][1]["delivery"], "async");
		assert_eq!(requests[2]["params"]["cursor"], "turn cursor");
		assert_eq!(requests[4]["params"]["cursor"], "item cursor");
		assert_eq!(requests[3]["params"]["turnId"], "target");
		assert!(requests.iter().all(|r| r["params"].get("includeTurns").is_none()));
	}

	#[tokio::test]
	async fn missing_turn_is_not_replaced_with_a_neighbor() {
		let (result, _) = read(vec![
			("thread/read", metadata()),
			("thread/turns/list", serde_json::json!({"data":[{"id":"other"}],"nextCursor":null})),
		])
		.await;

		assert_eq!(result.unwrap()["thread"]["turns"], serde_json::json!([]));
	}

	#[tokio::test]
	async fn repeated_cursor_and_cross_turn_items_are_rejected() {
		let page = serde_json::json!({"data":[],"nextCursor":"same"});
		let (result, _) = read(vec![
			("thread/read", metadata()),
			("thread/turns/list", page.clone()),
			("thread/turns/list", page),
		])
		.await;

		assert!(matches!(result, Err(ClientError::InvalidFrame)));

		let (result, _) = read(vec![
			("thread/read", metadata()),
			("thread/turns/list", turn_page()),
			(
				"thread/items/list",
				serde_json::json!({"data":[{"turnId":"other","item":{"id":"message"}}],"nextCursor":null}),
			),
		])
		.await;

		assert!(matches!(result, Err(ClientError::InvalidFrame)));
	}

	#[tokio::test]
	async fn legacy_migration_between_reads_uses_pages_instead_of_empty_history() {
		let legacy = serde_json::json!({"thread":{"id":"thread/opaque","historyMode":"legacy"}});
		let (result, requests) = read(vec![
			("thread/read", legacy.clone()),
			("thread/read", metadata()),
			("thread/turns/list", turn_page()),
			("thread/items/list", serde_json::json!({"data":[{"turnId":"target","item":{"id":"answer","type":"agentMessage","text":"preserved"}}],"nextCursor":null})),
		]).await;

		assert_eq!(result.unwrap()["thread"]["turns"][0]["items"][0]["text"], "preserved");
		assert_eq!(requests[1]["params"]["includeTurns"], true);

		let (result, _) = run(
			vec![
				("thread/read", legacy.clone()),
				("thread/read", metadata()),
				("thread/turns/list", turn_page()),
			],
			Some(None),
		)
		.await;

		assert_eq!(result.unwrap()[0]["id"], "target");

		for mode in ["future-format", "paginated"] {
			let response =
				serde_json::json!({"thread":{"id":"other","historyMode":mode,"turns":[]}});
			let (result, _) =
				read(vec![("thread/read", legacy.clone()), ("thread/read", response)]).await;

			assert!(matches!(result, Err(ClientError::InvalidFrame)));
		}

		let (result, _) = read(vec![
			("thread/read", legacy),
			(
				"thread/read",
				serde_json::json!({"thread":{"id":"thread/opaque","historyMode":"future-format","turns":[]}}),
			),
		])
		.await;

		assert!(matches!(result, Err(ClientError::InvalidFrame)));
	}

	#[tokio::test]
	async fn legacy_read_preserves_history_and_checks_thread_identity() {
		let history = serde_json::json!({"thread":{"id":"thread/opaque","historyMode":"legacy","turns":[{"id":"target"}]}});
		let (result, requests) =
			read(vec![("thread/read", history.clone()), ("thread/read", history.clone())]).await;

		assert_eq!(result.unwrap(), history);
		assert_eq!(requests[1]["params"]["includeTurns"], true);

		let (result, _) =
			read(vec![("thread/read", serde_json::json!({"thread":{"id":"other"}}))]).await;

		assert!(matches!(result, Err(ClientError::InvalidFrame)));
	}

	#[tokio::test]
	async fn recovery_pages_stop_at_exact_baseline_and_restore_chronological_order() {
		let (result, requests) = run(
			vec![
				("thread/read", metadata()),
				(
					"thread/turns/list",
					serde_json::json!({"data":[{"id":"newest","status":"completed"}],"nextCursor":"older"}),
				),
				(
					"thread/turns/list",
					serde_json::json!({"data":[{"id":"middle"},{"id":"baseline"},{"id":"old"}],"nextCursor":null}),
				),
			],
			Some(Some("baseline")),
		)
		.await;
		let turns = result.unwrap();

		assert_eq!(turns[0]["id"], "middle");
		assert_eq!(turns[1]["id"], "newest");
		assert_eq!(turns.as_array().unwrap().len(), 2);
		assert!(requests.iter().all(|r| r["params"].get("includeTurns").is_none()));
	}

	#[tokio::test]
	async fn recovery_rejects_missing_baseline_and_duplicate_turns() {
		for entries in
			[serde_json::json!([{"id":"new"}]), serde_json::json!([{"id":"new"},{"id":"new"}])]
		{
			let (result, _) = run(
				vec![
					("thread/read", metadata()),
					("thread/turns/list", serde_json::json!({"data":entries,"nextCursor":null})),
				],
				Some(Some("missing")),
			)
			.await;

			assert!(matches!(result, Err(ClientError::InvalidFrame)));
		}
	}

	#[tokio::test]
	async fn recovery_without_baseline_reads_all_pages_and_legacy_remains_supported() {
		let (result, _) = run(
			vec![
				("thread/read", metadata()),
				(
					"thread/turns/list",
					serde_json::json!({"data":[{"id":"two"},{"id":"one"}],"nextCursor":null}),
				),
			],
			Some(None),
		)
		.await;

		assert_eq!(result.unwrap(), serde_json::json!([{"id":"one"},{"id":"two"}]));

		let legacy = serde_json::json!({"thread":{"id":"thread/opaque","historyMode":"legacy","turns":[{"id":"baseline"},{"id":"new"}]}});
		let (result, _) = run(
			vec![("thread/read", legacy.clone()), ("thread/read", legacy)],
			Some(Some("baseline")),
		)
		.await;

		assert_eq!(result.unwrap(), serde_json::json!([{"id":"new"}]));
	}

	#[tokio::test]
	async fn voice_baseline_reads_only_latest_header_and_accepts_empty_thread() {
		for (data, expected) in [
			(serde_json::json!([{"id":"latest"}]), serde_json::json!("latest")),
			(serde_json::json!([]), Value::Null),
		] {
			let (result, requests) = run(
				vec![
					("thread/read", metadata()),
					("thread/turns/list", serde_json::json!({"data":data,"nextCursor":null})),
				],
				Some(Some("__latest_test__")),
			)
			.await;

			assert_eq!(result.unwrap(), expected);
			assert_eq!(requests[1]["params"]["limit"], 1);
			assert_eq!(requests[1]["params"]["itemsView"], "notLoaded");
			assert!(requests.iter().all(|r| r["params"].get("includeTurns").is_none()));
		}
	}
}
