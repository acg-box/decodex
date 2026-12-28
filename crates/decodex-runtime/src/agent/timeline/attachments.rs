//! Describe native non-text content without copying bytes, paths or signed URLs into history.
use serde_json::Value;

use decodex_protocol::{
	AgentAttachmentDto, AgentTimelineAttachment, AgentTimelineAttachmentSource,
};

pub(super) fn user_text(
	item: &Value,
	attachments: &mut Vec<AgentTimelineAttachment>,
	omitted: &mut bool,
) -> Option<String> {
	let parts = item["content"].as_array()?;
	if let Some((prompt, labels)) = crate::agent::selected_input::split(parts) {
		for label in labels {
			if attachments.len() == 16 {
				*omitted = true;
				break;
			}
			let (attachment, shortened) = make(
				label.index,
				label.kind,
				&label.name,
				AgentTimelineAttachmentSource::Reference,
			);
			attachments.push(attachment);
			*omitted |= shortened;
		}
		attachments.sort_by_key(|part| part.index);
		return Some(decodex_protocol::render_agent_async_question_history(prompt));
	}

	let text = parts
		.iter()
		.filter(|part| part["type"] == "text")
		.map(|part| part["text"].as_str())
		.collect::<Option<Vec<_>>>()?;
	Some(decodex_protocol::render_agent_async_question_history(&text.join("\n")))
}

pub(super) fn project(item: &Value) -> (Vec<AgentTimelineAttachment>, bool) {
	match item["type"].as_str() {
		Some("userMessage") => parts(&item["content"], "text", describe),
		Some("functionCallOutput") if item["output"].is_array() =>
			parts(&item["output"], "input_text", standalone),
		Some("dynamicToolCall") if !item["contentItems"].is_null() =>
			parts(&item["contentItems"], "inputText", dynamic),
		Some("mcpToolCall") if !item["result"].is_null() =>
			parts(&item["result"]["content"], "text", mcp),
		Some("imageView") => one(make(
			0,
			"imageView",
			"Image from execution environment",
			AgentTimelineAttachmentSource::Unknown,
		)),
		Some("imageGeneration") =>
			if item["fileId"].is_string() {
				one(make(
					0,
					"imageGeneration",
					"Generated image",
					AgentTimelineAttachmentSource::Stored,
				))
			} else if item["imageRef"].is_object()
				|| item["result"].as_str().is_some_and(|result| !result.is_empty())
			{
				one(make(
					0,
					"imageGeneration",
					"Generated image",
					AgentTimelineAttachmentSource::Inline,
				))
			} else if item["savedPath"].as_str().is_some_and(|path| !path.is_empty()) {
				one(make(
					0,
					"imageGeneration",
					"Generated image",
					AgentTimelineAttachmentSource::Unknown,
				))
			} else {
				(vec![], false)
			},
		_ => (vec![], false),
	}
}

fn parts(
	value: &Value,
	text_kind: &str,
	describe: fn(u32, &Value) -> (AgentTimelineAttachment, bool),
) -> (Vec<AgentTimelineAttachment>, bool) {
	let Some(parts) = value.as_array() else {
		return (vec![], true);
	};
	let mut attachments = Vec::new();
	let mut omitted = false;

	for (index, part) in parts.iter().enumerate().filter(|(_, part)| part["type"] != text_kind) {
		if attachments.len() == 16 {
			omitted = true;

			break;
		}

		let Ok(index) = u32::try_from(index) else {
			omitted = true;

			break;
		};
		let (attachment, shortened) = describe(index, part);

		attachments.push(attachment);

		omitted |= shortened;
	}

	(attachments, omitted)
}

fn uri_source(url: Option<&str>) -> AgentTimelineAttachmentSource {
	match url {
		Some(url) if url.starts_with("data:") => AgentTimelineAttachmentSource::Inline,
		Some(url) if url.starts_with("https://") || url.starts_with("http://") =>
			AgentTimelineAttachmentSource::Remote,
		_ => AgentTimelineAttachmentSource::Unknown,
	}
}

fn dynamic(index: u32, part: &Value) -> (AgentTimelineAttachment, bool) {
	match part["type"].as_str() {
		Some("inputImage") =>
			make(index, "inputImage", "Image", uri_source(part["imageUrl"].as_str())),
		Some("inputAudio") =>
			make(index, "inputAudio", "Audio", uri_source(part["audioUrl"].as_str())),
		_ =>
			make(index, "unknown", "Unsupported attachment", AgentTimelineAttachmentSource::Unknown),
	}
}

fn standalone(index: u32, part: &Value) -> (AgentTimelineAttachment, bool) {
	match part["type"].as_str() {
		Some("input_image")
			if part["image_url"].as_str().is_none()
				&& part["file_id"].as_str().is_some_and(|id| !id.is_empty()) =>
			make(index, "inputImage", "Stored image", AgentTimelineAttachmentSource::Stored),
		Some("input_image") =>
			make(index, "inputImage", "Image", uri_source(part["image_url"].as_str())),
		Some("input_audio") =>
			make(index, "inputAudio", "Audio", uri_source(part["audio_url"].as_str())),
		_ =>
			make(index, "unknown", "Unsupported attachment", AgentTimelineAttachmentSource::Unknown),
	}
}

fn mcp(index: u32, part: &Value) -> (AgentTimelineAttachment, bool) {
	match part["type"].as_str() {
		Some(kind @ ("image" | "audio")) => {
			let present = part["data"].as_str().is_some_and(|data| !data.is_empty())
				&& part["mimeType"].as_str().is_some_and(|mime| !mime.is_empty());

			make(
				index,
				kind,
				if kind == "image" { "Image" } else { "Audio" },
				if present {
					AgentTimelineAttachmentSource::Inline
				} else {
					AgentTimelineAttachmentSource::Unknown
				},
			)
		},
		Some("resource_link") => make(
			index,
			"resource_link",
			part["name"].as_str().unwrap_or("Resource"),
			if part["uri"].as_str().is_some_and(|uri| !uri.is_empty()) {
				AgentTimelineAttachmentSource::Reference
			} else {
				AgentTimelineAttachmentSource::Unknown
			},
		),
		Some("resource") => {
			let resource = &part["resource"];
			let present = resource["uri"].as_str().is_some_and(|uri| !uri.is_empty())
				&& (resource["text"].is_string() || resource["blob"].is_string());

			make(
				index,
				"resource",
				"Embedded resource",
				if present {
					AgentTimelineAttachmentSource::Inline
				} else {
					AgentTimelineAttachmentSource::Unknown
				},
			)
		},
		_ =>
			make(index, "unknown", "Unsupported attachment", AgentTimelineAttachmentSource::Unknown),
	}
}

fn one(
	(attachment, omitted): (AgentTimelineAttachment, bool),
) -> (Vec<AgentTimelineAttachment>, bool) {
	(vec![attachment], omitted)
}

fn describe(index: u32, part: &Value) -> (AgentTimelineAttachment, bool) {
	match part["type"].as_str() {
		Some("localImage") => local(index, "localImage", part["path"].as_str(), "Image"),
		Some("localAudio") => local(index, "localAudio", part["path"].as_str(), "Audio"),
		Some("image")
			if part["url"].as_str().is_none()
				&& part["fileId"].as_str().is_some_and(|id| !id.is_empty()) =>
			make(index, "image", "Stored image", AgentTimelineAttachmentSource::Stored),
		Some("image") if part["imageRef"].is_object() =>
			make(index, "image", "Image", AgentTimelineAttachmentSource::Inline),
		Some(kind @ ("image" | "audio")) => {
			let source = uri_source(part["url"].as_str());

			make(index, kind, if kind == "image" { "Image" } else { "Audio" }, source)
		},
		Some(kind @ ("skill" | "mention")) => make(
			index,
			kind,
			part["name"].as_str().unwrap_or(kind),
			AgentTimelineAttachmentSource::Reference,
		),
		_ =>
			make(index, "unknown", "Unsupported attachment", AgentTimelineAttachmentSource::Unknown),
	}
}

fn local(
	index: u32,
	kind: &str,
	path: Option<&str>,
	fallback: &str,
) -> (AgentTimelineAttachment, bool) {
	let label = path.and_then(AgentAttachmentDto::display_name_for_path);

	make(
		index,
		kind,
		label.unwrap_or(fallback),
		if label.is_some() {
			AgentTimelineAttachmentSource::Local
		} else {
			AgentTimelineAttachmentSource::Unknown
		},
	)
}

fn make(
	index: u32,
	kind: &str,
	label: &str,
	source: AgentTimelineAttachmentSource,
) -> (AgentTimelineAttachment, bool) {
	let sensitive = decodex_core::contains_credential_material(label);
	let shortened =
		label.len() > 256 || sensitive || source == AgentTimelineAttachmentSource::Unknown;
	let label = if sensitive {
		"Details omitted".into()
	} else {
		label[..label.floor_char_boundary(256.min(label.len()))]
			.chars()
			.map(|c| if c.is_control() { ' ' } else { c })
			.collect()
	};

	(AgentTimelineAttachment { index, kind: kind.into(), label, source }, shortened)
}

#[cfg(test)]
mod tests {

	use crate::agent::timeline::attachments::{self, AgentTimelineAttachmentSource};
	#[test]
	fn native_parts_keep_source_indices_without_exposing_embedded_or_remote_data() {
		let item = serde_json::json!({"type":"userMessage","content":[
			{"type":"text","text":"Question"}, {"type":"localImage","path":"/host/private/photo.png"},
			{"type":"image","url":"data:image/png;base64,PRIVATE_BYTES"}, {"type":"image","fileId":"private-file-id"},
			{"type":"audio","url":"https://example.test/audio?signature=PRIVATE_SIGNATURE"},
			{"type":"skill","name":"Read docs","path":"/private/SKILL.md"}, {"type":"mention","name":"Calendar","path":"app://private-id"}
		]});
		let (attachments, omitted) = attachments::project(&item);

		assert!(!omitted);
		assert_eq!(
			attachments.iter().map(|part| part.index).collect::<Vec<_>>(),
			vec![1, 2, 3, 4, 5, 6]
		);
		assert_eq!(attachments[0].label, "photo.png");
		assert_eq!(attachments[1].source, AgentTimelineAttachmentSource::Inline);
		assert_eq!(attachments[2].source, AgentTimelineAttachmentSource::Stored);
		assert_eq!(attachments[3].source, AgentTimelineAttachmentSource::Remote);

		let encoded = serde_json::to_string(&attachments).unwrap();

		for private in [
			"PRIVATE_BYTES",
			"PRIVATE_SIGNATURE",
			"private-file-id",
			"/host/private",
			"/private/SKILL.md",
			"app://private-id",
		] {
			assert!(!encoded.contains(private));
		}
	}
	#[test]
	fn tool_image_references_keep_indices_and_do_not_expose_file_ids() {
		let (parts, omitted) =
			attachments::project(&serde_json::json!({"type":"functionCallOutput","output":[
				{"type":"input_text","text":"Result"},
				{"type":"input_image","file_id":"private-file-id","detail":"original"},
				{"type":"input_image","image_url":"data:image/png;base64,PRIVATE"}
			]}));

		assert!(!omitted);
		assert_eq!(parts.iter().map(|part| part.index).collect::<Vec<_>>(), vec![1, 2]);
		assert_eq!(
			(parts[0].label.as_str(), parts[0].source),
			("Stored image", AgentTimelineAttachmentSource::Stored)
		);
		assert_eq!(parts[1].source, AgentTimelineAttachmentSource::Inline);

		let encoded = serde_json::to_string(&parts).unwrap();

		assert!(!encoded.contains("private-file-id") && !encoded.contains("PRIVATE"));

		let (parts, omitted) =
			attachments::project(&serde_json::json!({"type":"functionCallOutput","output":[
				{"type":"input_image","file_id":""}, {"type":"input_image","file_id":42}
			]}));

		assert!(
			omitted
				&& parts.iter().all(|part| part.source == AgentTimelineAttachmentSource::Unknown)
		);
	}

	#[test]
	fn dynamic_tool_media_preserves_native_indices_and_never_copies_payloads() {
		let (parts, omitted) =
			attachments::project(&serde_json::json!({"type":"dynamicToolCall","contentItems":[
				{"type":"inputText","text":"Result"},
				{"type":"inputImage","imageUrl":"data:image/png;base64,PRIVATE"},
				{"type":"inputAudio","audioUrl":"https://example.test/?signature=PRIVATE"}
			]}));

		assert!(!omitted);
		assert_eq!(parts.iter().map(|part| part.index).collect::<Vec<_>>(), vec![1, 2]);
		assert_eq!(
			(parts[0].kind.as_str(), parts[0].source),
			("inputImage", AgentTimelineAttachmentSource::Inline)
		);
		assert_eq!(
			(parts[1].kind.as_str(), parts[1].source),
			("inputAudio", AgentTimelineAttachmentSource::Remote)
		);
		assert!(!serde_json::to_string(&parts).unwrap().contains("PRIVATE"));
		assert_eq!(
			attachments::project(
				&serde_json::json!({"type":"dynamicToolCall","contentItems":null})
			),
			(vec![], false)
		);
		assert!(
			attachments::project(&serde_json::json!({"type":"dynamicToolCall","contentItems":{}}))
				.1
		);

		let (parts, omitted) =
			attachments::project(&serde_json::json!({"type":"dynamicToolCall","contentItems":[
				{"type":"inputImage","imageUrl":null}, {"type":"futurePart"}
			]}));

		assert!(
			omitted
				&& parts.iter().all(|part| part.source == AgentTimelineAttachmentSource::Unknown)
		);
	}

	#[test]
	fn mcp_media_and_resources_are_described_without_raw_tool_output() {
		let (parts, omitted) =
			attachments::project(&serde_json::json!({"type":"mcpToolCall","result":{"content":[
			{"type":"text","text":"Result"},
			{"type":"image","mimeType":"image/png","data":"PRIVATE"},
			{"type":"audio","mimeType":"audio/wav","data":"PRIVATE"},
			{"type":"resource","resource":{"uri":"file:///PRIVATE","text":"PRIVATE"}},
			{"type":"resource_link","uri":"https://example.test/PRIVATE","name":"Report"}
		],"structuredContent":{"private":"PRIVATE"},"_meta":{"private":"PRIVATE"}}}));

		assert!(!omitted);
		assert_eq!(parts.iter().map(|part| part.index).collect::<Vec<_>>(), vec![1, 2, 3, 4]);
		assert!(parts[..3].iter().all(|part| part.source == AgentTimelineAttachmentSource::Inline));
		assert_eq!(
			(parts[3].label.as_str(), parts[3].source),
			("Report", AgentTimelineAttachmentSource::Reference)
		);
		assert!(!serde_json::to_string(&parts).unwrap().contains("PRIVATE"));
		assert_eq!(
			attachments::project(&serde_json::json!({"type":"mcpToolCall","result":null})),
			(vec![], false)
		);

		let (parts, omitted) =
			attachments::project(&serde_json::json!({"type":"mcpToolCall","result":{"content":[
				{"type":"image","data":"PRIVATE"}, {"type":"resource","resource":{}},
				{"type":"resource_link","name":"Link"}, {"type":"futureBlock"}
			]}}));

		assert!(
			omitted
				&& parts.iter().all(|part| part.source == AgentTimelineAttachmentSource::Unknown)
		);
	}

	#[test]
	fn bounds_unknown_parts_and_generated_images_are_explicit() {
		let (parts, omitted) = attachments::project(
			&serde_json::json!({"type":"userMessage","content":[{"type":"futureContent","value":"private"},{"type":"localAudio","path":format!("/tmp/{}", "界".repeat(100))}]}),
		);

		assert!(omitted && parts[0].source == AgentTimelineAttachmentSource::Unknown);
		assert!(parts[1].label.len() <= 256 && parts[1].label.ends_with('界'));

		let (parts, omitted) = attachments::project(
			&serde_json::json!({"type":"userMessage","content":vec![serde_json::json!({"type":"image","fileId":"file"});17]}),
		);

		assert!(omitted);
		assert_eq!(parts.len(), 16);

		let (parts, _) = attachments::project(
			&serde_json::json!({"type":"imageGeneration","result":"PRIVATE_BYTES","savedPath":"/tmp/result.png"}),
		);

		assert_eq!(parts[0].source, AgentTimelineAttachmentSource::Inline);
		assert_eq!(parts[0].label, "Generated image");

		let (parts, _) = attachments::project(
			&serde_json::json!({"type":"imageGeneration","savedPath":"/tmp/result.png"}),
		);

		assert_eq!(parts[0].source, AgentTimelineAttachmentSource::Unknown);

		let (parts, _) = attachments::project(
			&serde_json::json!({"type":"imageGeneration","result":"PRIVATE_BYTES"}),
		);

		assert_eq!(parts[0].source, AgentTimelineAttachmentSource::Inline);
	}
}
