//! Exact native item lookup for details, timeline rows and individual attachments.
use std::{collections::BTreeMap, time::Duration};

use serde_json::Value;
use tokio::time;

use crate::app_server_client::{AppServerClient, ClientError};

impl AppServerClient {
	/// Read one item's details, including command and tool output. Images can be deferred.
	pub async fn thread_read_item(
		&self,
		thread: &str,
		turn: &str,
		item: &str,
	) -> Result<Option<Value>, ClientError> {
		Ok(self.read_items(thread, turn, &[item], None).await?.remove(item))
	}

	/// Timeline rows need command output for line counts, but omit plain MCP text.
	pub async fn thread_read_display_items(
		&self,
		thread: &str,
		turn: &str,
		items: &[&str],
	) -> Result<BTreeMap<String, Value>, ClientError> {
		self.read_items(thread, turn, items, Some(serde_json::json!({"mcpToolCall":true}))).await
	}

	/// Read one attachment without loading other deferred images in the same item.
	pub async fn thread_read_media_item(
		&self,
		thread: &str,
		turn: &str,
		item: &str,
		index: u32,
	) -> Result<Option<Value>, ClientError> {
		let defer = serde_json::json!({"commandExecution":true,"mcpToolCall":true});
		let Some(mut native) =
			self.read_items(thread, turn, &[item], Some(defer)).await?.remove(item)
		else {
			return Ok(None);
		};

		// Codex may keep images inline, for example when its image store is on NFS.
		if let Some((part, field)) = image_part(&mut native, index)
			&& !part["imageRef"].is_null()
		{
			let reference = &part["imageRef"];

			if reference["turnId"] != turn
				|| reference["itemId"] != item
				|| reference["index"] != index
				|| reference.get("threadId").is_some_and(|id| id != thread)
				|| !part["fileId"].is_null()
				|| !part[field].is_null()
				|| (field == "result" && !reference["sourceKey"].is_null())
			{
				return Err(ClientError::InvalidFrame);
			}

			let mut params = serde_json::json!({
				"threadId":thread,"turnId":turn,"itemId":item,"index":index
			});

			// Codex counts attachment positions separately from content indices.
			if !reference["sourceKey"].is_null() {
				params["sourceKey"] = reference["sourceKey"].clone();
			}
			if !is_thread_image_read(&params) {
				return Err(ClientError::InvalidFrame);
			}

			let mut image = self.request("thread/images/read", params).await?;

			if image.as_object().is_none_or(|image| image.len() != 1)
				|| image[field].as_str().is_none_or(|data| {
					data.is_empty() || (field == "url" && !data.starts_with("data:image/"))
				}) {
				return Err(ClientError::InvalidFrame);
			}

			part[field] = image[field].take();
		}

		Ok(Some(native))
	}

	async fn read_items(
		&self,
		thread: &str,
		turn: &str,
		items: &[&str],
		defer_output: Option<Value>,
	) -> Result<BTreeMap<String, Value>, ClientError> {
		if !(1..=100).contains(&items.len())
			|| [thread, turn]
				.into_iter()
				.chain(items.iter().copied())
				.any(|id| id.is_empty() || id.len() > 512 || id.chars().any(char::is_control))
		{
			return Err(ClientError::InvalidFrame);
		}

		let mut params = serde_json::json!({
			"threadId":thread,"turnId":turn,"itemIds":items,"deferImages":true
		});
		let require_output = defer_output.is_none();

		if let Some(output) = defer_output {
			params["deferOutput"] = output;
		}

		let mut response =
			time::timeout(Duration::from_secs(20), self.request("thread/items/read", params))
				.await
				.map_err(|_| ClientError::Io)??;
		let mut found = BTreeMap::new();

		for entry in response["data"].as_array_mut().ok_or(ClientError::InvalidFrame)? {
			let id = entry["item"]["id"].as_str().ok_or(ClientError::InvalidFrame)?;

			if entry["turnId"] != turn
				|| (require_output && entry["outputDeferred"] == true)
				|| !items.contains(&id)
				|| found.insert(id.to_owned(), entry["item"].take()).is_some()
			{
				return Err(ClientError::InvalidFrame);
			}
		}

		Ok(found)
	}
}

/// Admit only a single saved image at an exact native content index.
pub fn is_thread_image_read(params: &Value) -> bool {
	let valid = |id: &Value, limit| {
		id.as_str().is_some_and(|id| {
			!id.is_empty() && id.len() <= limit && !id.chars().any(char::is_control)
		})
	};

	params.as_object().is_some_and(|params| {
		params.keys().all(|field| {
			matches!(field.as_str(), "threadId" | "turnId" | "itemId" | "index" | "sourceKey")
		})
	}) && ["threadId", "turnId", "itemId"].into_iter().all(|field| valid(&params[field], 512))
		&& params["index"].as_u64().is_some_and(|n| u32::try_from(n).is_ok())
		&& params.get("sourceKey").is_none_or(|key| valid(key, 4_096))
}

fn image_part(item: &mut Value, index: u32) -> Option<(&mut Value, &'static str)> {
	match item["type"].as_str()? {
		"userMessage" => {
			let part = item.get_mut("content")?.get_mut(index as usize)?;

			(part["type"] == "image").then_some((part, "url"))
		},
		"imageGeneration" if index == 0 => Some((item, "result")),
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use tokio::io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

	use crate::app_server_client::history_item::{self, AppServerClient, Value};

	#[test]
	fn image_read_admits_only_exact_coordinates_and_an_optional_native_key() {
		let mut params = serde_json::json!({
			"threadId":"thread","turnId":"turn","itemId":"item","index":2
		});

		assert!(history_item::is_thread_image_read(&params));

		params["sourceKey"] = serde_json::json!("upload:1");

		assert!(history_item::is_thread_image_read(&params));

		for (field, value) in [
			("threadId", serde_json::json!("")),
			("turnId", serde_json::json!("bad\nturn")),
			("itemId", serde_json::json!("x".repeat(513))),
			("sourceKey", serde_json::json!("x".repeat(4_097))),
			("sourceKey", Value::Null),
			("index", serde_json::json!(-1)),
			("index", serde_json::json!(u64::from(u32::MAX) + 1)),
			("url", serde_json::json!("https://example.invalid/image")),
			("path", serde_json::json!("/private/image")),
		] {
			let mut invalid = params.clone();

			invalid[field] = value;

			assert!(!history_item::is_thread_image_read(&invalid));
		}
	}

	#[tokio::test]
	async fn exact_item_uses_one_request_and_rejects_neighbors() {
		for (data, valid, found) in [
			(serde_json::json!([]), true, false),
			(
				serde_json::json!([{"turnId":"turn","item":{"id":"item","type":"fileChange"}}]),
				true,
				true,
			),
			(serde_json::json!([{"turnId":"other","item":{"id":"item"}}]), false, false),
			(serde_json::json!([{"turnId":"turn","item":{"id":"other"}}]), false, false),
			(
				serde_json::json!([{"turnId":"turn","outputDeferred":true,"item":{"id":"item","type":"commandExecution"}}]),
				false,
				false,
			),
			(
				serde_json::json!([{"turnId":"turn","item":{"id":"item"}},{"turnId":"turn","item":{"id":"item"}}]),
				false,
				false,
			),
		] {
			let (local, remote) = io::duplex(8_192);
			let (read, write) = io::split(local);
			let (client, _events) = AppServerClient::from_io(read, write);
			let server = tokio::spawn(async move {
				let (read, mut write) = io::split(remote);
				let mut lines = BufReader::new(read).lines();
				let request: Value =
					serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

				assert_eq!(request["method"], "thread/items/read");
				assert_eq!(
					request["params"],
					serde_json::json!({"threadId":"thread","turnId":"turn","itemIds":["item"],"deferImages":true})
				);

				write
					.write_all(
						format!(
							"{}\n",
							serde_json::json!({"id":request["id"],"result":{"data":data}})
						)
						.as_bytes(),
					)
					.await
					.unwrap();

				assert!(lines.next_line().await.unwrap().is_none());
			});
			let result = client.thread_read_item("thread", "turn", "item").await;

			assert_eq!(result.is_ok(), valid);

			if valid {
				assert_eq!(result.unwrap().is_some(), found);
			}

			client.close();
			server.await.unwrap();
		}
	}
}
