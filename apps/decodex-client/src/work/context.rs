//! The inspector reads a selected agent without changing the active chat or its draft.
use std::{
	collections::{BTreeSet, HashSet},
	path::PathBuf,
};

use nsh_core::prelude::{
	self, Element as _, FluentBuilder as _, FontWeight, ParentElement as _, Styled as _, View,
};
use pulldown_cmark::{Event, Parser, Tag};

use crate::{
	Client, cloudlet,
	islands::Observations,
	timeline,
	work::{self, files, graph, overview, transcript, usage},
};
use decodex_protocol::{
	AgentClient, AgentThreadTokenBreakdown, EntityId, NativeAgentDto, NativeBoardPost,
};

pub(super) fn citations(text: &str) -> Vec<PathBuf> {
	Parser::new(text)
		.filter_map(|event| match event {
			Event::Start(Tag::Link { dest_url, .. }) =>
				decodex_protocol::local_markdown_path(&dest_url),
			_ => None,
		})
		.collect::<BTreeSet<_>>()
		.into_iter()
		.collect()
}

pub(super) fn panel(
	client: Client,
	key: String,
	work: String,
	native: Option<&NativeAgentDto>,
) -> View {
	let Some(snapshot) = client.snapshot.get() else {
		return prelude::view().child(work::note("Connect to read this conversation."));
	};
	let Some(item) = snapshot.work_items.iter().find(|i| i.id == work) else {
		return prelude::view().child(work::note("This conversation is no longer available."));
	};
	let name = native.map_or_else(
		|| super::actor_title(&snapshot, item).to_owned(),
		|n| format!("{} ({})", n.title, n.status),
	);
	let slot = snapshot.agent_slots.get(&key).copied();
	let observations = prelude::use_context::<Observations>();
	let mut reader = header(key, name, slot);

	if native.is_none() {
		reader = reader.child(overview::relationships(client, &snapshot, item));
	}

	let Some(root) = item.codex_thread_id.clone() else {
		return reader;
	};

	if let Some(child) = native {
		reader = reader.child(work::note(graph::child_detail(child)).selectable(true));
	}

	let thread = native.map_or_else(|| root.clone(), |n| n.thread_id.clone());
	let Ok(owner) = EntityId::new(&work) else {
		return reader;
	};
	let session = work::source(client);
	let binding = owner.clone();
	let board = prelude::resource(
		move || {
			let (profile, runtime) = session.get()?;

			Some((profile, runtime?, binding.clone(), EntityId::new(&root).ok()?))
		},
		|(profile, _runtime, work, root), _| async move {
			crate::background(async move {
				let api = AgentClient::new(profile);
				let mut posts = Vec::new();
				let mut cursor = 0;

				loop {
					let Some(page) = api
						.native_board(work.clone(), root.clone(), cursor)
						.await
						.map_err(|_| ())?
					else {
						return Ok(posts);
					};

					if page.root != root.as_str() || page.more && page.after <= cursor {
						return Err(());
					}

					posts.extend(page.posts);

					if !page.more {
						return Ok(posts);
					}

					cursor = page.after;
				}
			})
			.await
			.map_err(|_| ())?
		},
	);

	reader = reader.child(prelude::dynamic(move || {
		let brief = observations
			.and_then(|data| data.0.with(|map| map.get(&thread).cloned()))
			.unwrap_or_default();
		let mut info = prelude::view().gap(prelude::px(7.));

		if !brief.citations.is_empty() {
			info = info.child(files::citations(client, &brief.citations));
		}

		board.with(|page| {
			if let Some(posts) = page
				&& posts.iter().any(|p| p.posted_by_thread.as_deref() == Some(&thread))
			{
				info = info.child(topics(posts, &thread));
			}
			if let Some(tokens) = brief
				.breakdown
				.filter(|t| t.input_tokens > 0 && t.cached_input_tokens <= t.input_tokens)
			{
				info = info.child(token_usage(tokens));
			}

			if board.error().is_some() {
				info = info
					.child(work::note("Could not read the board."))
					.child(super::action("Retry", move || board.refetch()));
			}

			info
		})
	}));

	if let Some(agent) = native {
		reader = reader.child(transcript::reader(client, &owner, agent));
	} else if snapshot.agents.iter().any(|a| a.id == work) {
		reader = reader.child(usage::agent(client, &work));
	}

	reader
}

fn token_usage(tokens: AgentThreadTokenBreakdown) -> View {
	let mut details = work::group().child(work::heading("Token usage (agent total)"));

	for (name, value) in [
		("Input", tokens.input_tokens),
		("Cached input", tokens.cached_input_tokens),
		("Output", tokens.output_tokens),
		("Reasoning", tokens.reasoning_output_tokens),
	] {
		details = details.child(
			prelude::view()
				.flex_row()
				.items_center()
				.child(work::note(name).flex_1())
				.child(work::body(value.to_string()).selectable(true)),
		);
	}

	details
}

fn topics(posts: &[NativeBoardPost], thread: &str) -> View {
	let ids = posts
		.iter()
		.filter(|p| p.posted_by_thread.as_deref() == Some(thread))
		.map(|p| p.thread_id.as_str())
		.collect::<HashSet<_>>();
	let mut result = work::group().child(work::heading("Board topics"));
	let mut shown = HashSet::new();

	for post in posts.iter().filter(|p| ids.contains(p.thread_id.as_str())) {
		if !shown.insert(&post.thread_id) {
			continue;
		}

		let replies =
			posts.iter().filter(|p| p.thread_id == post.thread_id).cloned().collect::<Vec<_>>();
		let label = format!("#{} ({})", post.channel_name, replies.len());
		let expanded = prelude::signal(false);

		result = result
			.child(
				super::control(label.clone(), move || expanded.update(|open| *open = !*open))
					.child(work::body(label)),
			)
			.child(prelude::when(expanded, move || {
				prelude::view().gap(prelude::px(6.)).children(replies.iter().map(|message| {
					let text = message.text.clone();

					prelude::view()
						.gap(prelude::px(2.))
						.child(work::note(&message.author))
						.child(timeline::response(&text))
						.child(if message.truncated {
							prelude::view().child(work::note("This post is incomplete."))
						} else {
							prelude::view()
						})
				}))
			}));
	}

	result
}

fn header(key: String, name: String, slot: Option<u32>) -> View {
	prelude::view().gap(prelude::px(4.)).child(
		prelude::view()
			.flex_row()
			.gap(prelude::px(7.))
			.items_center()
			.child(cloudlet::portrait(key, 24.))
			.child(
				work::heading(name)
					.font_weight(FontWeight::SEMIBOLD)
					.py(prelude::px(5.))
					.flex_1()
					.selectable(true),
			)
			.when_some(slot, |v, slot| v.child(work::note(format!("A{slot}")))),
	)
}

#[cfg(test)]
mod tests {
	#[test]
	fn cited_files_are_exact_local_links_and_ignore_code_and_remote_content() {
		let paths = super::citations(
			"[guide](/tmp/guide.md) [dup](/tmp/guide.md) [link](https://example.org) `[skip](/tmp/no)`",
		);

		assert_eq!(paths, [std::path::PathBuf::from("/tmp/guide.md")]);
	}
}
