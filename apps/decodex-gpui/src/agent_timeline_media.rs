//! One explicit native image preview, bounded and tied to the selected source.
use std::{sync::Arc, time::Duration};

use gpui::{AnyElement, ImageFormat, ObjectFit};
use tokio::{runtime::Builder, time};

#[cfg(any(test, feature = "visual-capture"))] use crate::shell::agent_surface::ClientProfile;
#[cfg(feature = "visual-capture")]
use crate::shell::agent_surface::native_timeline::AgentHistoryResult;
#[cfg(test)]
use crate::shell::agent_surface::native_timeline::{
	AgentSnapshotResult, AgentTimelineContent, AgentTimelineEntry,
};
#[cfg(feature = "visual-capture")] use crate::ui_feedback::Feedback;
use crate::{
	shell::{
		agent_surface,
		agent_surface::native_timeline::{
			AgentClient, AgentSurface, AgentWorkItemDto, Binding, Context, EntityId,
			InteractiveElement, IntoElement, ParentElement, Styled, StyledImage, Task, render,
		},
	},
	ui_loading,
};
use decodex_protocol::{
	AgentMediaRequest, AgentMediaResult, AgentTimelineAttachment, AgentTimelineAttachmentSource,
};

#[derive(Default)]
pub(super) struct Preview {
	request: Option<AgentMediaRequest>,
	image: Option<Arc<gpui::Image>>,
	notice: Option<&'static str>,
	task: Option<Task<()>>,
	serial: u64,
}
impl Preview {
	pub(super) fn clear(&mut self) {
		*self = Self { serial: self.serial.wrapping_add(1), ..Default::default() };
	}
}

impl AgentSurface {
	#[cfg(feature = "visual-capture")]
	#[allow(
		dead_code,
		reason = "Used by the separate workbench capture binary; this module is also compiled into the main binary"
	)]
	pub(crate) fn visual_preview_native_media(
		&mut self,
		profile: ClientProfile,
		request: AgentMediaRequest,
		history: AgentHistoryResult,
		timeline: decodex_protocol::AgentTimelineResult,
		cx: &mut Context<Self>,
	) -> Result<(), &'static str> {
		self.restore_prompt_presentation(
			request.work_id.as_str(),
			request.thread_id.as_str(),
			history,
			timeline,
			cx,
		)?;

		self.profile = Some(profile);
		self.feedback = Feedback::neutral("Image preview from an isolated native service");

		self.load_native_media(request, cx);

		Ok(())
	}

	#[cfg(feature = "visual-capture")]
	#[allow(
		dead_code,
		reason = "Used by the separate workbench capture binary; this module is also compiled into the main binary"
	)]
	pub(crate) fn visual_media_evidence(&self) -> serde_json::Value {
		let preview = &self.timeline.native.preview;

		serde_json::json!({"imageLoaded":preview.image.is_some(),"notice":preview.notice,"request":preview.request})
	}

	pub(super) fn native_attachment(
		&self,
		work: &AgentWorkItemDto,
		turn: &str,
		item: &str,
		attachment: &AgentTimelineAttachment,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let caption = render::attachment_caption(attachment);
		let Some(request) = media_request(work, turn, item, attachment.index) else {
			return agent_surface::muted(caption).into_any_element();
		};
		let preview = &self.timeline.native.preview;
		let selected = preview.request.as_ref() == Some(&request);
		let can_preview = attachment.source != AgentTimelineAttachmentSource::Unknown
			&& matches!(
				attachment.kind.as_str(),
				"image" | "localImage" | "imageView" | "imageGeneration" | "inputImage"
			);
		let mut row = gpui::div().flex().flex_col().gap_1().min_w_0();

		if can_preview {
			row = row.debug_selector(|| "native-media-action".into()).child(self.workspace_action(
				format!("native-media-{}-{}-{}", turn, item, attachment.index),
				format!("Preview {caption}"),
				move |surface, cx| surface.load_native_media(request.clone(), cx),
				cx,
			));
		} else {
			row = row.child(agent_surface::muted(caption));
		}
		if selected {
			if let Some(image) = &preview.image {
				row = row.child(ui_loading::content(
					format!("media-{}-{turn}-{item}-{}", work.id, attachment.index),
					true,
					gpui::img(image.clone())
						.debug_selector(|| "native-media-preview".into())
						.max_w_full()
						.max_h(gpui::px(420.0))
						.object_fit(ObjectFit::Contain),
				));
			}

			if preview.task.is_some() {
				row = row.child(ui_loading::loading("Loading image"));
			} else if let Some(notice) = preview.notice {
				row = row.child(agent_surface::muted(notice));
			}
		}

		row.into_any_element()
	}

	fn load_native_media(&mut self, request: AgentMediaRequest, cx: &mut Context<Self>) {
		if self.timeline.native.preview.task.is_some() {
			return;
		}

		let Some(profile) = self.profile.clone() else {
			return;
		};
		let Some(binding) = self.timeline.native.binding.clone().filter(|binding| {
			binding.work == request.work_id.as_str()
				&& (binding.thread == request.thread_id.as_str()
					|| self
						.timeline
						.native
						.source_threads
						.values()
						.any(|thread| thread == request.thread_id.as_str()))
		}) else {
			return;
		};

		if self.selected.as_deref() != Some(request.work_id.as_str()) {
			return;
		}

		let serial = self.timeline.native.preview.serial.wrapping_add(1);

		self.timeline.native.preview = Preview {
			request: Some(request.clone()),
			notice: Some("Loading image…"),
			serial,
			..Default::default()
		};

		let epoch = self.timeline.native.epoch;
		let account = binding.account.clone();
		let read = cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread()
				.enable_all()
				.build()
				.map_err(|_| "Image could not be loaded.")?;

			runtime.block_on(async {
				time::timeout(
					Duration::from_secs(60),
					load(&AgentClient::new(profile), request, &account),
				)
				.await
				.map_err(|_| "Image read timed out.")?
			})
		});

		self.timeline.native.preview.task = Some(cx.spawn(async move |surface, cx| {
			let result = read.await;
			let _ = surface.update(cx, |surface, cx| {
				surface.finish_native_media(epoch, serial, &binding, result, cx);
			});
		}));

		cx.notify();
	}

	fn finish_native_media(
		&mut self,
		epoch: u64,
		serial: u64,
		binding: &Binding,
		result: Result<Arc<gpui::Image>, &'static str>,
		cx: &mut Context<Self>,
	) {
		if self.timeline.native.epoch != epoch
			|| self.timeline.native.preview.serial != serial
			|| self.timeline.native.binding.as_ref() != Some(binding)
			|| self.selected.as_deref() != Some(&binding.work)
		{
			return;
		}

		let preview = &mut self.timeline.native.preview;

		preview.task = None;

		match result {
			Ok(image) => {
				preview.image = Some(image);
				preview.notice = None;
			},
			Err(notice) => preview.notice = Some(notice),
		}

		cx.notify();
	}
}

fn media_request(
	work: &AgentWorkItemDto,
	turn: &str,
	item: &str,
	index: u32,
) -> Option<AgentMediaRequest> {
	Some(AgentMediaRequest {
		work_id: EntityId::new(work.id.clone()).ok()?,
		thread_id: EntityId::new(work.codex_thread_id.clone()?).ok()?,
		turn_id: EntityId::new(turn).ok()?,
		item_id: EntityId::new(item).ok()?,
		index,
		offset: 0,
		fingerprint: None,
	})
}

async fn load(
	client: &AgentClient,
	mut request: AgentMediaRequest,
	account: &str,
) -> Result<Arc<gpui::Image>, &'static str> {
	let mut all = Vec::new();
	let mut expected = None;

	loop {
		let result =
			client.media(request.clone()).await.map_err(|_| "Image could not be loaded.")?;
		let AgentMediaResult::Available {
			account_id,
			fingerprint,
			mime_type,
			total_bytes,
			bytes,
			..
		} = result
		else {
			return Err(match result {
				AgentMediaResult::Unsupported => "Preview unavailable for this source.",
				AgentMediaResult::CapacityExceeded => "Image too large to preview.",
				_ => "Image changed or unavailable. Select Preview to retry.",
			});
		};

		if account_id.as_str() != account
			|| expected.as_ref().is_some_and(|old| old != &(mime_type.clone(), total_bytes))
		{
			return Err("Image source changed. Refresh the conversation.");
		}

		expected = Some((mime_type.clone(), total_bytes));

		all.extend(bytes);

		if all.len() == total_bytes as usize {
			let format = match mime_type.as_str() {
				"image/png" => ImageFormat::Png,
				"image/jpeg" => ImageFormat::Jpeg,
				"image/webp" => ImageFormat::Webp,
				"image/gif" => ImageFormat::Gif,
				_ => return Err("Unsupported image format."),
			};

			return Ok(Arc::new(gpui::Image::from_bytes(format, all)));
		}

		request.offset = all.len() as u32;
		request.fingerprint = Some(fingerprint);
	}
}

#[cfg(test)]
mod tests {

	use gpui::{self};
	use tokio::sync::oneshot;

	use crate::shell::agent_surface::native_timeline::media::{
		self, AgentSnapshotResult, AgentSurface, AgentTimelineContent, AgentTimelineEntry, Arc,
		Binding, EntityId, Preview,
	};
	use decodex_protocol::{
		AgentTimelineAttachment, AgentTimelineAttachmentSource, AgentTimelinePage,
	};

	#[gpui::test]
	fn runtime_source_change_clears_history_and_rejects_same_account_late_preview(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		surface.update(visual, |surface, cx| {
			surface.visual_workspace_fixture(cx);

			let mut snapshot = surface.snapshot.clone().unwrap();

			snapshot.runtime_source = Some(EntityId::new("first-process").unwrap());

			surface.apply_result(Ok(AgentSnapshotResult::Available(snapshot.clone())));

			let binding = Binding {
				work: surface.selected.clone().unwrap(),
				thread: "same-thread".into(),
				account: "same-account".into(),
			};
			let page = AgentTimelinePage {
				scheduled_followup_turns: Default::default(),
				terminal_turns: Default::default(),
				source_threads: Default::default(),
				thread_id: binding.thread.clone(),
				entries: vec![],
				next_cursor: None,
				weather: Default::default(),
				thread_token_total: None,
				thread_token_breakdown: None,
				thread_metrics: None,
				safety_buffering_turn_id: None,
				observed_activities: Vec::new(),
				active_realtime_session_at_page_start: None,
			};

			assert!(surface.timeline.native.replace(binding.clone(), page.clone()));

			let image = Arc::new(gpui::Image::from_bytes(
				gpui::ImageFormat::Png,
				include_bytes!("../../../assets/workspace-symbols/plus.png").to_vec(),
			));

			surface.timeline.native.preview.image = Some(image.clone());

			let epoch = surface.timeline.native.epoch;
			let serial = surface.timeline.native.preview.serial;

			surface.apply_result(Ok(AgentSnapshotResult::Available(snapshot.clone())));

			assert_eq!(surface.timeline.native.epoch, epoch);
			assert!(surface.timeline.native.preview.image.is_some());

			snapshot.runtime_source = Some(EntityId::new("second-process").unwrap());

			surface.apply_result(Ok(AgentSnapshotResult::Available(snapshot.clone())));

			assert!(surface.timeline.native.binding.is_none());
			assert!(surface.timeline.native.preview.image.is_none());
			assert_ne!(surface.timeline.native.epoch, epoch);
			// Reusing the same task, thread and account must not restore an old callback.
			assert!(surface.timeline.native.replace(binding.clone(), page));

			surface.finish_native_media(epoch, serial, &binding, Ok(image), cx);

			assert!(surface.timeline.native.preview.image.is_none());

			snapshot.runtime_source = None;

			surface.apply_result(Ok(AgentSnapshotResult::Available(snapshot)));

			assert!(surface.timeline.native.binding.is_none());
		});
	}

	#[gpui::test]
	fn loaded_image_preview_is_removed_when_native_account_changes(cx: &mut gpui::TestAppContext) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));

		visual.update(|window, _| window.resize(gpui::size(gpui::px(1_000.), gpui::px(700.))));

		let (binding, page, serial) = surface.update(visual, |surface, cx| {
			surface.visual_workspace_fixture(cx);

			surface.workspace.graph_visible = false;

			let work = surface
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|work| Some(&work.id) == surface.selected.as_ref())
				.unwrap();

			work.codex_thread_id = Some("native-thread".into());

			let request = media::media_request(work, "turn", "image", 0).unwrap();
			let binding = Binding {
				work: work.id.clone(),
				thread: "native-thread".into(),
				account: "first-account".into(),
			};
			let page = AgentTimelinePage {
				scheduled_followup_turns: Default::default(),
				terminal_turns: Default::default(),
				source_threads: Default::default(),
				thread_id: "native-thread".into(),
				entries: vec![AgentTimelineEntry {
					position: 1,
					content: AgentTimelineContent::Item {
						collaboration: None,
						phase: None,

						turn_id: "turn".into(),
						item_id: "image".into(),
						kind: "userMessage".into(),
						text: "Image question".into(),
						truncated: false,
						activity: None,
						attachments: vec![AgentTimelineAttachment {
							index: 0,
							kind: "localImage".into(),
							label: "photo.png".into(),
							source: AgentTimelineAttachmentSource::Local,
						}],
					},
				}],
				next_cursor: None,
				weather: Default::default(),
				thread_token_total: None,
				thread_token_breakdown: None,
				thread_metrics: None,
				safety_buffering_turn_id: None,
				observed_activities: Vec::new(),
				active_realtime_session_at_page_start: None,
			};

			assert!(surface.timeline.native.replace(binding.clone(), page.clone()));

			surface.timeline.native.preview = Preview {
				request: Some(request),
				image: Some(Arc::new(gpui::Image::from_bytes(
					gpui::ImageFormat::Png,
					include_bytes!("../../../assets/workspace-symbols/plus.png").to_vec(),
				))),
				serial: 8,
				..Default::default()
			};

			cx.notify();

			(binding, page, 8)
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("native-media-preview").is_some());

		surface.update(visual, |surface, cx| {
			let mut other = binding.clone();

			other.account = "second-account".into();

			assert!(surface.timeline.native.replace(other, page.clone()));
			assert!(surface.timeline.native.preview.image.is_none());
			assert_ne!(surface.timeline.native.preview.serial, serial);
			// Returning to the original account must not revive an earlier callback token.
			assert!(surface.timeline.native.replace(binding, page));
			assert_ne!(surface.timeline.native.preview.serial, serial);

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("native-media-preview").is_none());
	}

	#[gpui::test]
	fn delayed_preview_cannot_replace_a_new_view_after_leaving_and_returning(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));
		let (send, receive) = oneshot::channel();
		let (task, original, other, binding, page) = surface.update(visual, |surface, cx| {
			surface.visual_workspace_fixture(cx);

			let original = surface.selected.clone().unwrap();
			let snapshot = surface.snapshot.as_mut().unwrap();
			let other =
				snapshot.work_items.iter().find(|work| work.id != original).unwrap().id.clone();
			let work = snapshot.work_items.iter_mut().find(|work| work.id == original).unwrap();

			work.codex_thread_id = Some("native-thread".into());

			let binding = Binding {
				work: original.clone(),
				thread: "native-thread".into(),
				account: "account".into(),
			};
			let page = AgentTimelinePage {
				scheduled_followup_turns: Default::default(),
				terminal_turns: Default::default(),
				source_threads: Default::default(),
				thread_id: "native-thread".into(),
				entries: vec![],
				next_cursor: None,
				weather: Default::default(),
				thread_token_total: None,
				thread_token_breakdown: None,
				thread_metrics: None,
				safety_buffering_turn_id: None,
				observed_activities: Vec::new(),
				active_realtime_session_at_page_start: None,
			};

			assert!(surface.timeline.native.replace(binding.clone(), page.clone()));

			let epoch = surface.timeline.native.epoch;
			let serial = surface.timeline.native.preview.serial;
			let captured = binding.clone();
			let task = cx.spawn(async move |surface, cx| {
				let result = receive.await.unwrap();

				surface
					.update(cx, |surface, cx| {
						surface.finish_native_media(epoch, serial, &captured, result, cx)
					})
					.unwrap();
			});

			(task, original, other, binding, page)
		});

		visual.run_until_parked();

		surface.update(visual, |surface, cx| {
			surface.open_page(&other, cx);
			surface.open_page(&original, cx);

			assert!(surface.timeline.native.replace(binding, page));

			surface.timeline.native.preview.notice = Some("New preview pending");
		});

		send.send(Ok(Arc::new(gpui::Image::from_bytes(
			gpui::ImageFormat::Png,
			include_bytes!("../../../assets/workspace-symbols/plus.png").to_vec(),
		))))
		.unwrap();
		visual.run_until_parked();
		surface.read_with(visual, |surface, _| {
			assert!(surface.timeline.native.preview.image.is_none());
			assert_eq!(surface.timeline.native.preview.notice, Some("New preview pending"));
		});

		drop(task);
	}
}
#[cfg(test)]
#[path = "agent_timeline_media_wire_tests.rs"]
mod wire_tests;
