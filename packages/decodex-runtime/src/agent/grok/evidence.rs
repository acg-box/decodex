//! Keep the last response separate from the previous turns in ACP session/load.
//! Never retain thoughts or pass through arbitrary tool output and metadata.
use std::{
	collections::{BTreeSet, HashMap},
	sync::LazyLock,
};

use agent_client_protocol::v1::schema::{
	ContentBlock, SessionId, SessionNotification, SessionUpdate, ToolCall, ToolCallId,
	ToolCallStatus,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use regex::{Captures, Regex};
use reqwest::Url;
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use decodex_database::GrokKind;

#[derive(Default)]
pub(super) struct Evidence {
	session: Option<SessionId>,
	prior: String,
	input: String,
	answer: String,
	calls: HashMap<ToolCallId, ToolCall>,
	invalid: bool,
}
impl Evidence {
	pub fn observe(&mut self, notification: SessionNotification) {
		let id = self.session.get_or_insert_with(|| notification.session_id.clone());

		if *id != notification.session_id {
			self.invalid = true;

			return;
		}

		match notification.update {
			SessionUpdate::AgentMessageChunk(chunk) => {
				if let ContentBlock::Text(text) = chunk.content {
					self.answer.push_str(&text.text);
				}
			},
			SessionUpdate::UserMessageChunk(chunk) => {
				if !self.answer.is_empty() || !self.calls.is_empty() {
					self.prior = digest(&self.prior, &self.input);

					self.input.clear();
					self.answer.clear();
					self.calls.clear();
				}

				if let ContentBlock::Text(text) = chunk.content {
					self.input.push_str(&text.text);
				} else {
					self.invalid = true;
				}
			},
			SessionUpdate::ToolCall(call) => {
				// Earlier text is progress, not the answer after this tool.
				self.answer.clear();
				self.calls.insert(call.tool_call_id.clone(), call);
			},
			SessionUpdate::ToolCallUpdate(update) => {
				if let Some(call) = self.calls.get_mut(&update.tool_call_id) {
					call.update(update.fields);

					if let Some(meta) = update.meta {
						call.meta.get_or_insert_default().extend(meta);
					}
				}
			},
			_ => {},
		}
	}

	pub fn verify(&self, id: &SessionId, expected: &str) -> Result<(), &'static str> {
		if self.invalid
			|| self.session.as_ref() != Some(id)
			|| self.input.is_empty()
			|| digest(&self.prior, &self.input) != expected
		{
			return Err("Grok history has changed or is incomplete. Start a new request.");
		}

		Ok(())
	}

	pub fn result(&self, id: &SessionId, kind: GrokKind) -> Result<Value, &'static str> {
		if self.invalid || self.session.as_ref() != Some(id) {
			return Err("Grok did not return the requested session.");
		}

		let mut sources = BTreeSet::<String>::new();
		let allowed = match kind {
			GrokKind::XSearch => Some("x_search"),
			GrokKind::Research => Some("web_search"),
			GrokKind::Analysis => None,
		};

		for call in self.calls.values() {
			let Some(tool) = call.meta.as_ref().and_then(|m| m.get("x.ai/tool")) else {
				return Err("Grok returned an unidentified tool.");
			};
			let name = tool["name"].as_str();

			if tool["namespace"] != "grok_build"
				|| name.is_none()
				|| (name != Some("search_tool") && name != allowed)
			{
				return Err("Grok used a tool outside the approved scope.");
			}
			if name == allowed
				&& call.status == ToolCallStatus::Completed
				&& let Some(output) = &call.raw_output
			{
				let links =
					output["citations"].as_array().into_iter().flatten().filter_map(Value::as_str);

				match kind {
					GrokKind::XSearch =>
						sources.extend(links.filter(|s| post_url(s)).map(str::to_owned)),
					GrokKind::Research => {
						sources.extend(links.filter(|s| public_url(s)).map(str::to_owned));

						if let Some(content) = output["content"].as_str() {
							web_sources(content, &mut sources);
						}
					},
					GrokKind::Analysis => {},
				}
			}
		}

		let mut result = serde_json::json!({});
		let answer = self.answer.trim();
		let answer = if allowed.is_some() {
			if sources.is_empty() {
				return Err("Grok returned no verifiable sources. Do not cite an unverified link.");
			}

			let field = if kind == GrokKind::XSearch { "posts" } else { "sources" };
			let (summary, references) = with_references(answer, &mut sources);

			result[field] = serde_json::json!(references);

			summary
		} else {
			answer.to_owned()
		};

		if !answer.is_empty()
			&& answer.len() <= 16_384
			&& !decodex_core::contains_credential_material(&answer)
			&& !answer.contains("://")
			&& !answer.to_ascii_lowercase().contains("x.com/")
		{
			result["summary"] = serde_json::json!(answer);
		} else if kind == GrokKind::Analysis {
			return Err("Grok did not return a usable assessment.");
		}

		Ok(result)
	}
}

pub(super) fn digest(previous: &str, prompt: &str) -> String {
	let mut hash = Sha256::new();

	hash.update(previous);
	hash.update(prompt.as_bytes());

	URL_SAFE_NO_PAD.encode(hash.finalize())
}

// The native search is the only source of links. A generated URL can point to a
// verified source by number, but it cannot add a new destination or erase the prose.
fn with_references(answer: &str, sources: &mut BTreeSet<String>) -> (String, Vec<String>) {
	static LINK: LazyLock<Regex> = LazyLock::new(|| {
		Regex::new(r#"(?i)(?:[a-z][a-z0-9+.-]*://|(?:www\.)?(?:x|twitter)\.com/|www\.)[^\s<>"'`\[\]()，。、；！？：）】]+"#)
            .expect("valid reference pattern")
	});

	let mut cited = Vec::<String>::new();
	let summary = LINK.replace_all(answer, |m: &Captures<'_>| {
		let link = m[0].trim_end_matches(['.', ',', ';', ':', '!', '?']);

		if let Some(index) = cited.iter().position(|url| url == link) {
			return format!("[{}]", index + 1);
		}

		if cited.len() < 20
			&& let Some(url) = sources.take(link)
		{
			cited.push(url);

			return format!("[{}]", cited.len());
		}

		String::new()
	});

	cited.extend(sources.iter().take(20 - cited.len()).cloned());

	(summary.trim().to_owned(), cited)
}

// Grok Build may leave citations empty and return the web_search links as
// a numbered Markdown list. Read only the first link of each result. Neither
// snippets nor generated assistant text can supply additional destinations.
fn web_sources(content: &str, sources: &mut BTreeSet<String>) {
	let Some(list) = content.trim_start().strip_prefix("Links:\n") else { return };
	let mut events = Parser::new(list);
	let mut result = false;

	if !matches!(events.next(), Some(Event::Start(Tag::List(Some(1))))) {
		return;
	}

	for event in events {
		match event {
			Event::End(TagEnd::List(_)) | Event::Start(Tag::List(_)) => break,
			Event::Start(Tag::Item) => result = true,
			Event::Start(Tag::Link { dest_url, .. }) if result && public_url(&dest_url) => {
				sources.insert(dest_url.into_string());

				result = false;
			},
			Event::Start(Tag::Paragraph) => {},
			_ => result = false,
		}
	}
}

fn public_url(link: &str) -> bool {
	link.len() <= 2_048
		&& !link.chars().any(char::is_whitespace)
		&& Url::parse(link).is_ok_and(|url| {
			matches!(url.scheme(), "https" | "http")
				&& url.username().is_empty()
				&& url.password().is_none()
				&& url.domain().is_some_and(|domain| {
					domain.contains('.')
						&& !domain.ends_with(".local")
						&& !domain.ends_with(".localhost")
				})
		})
		&& !decodex_core::contains_credential_material(link)
}

fn post_url(url: &str) -> bool {
	let Some(path) = url.strip_prefix("https://x.com/") else { return false };
	let Some((author, id)) = path.split_once("/status/") else { return false };

	(1..=15).contains(&author.len())
		&& author.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
		&& !id.is_empty()
		&& id.bytes().all(|b| b.is_ascii_digit())
		&& id.parse::<u64>().is_ok_and(|n| n > 0)
}

#[cfg(test)]
mod tests {
	use std::collections::BTreeSet;

	use crate::agent::grok::evidence;

	#[test]
	fn inline_links_keep_the_findings_but_only_native_sources_can_be_cited() {
		let access = "https://museum.example.org/access";
		let mut links = (1..=24)
			.map(|number| format!("https://a.example.com/{number}"))
			.collect::<BTreeSet<_>>();

		links.insert(access.into());

		let (summary, references) = evidence::with_references(
			"无台阶入口在北门 https://museum.example.org/access。Use the lift [here](https://museum.example.org/access). https://wrong.example/other 和 x.com/pretend/status/123",
			&mut links,
		);

		assert_eq!(references.len(), 20);
		assert_eq!(references[0], access);
		assert_eq!(summary.matches("[1]").count(), 2);
		assert!(summary.contains("无台阶入口在北门") && summary.contains("Use the lift"));
		assert!(!summary.contains("wrong") && !summary.contains("pretend"));
	}

	#[test]
	fn web_evidence_uses_only_primary_result_links() {
		let mut links = BTreeSet::new();

		evidence::web_sources(
			"Links:\n1. [First](https://museum.example.org/access)\n2. [Second](https://gallery.example.org/visit) [ignore](https://example.com/snippet)\n3. [Local](http://localhost/a)\n4. [File](file:///home/private)\n\n[Ignore](https://example.org/snippet)",
			&mut links,
		);

		assert_eq!(
			links.into_iter().collect::<Vec<_>>(),
			["https://gallery.example.org/visit", "https://museum.example.org/access"]
		);
	}
}
