//! Public projection fixtures. These rows never invoke a tool or a provider.
use decodex_protocol::{
	AgentActivityAction, AgentActivityDetailResult, AgentActivityDto, AgentTimelineContent,
};
pub(super) fn metrics(saved: &mut [AgentTimelineContent], time: i64) {
	for (i, item) in saved.iter_mut().rev().enumerate() {
		if let AgentTimelineContent::TurnBoundary {
			started_at_micros,
			completed_at_micros,
			usage,
			timing,
			..
		} = item
		{
			*started_at_micros = Some(time - 420_000_000 - i as i64 * 60_000_000);
			*completed_at_micros = started_at_micros.map(|t| t + 3_248_000);
			*timing = Some(decodex_protocol::AgentTurnTimingDto {
				model_output_ms: Some(2_560),
				tool_activity_ms: Some(740),
				..Default::default()
			});
			*usage = Some(decodex_protocol::AgentTurnUsageDto {
				input_tokens: 1250 + i as u64 * 21,
				output_tokens: 87 + i as u64,
				details: Some(decodex_protocol::AgentUsageDetailsDto {
					turn_cached_input: Some(1_000),
					turn_reasoning_output: Some(34),
					responses: Some(2),
					spend: Some(decodex_protocol::AgentSpendDto {
						usd_micros: 7_500,
						estimated: true,
						partial: false,
						explanation: String::new(),
					}),
					..Default::default()
				}),
			});
		}
	}
}
fn operation(
	turn: &str,
	key: &str,
	label: String,
	action: AgentActivityAction,
	duration: u64,
) -> AgentTimelineContent {
	let mut entry = super::item(turn, "commandExecution", "");
	if let AgentTimelineContent::Item { item_id, activity, .. } = &mut entry {
		*item_id = format!("{turn}-{key}");
		*activity = Some(AgentActivityDto {
			action: Some(action),
			turn_id: turn.into(),
			item_id: item_id.clone(),
			label,
			kind: "commandExecution".into(),
			status: "completed".into(),
			detail: "Exit code 0".into(),
			duration_ms: Some(duration),
			native_timestamp_ms: None,
			retained_output_lines: Some(2),
			review: None,
			mcp_progress: None,
			plugin_id: None,
			read_only_hint: None,
		});
	}
	entry
}

pub(super) fn review(
	turn: &str,
	step: decodex_protocol::AgentReviewActivity,
) -> AgentTimelineContent {
	let mut item = operation(
		turn,
		"review",
		"Read review instructions".into(),
		AgentActivityAction::Read(None),
		12,
	);
	if let AgentTimelineContent::Item { activity: Some(activity), .. } = &mut item {
		activity.review = Some(step);
		activity.retained_output_lines = Some(1);
	}
	item
}

pub(super) fn exchanges() -> impl Iterator<Item = AgentTimelineContent> {
	["started", "interacted", "completed", "interacted"].into_iter().enumerate().map(
		|(i, event)| {
			let mut entry = super::item("turn-live", "subAgentActivity", "");
			if let AgentTimelineContent::Item { item_id, activity, collaboration, .. } = &mut entry
			{
				*item_id = format!("viewpoint-{}", i + 1);
				*activity = Some(AgentActivityDto {
					action: None,
					turn_id: "turn-live".into(),
					item_id: item_id.clone(),
					label: "Subagent".into(),
					kind: "subAgentActivity".into(),
					status: "completed".into(),
					detail: "/root/viewpoint".into(),
					duration_ms: None,
					native_timestamp_ms: None,
					retained_output_lines: None,
					review: None,
					mcp_progress: None,
					plugin_id: None,
					read_only_hint: None,
				});
				*collaboration = Some(decodex_protocol::AgentCollaborationDto {
					sender_thread_id: "lisbon-thread".into(),
					receiver_thread_ids: vec!["viewpoint-thread".into()],
					tool: format!("subAgentActivity/{event}"),
					status: event.into(),
					prompt: String::new(),
					model: (i == 0).then(|| super::SAMPLE_MODEL.into()),
					reasoning_effort: (i == 0).then(|| "medium".into()),
					results: vec![],
				});
			}
			entry
		},
	)
}

pub(super) fn sample(
	turn: &str,
	source: &str,
	index: &str,
	summary: &str,
) -> [AgentTimelineContent; 5] {
	let mut note = super::item(turn, "agentMessage", summary);
	if let AgentTimelineContent::Item { item_id, phase, .. } = &mut note {
		*item_id = format!("{turn}-note");
		*phase = Some("commentary".into());
	}
	[
		operation(
			turn,
			"table",
			format!("Read {source}"),
			AgentActivityAction::Read(Some(source.into())),
			32,
		),
		operation(
			turn,
			"locations",
			format!("Read {index}"),
			AgentActivityAction::Read(Some(index.into())),
			8,
		),
		note,
		operation(
			turn,
			"files",
			"Listed files in notes".into(),
			AgentActivityAction::ListFiles(Some("notes".into())),
			44,
		),
		operation(
			turn,
			"search",
			"Searched in notes".into(),
			AgentActivityAction::Search(Some("notes".into())),
			1060,
		),
	]
}

pub(super) fn context(
	thread: &str,
	items: &[AgentTimelineContent],
	request: decodex_protocol::ItemContextRequest,
) -> decodex_protocol::ItemContextResult {
	use decodex_protocol::ItemContextResult;
	let same_turn = items
		.iter()
		.filter(|row| matches!(row, AgentTimelineContent::Item { turn_id, .. } if turn_id == request.turn_id.as_str()))
		.cloned().collect::<Vec<_>>();
	if thread != request.thread_id.as_str() || request.cursor.is_some() ||
		!same_turn.iter().any(|row| matches!(row, AgentTimelineContent::Item { item_id, .. } if item_id == request.item_id.as_str())) {
		return ItemContextResult::Unavailable;
	}
	ItemContextResult::Available {
		request,
		items: same_turn,
		previous_cursor: None,
		next_cursor: None,
	}
}

pub(super) fn output(
	items: &[AgentTimelineContent],
	turn: &str,
	id: &str,
) -> AgentActivityDetailResult {
	if !items.iter().any(|item|matches!(item,AgentTimelineContent::Item{turn_id,item_id,activity:Some(_),..} if turn==turn_id && item_id==id)){
        return AgentActivityDetailResult::Unavailable;
    }
	let body = match id {
		"turn-live-review" =>
			"Check the route for obstacles and ask the reviewer for a step-free approach.",
		"approach-review" => "Verify the slope and note the access ramp.",
		"turn-1-table" => "09:12   3.2 m\n15:26   0.8 m",
		"turn-1-locations" => "Chart station 12\nHeights in metres, times at the station",
		"turn-live-table" => "Start at Praça do Comércio\nWalk east to Alfama",
		"turn-live-locations" => "Miradouro de Santa Luzia\nLargo das Portas do Sol",
		"viewpoint-1" => "Agent: /root/viewpoint\n\nEvent: started",
		"viewpoint-2" | "viewpoint-4" => "Agent: /root/viewpoint\n\nEvent: interacted",
		"viewpoint-3" => "**Latest reply**\n\nThe lane climbs steeply. I am checking the ramp.",
		"turn-1-files" | "turn-1-search" => "chart.csv\nstations.md",
		"turn-live-files" | "turn-live-search" => "route.md\nlandmarks.csv",
		_ => return AgentActivityDetailResult::Unavailable,
	};
	AgentActivityDetailResult::Available {
		text: body.into(),
		truncated: false,
		offset: 0,
		next: None,
	}
}
