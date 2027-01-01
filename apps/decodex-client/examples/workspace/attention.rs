//! Manual acceptance fixture. All data lives below the disposable workspace root.
//! Native requests are inert. Work decisions and assessments use the real store.
use std::fs;

use sha2::{Digest as _, Sha256};

use crate::{
	DecodexRoot, EntityId, ProjectDto, QueryPayload, QueryResultPayload, Result, ServerId, TempDir,
	Workspace,
};
use decodex_core::work::{
	FeedbackKind, MethodCheck, MethodDecision, MethodResult, PlanStep, ResultSource, ReviewPoint,
	Work, WorkAssessment, WorkCommand, WorkFeedback, WorkPlan, WorkRequirements, WorkResult,
	WorkState,
};
#[cfg(test)] use decodex_core::work::{PlanChoice, WorkMapQuery, WorkNoticeKind, WorkScope};
use decodex_database::{
	AgentDispatchState, AgentWorkItem, AgentWorkKind, AgentWorkStatus, SqliteStore,
};
use decodex_protocol::{
	AgentActionDto, AgentPendingEventDto, AgentRequestResult, AgentRequestText, AssistantWake,
	UsageEvidenceResult, UsageEvidenceScope, UsageEvidenceTotals, WorkDetailResult,
};
#[cfg(test)]
use decodex_protocol::{
	AgentClient, AgentCommandResponse, AgentSnapshotDto, AgentSnapshotResult, IdempotencyKey,
};

impl Workspace {
	pub(super) async fn add_attention(
		&mut self,
		home: &TempDir,
		plans: bool,
		methods: bool,
	) -> Result<()> {
		let store = SqliteStore::open(&DecodexRoot::from_home(home.path())?.paths())?;
		let folder = home.path().join("Travel");

		fs::create_dir(&folder)?;

		self.snapshot.projects.push(ProjectDto {
			id: "travel".into(),
			name: "Travel".into(),
			directory: folder.display().to_string(),
			agent_ids: vec!["lisbon".into()],
			lead_agent_id: Some("lisbon".into()),
			native_project_id: None,
		});
		self.register_attention_projects(&store).await?;

		for (id, owner, project, title, question) in [
			("report", "tides", "field-notes", "Tide chart guide", None),
			(
				"visit",
				"tides",
				"field-notes",
				"Friday field visit",
				Some("Should we photograph the gauge at low tide or high tide?"),
			),
			(
				"route",
				"lisbon",
				"travel",
				"Lisbon walking route",
				Some("Is a longer walk acceptable if it avoids stairs?"),
			),
		] {
			let work = Work {
				id: id.into(),
				owner_agent_id: owner.into(),
				project_id: Some(project.into()),
				title: title.into(),
				state: WorkState::Open,
				requirements: WorkRequirements {
					id: "r1".into(),
					goal: title.into(),
					criteria: "Check the times and record any limits.".into(),
					source: "explicit-user-decision".into(),
				},
				assessment: None,
				user_hold: false,
				reason: None,
				resume_condition: None,
			};

			store
				.apply_work_command(
					owner.into(),
					format!("create-{id}"),
					WorkCommand::Create { work },
					true,
				)
				.await?;

			if let Some(text) = question {
				store
					.apply_work_command(
						owner.into(),
						format!("ask-{id}"),
						WorkCommand::AskDecision {
							id: format!("question-{id}"),
							work_id: id.into(),
							expected_requirements: "r1".into(),
							question: text.into(),
						},
						true,
					)
					.await?;
			}
		}

		add_accepted_guide(&store).await?;

		if methods {
			add_method(&store).await?;

			*self.snapshot.agents = store.agents().await?;
		}
		if plans {
			add_plans(&store).await?;
		}

		*self.snapshot.work_status = store.work_status().await?;
		self.work = Some(store);

		self.snapshot.pending_events.push(AgentPendingEventDto {
			id: 901,
			source_event_id: "fixture-approval".into(),
			work_item_id: "stations".into(),
			event_kind: "permission_pending".into(),
			created_at_micros: crate::now(),
			is_blocking: None,
			delivery_claimed: false,
		});

		Ok(())
	}

	async fn register_attention_projects(&self, store: &SqliteStore) -> Result<()> {
		for project in &self.snapshot.projects {
			store
				.register_project(
					project.id.clone(),
					project.name.clone(),
					project.directory.clone(),
				)
				.await?;

			let id = project.lead_agent_id.clone().ok_or("The example needs a project lead.")?;

			store
				.create_agent_work_item(AgentWorkItem {
					id: id.clone(),
					parent_goal_id: None,
					kind: AgentWorkKind::Goal,
					title: project.name.clone(),
					instructions: "Review the example.".into(),
					codex_thread_id: None,
					active_turn_id: None,
					status: AgentWorkStatus::Open,
					dispatch_state: AgentDispatchState::Idle,
					next_check_at_micros: None,
					created_at_micros: 1,
					updated_at_micros: 1,
				})
				.await?;
			store.bind_agent_thread(id.clone(), format!("{id}-thread")).await?;
			store.set_project_lead(project.id.clone(), id).await?;
		}

		Ok(())
	}

	pub(super) async fn manage(&mut self, action: AgentActionDto, key: &str) -> Option<EntityId> {
		let AgentActionDto::ManageWork { agent_id, command } = action else { return None };
		let store = self.work.as_ref()?;

		store.apply_work_command(agent_id.as_str().into(), key.into(), command, true).await.ok()?;

		*self.snapshot.work_status = store.work_status().await.ok()?;

		Some(agent_id)
	}

	pub(super) async fn route(
		&mut self,
		server: &ServerId,
		query: QueryPayload,
	) -> Option<QueryResultPayload> {
		let Some(store) = &self.work else { return self.query(server, query) };

		Some(match query {
			QueryPayload::GetUsageEvidence { scope } => {
				let saved = store
					.read_usage_evidence(
						matches!(scope, UsageEvidenceScope::Agent { .. }),
						scope.id().as_str().into(),
					)
					.await
					.ok()??;

				QueryResultPayload::UsageEvidence(UsageEvidenceResult::Available {
					source: self.snapshot.runtime_source.clone()?,
					scope,
					totals: UsageEvidenceTotals {
						turns: saved.turns,
						token_turns: saved.token_turns,
						duration_turns: saved.duration_turns,
						shared_turns: saved.shared_turns,
						unattributed_turns: saved.unattributed_turns,
						input_tokens: saved.input_tokens,
						output_tokens: saved.output_tokens,
						duration_ms: saved.duration_ms,
					},
					sources: vec![],
					sources_truncated: saved.turns != 0,
				})
			},
			QueryPayload::ListWorkMethods { owner_id, project_id } =>
				QueryResultPayload::WorkMethods(
					store
						.retained_methods(
							owner_id.as_str().into(),
							project_id.map(|id| id.as_str().into()),
						)
						.await
						.ok(),
				),
			QueryPayload::ListWork(q) =>
				QueryResultPayload::WorkPage(store.work_page(q).await.ok()),
			QueryPayload::GetWorkMap(q) =>
				QueryResultPayload::WorkMap(store.work_map(q).await.ok()),
			QueryPayload::GetWorkDetail { work_id, digest: None, offset: 0 } => {
				let data = store.work_portfolio(Some(work_id.as_str().into())).await.ok()?;
				let text = serde_json::to_string(&data).ok()?;

				assert!(text.len() <= decodex_protocol::WORK_DETAIL_PAGE_BYTES);

				let digest =
					Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();

				QueryResultPayload::WorkDetail(WorkDetailResult::Page {
					digest,
					offset: 0,
					total_bytes: text.len(),
					text,
					next_offset: None,
				})
			},
			QueryPayload::GetAgentRequest { event_id: 901 }
				if !self.snapshot.pending_events.is_empty() =>
			{
				let json = serde_json::json!({"command":"cat station-times.csv","reason":"Check the station time zone.","availableDecisions":["accept","decline"]});

				QueryResultPayload::AgentRequest(AgentRequestResult::Available {
					event_id: 901,
					work_id: "stations".into(),
					method: "item/commandExecution/requestApproval".into(),
					request_json: AgentRequestText::new(json.to_string()).ok()?,
				})
			},
			rest => return self.query(server, rest),
		})
	}
}

async fn add_plans(store: &SqliteStore) -> Result<()> {
	for (i, title) in [
		"Visit schedule",
		"Tide chart audit",
		"Gauge photos",
		"Harbor comparison",
		"Accessible Lisbon walk",
	]
	.into_iter()
	.enumerate()
	{
		let (agent, project) = if i == 4 { ("lisbon", "travel") } else { ("tides", "field-notes") };
		let plan = WorkPlan {
			title: title.into(),
			project_id: Some(project.into()),
			source: "Prepare a plan for review.".into(),
			steps: vec![
				PlanStep {
					key: "sources".into(),
					title: "Check references".into(),
					goal: format!("Find the latest sources for {title}."),
					criteria: "Each source has a date.".into(),
					depends_on: vec![],
				},
				PlanStep {
					key: "recommendation".into(),
					title: "Compare options".into(),
					goal: "Recommend one option and list its limits.".into(),
					criteria: "Cite the references for the recommendation.".into(),
					depends_on: vec!["sources".into()],
				},
			],
		};

		store
			.apply_work_command(
				agent.into(),
				format!("plan-{i}"),
				WorkCommand::ProposePlan { plan },
				true,
			)
			.await?;
	}

	Ok(())
}

async fn add_method(store: &SqliteStore) -> Result<()> {
	let today = store.work_status().await?.local_day;
	let observation = |id: &str, finding: &str, feedback| WorkCommand::RecordFeedback {
		entry: WorkFeedback {
			id: id.into(),
			work_id: "report".into(),
			requirements_id: "r1".into(),
			result_id: "chart".into(),
			observed_on: today.clone(),
			finding: finding.into(),
			source: Some("Lisbon harbor station log".into()),
			feedback,
		},
	};
	let plan = ReviewPoint {
		id: "same-zone".into(),
		work_id: "report".into(),
		requirements_id: "r1".into(),
		result_id: "chart".into(),
		review_on: today.clone(),
		expected: "Compare predicted and observed high tide in the same time zone.".into(),
		methods: Some(Box::new(MethodCheck {
			feedback_id: "offset".into(),
			case_name: "Lisbon afternoon tide".into(),
			scope: "Tide charts".into(),
			baseline: "Read the time as printed. High tide at 15:10.".into(),
			proposed: "Convert station time to local time before comparison. High tide at 16:10."
				.into(),
		})),
	};

	for (id, command) in [
		("offset", observation("offset", "The station chart used UTC.", FeedbackKind::Correction)),
		("plan-check", WorkCommand::PlanReview { point: plan }),
		(
			"verified",
			observation(
				"verified",
				"The gauge peaked at 16:12 local time.",
				FeedbackKind::Methods {
					review_id: "same-zone".into(),
					result: MethodResult::Proposed,
					decision: MethodDecision::Narrow {
						scope: "Harbor stations with a published UTC offset".into(),
					},
				},
			),
		),
	] {
		store.apply_work_command("tides".into(), id.into(), command, true).await?;
	}

	store
		.schedule_agent_wake(
			"tides".into(),
			"watch".into(),
			AssistantWake {
				id: "Tide chart review".into(),
				instruction: "Recheck the guide when the station evidence changes.".into(),
				authority_event_id: 0,
				due_at_micros: Some(crate::now() + 3_600_000_000),
				interval_seconds: Some(3_600),
				review_criteria: None,
				watch_thread_ids: Vec::new(),
				watch_work_id: Some("report".into()),
			},
		)
		.await?;

	Ok(())
}

async fn add_accepted_guide(store: &SqliteStore) -> Result<()> {
	let result = WorkResult {
		id: "chart".into(),
		work_id: "report".into(),
		agent_id: "tides".into(),
		requirements_id: "r1".into(),
		instruction_id: None,
		native_contribution_id: None,
		summary: "The guide distinguishes high and low water.".into(),
		source: ResultSource::NativeItem {
			thread_id: "tides-thread".into(),
			turn_id: "turn-1".into(),
			item_id: "example".into(),
		},
		limits: "Example readings only.".into(),
	};

	store
		.apply_work_command(
			"tides".into(),
			"record".into(),
			WorkCommand::RecordResult { result },
			true,
		)
		.await?;

	let assessment = WorkAssessment {
		requirements_id: "r1".into(),
		result_ids: vec!["chart".into()],
		input_check_ids: vec![],
		summary: "The station times and heights match the example chart.".into(),
		limits: "The readings are for practice only.".into(),
	};

	store
		.apply_work_command(
			"tides".into(),
			"accept".into(),
			WorkCommand::Complete {
				work_id: "report".into(),
				expected_requirements: "r1".into(),
				assessment,
			},
			true,
		)
		.await?;

	Ok(())
}

#[tokio::test]
async fn answering_from_one_project_leaves_the_other_decision_and_the_approval_intact() -> Result<()>
{
	let (home, profile, listener) = super::workspace().await?;
	let field = home.path().join("Field Notes");

	fs::create_dir(&field)?;

	let mut data = Workspace::new(field.display().to_string());

	data.add_team();
	data.add_attention(&home, true, false).await?;

	let server = super::serve_workspace(profile.clone(), listener, data);
	let desktop = async {
		let client = AgentClient::new(profile);
		let query = WorkMapQuery { scope: WorkScope::Project("travel".into()), after: None };
		let map = client.work_map(query.clone()).await?.unwrap();

		assert_eq!(map.page.works.len(), 1);
		assert_eq!(map.page.works[0].id, "route");
		assert!(map.page.works[0].question.is_some());

		let AgentSnapshotResult::Available(before) = client.query().await? else {
			panic!("snapshot")
		};
		let destinations = |s: &AgentSnapshotDto| {
			s.work_status
				.notices
				.iter()
				.filter(|n| n.kind == WorkNoticeKind::Decision)
				.map(|n| n.target.clone())
				.collect::<Vec<_>>()
		};

		assert_eq!(destinations(&before), ["route", "visit"]);

		answer_route_twice(&client).await?;

		let AgentSnapshotResult::Available(after) = client.query().await? else {
			panic!("updated snapshot")
		};

		assert_eq!(destinations(&after), ["visit"]);
		assert_eq!(before.work_status.revision + 1, after.work_status.revision);
		assert_eq!(before.pending_events, after.pending_events);
		assert_eq!(after.pending_events[0].work_item_id, "stations");
		assert_eq!(
			before.work_status.first(WorkNoticeKind::Delivery),
			after.work_status.first(WorkNoticeKind::Delivery)
		);
		assert!(client.work_map(query).await?.unwrap().page.works[0].question.is_none());

		// The last reminder must open its own instructions, not the first
		// entry in the current project. Saving it must not start any work.
		let all = client.work_map(WorkMapQuery::default()).await?.unwrap();

		assert_eq!(all.proposals.len(), 5);
		assert!(all.draft.is_none());

		let last = &all.proposals[4];

		assert_eq!(last.title, "Accessible Lisbon walk");
		assert_eq!(last.project_id.as_deref(), Some("travel"));

		let select = WorkMapQuery { scope: WorkScope::Plan(last.id.clone()), after: None };
		let view = client.work_map(select.clone()).await?.unwrap();

		assert!(last.matches(view.draft.as_deref().unwrap()));

		let save = AgentActionDto::ManageWork {
			agent_id: EntityId::new(&last.owner_agent_id).unwrap(),
			command: WorkCommand::ResolvePlan {
				proposal_id: last.id.clone(),
				expected_project_id: last.project_id.clone(),
				choice: PlanChoice::Save,
			},
		};

		assert!(matches!(
			client.execute(save, IdempotencyKey::new("save-walk").unwrap()).await?,
			AgentCommandResponse::Accepted { .. }
		));

		let saved = client.work_map(select).await?.unwrap();

		assert!(saved.draft.is_none());
		assert_eq!(saved.page.works.len(), 2);
		assert!(
			saved
				.page
				.works
				.iter()
				.all(|w| w.plan.as_ref().is_some_and(|p| !p.started && p.id == last.id))
		);

		let AgentSnapshotResult::Available(done) = client.query().await? else {
			panic!("saved snapshot")
		};

		assert_eq!(
			done.work_status.notices,
			after
				.work_status
				.notices
				.into_iter()
				.filter(|n| n.target != last.id)
				.collect::<Vec<_>>()
		);
		assert_eq!(done.pending_events, before.pending_events);

		Ok(())
	};

	tokio::select! {
		error = server => error,
		result = desktop => result,
	}
}

#[cfg(test)]
async fn answer_route_twice(client: &AgentClient) -> Result<()> {
	let action = AgentActionDto::ManageWork {
		agent_id: EntityId::new("lisbon").unwrap(),
		command: WorkCommand::AnswerDecision {
			id: "question-route".into(),
			work_id: "route".into(),
			expected_requirements: "r1".into(),
			answer: "Yes, avoid stairs.".into(),
		},
	};

	for _ in 0..2 {
		assert!(
			matches!(client.execute(action.clone(), IdempotencyKey::new("answer-route").unwrap()).await?,
				AgentCommandResponse::Accepted { work_id } if work_id.as_str() == "lisbon")
		);
	}

	Ok(())
}

#[tokio::test]
async fn choosing_a_method_saves_only_the_new_goal_and_the_explicit_reference() -> Result<()> {
	let (home, profile, listener) = super::workspace().await?;
	let field = home.path().join("Field Notes");

	fs::create_dir(&field)?;

	let mut data = Workspace::new(field.display().to_string());

	data.add_team();
	data.add_attention(&home, false, true).await?;

	let server = super::serve_workspace(profile.clone(), listener, data);
	let desktop = async {
		let client = AgentClient::new(profile);
		let owner = EntityId::new("tides").expect("owner");
		let project = EntityId::new("field-notes").expect("project");
		let methods = client
			.retained_methods(owner.clone(), Some(project.clone()))
			.await?
			.expect("available method choices");

		assert_eq!(methods.len(), 1);

		let method = &methods[0];

		assert_eq!(method.work_id, "report");
		assert!(method.scope.contains("UTC offset"));
		assert!(
			client.retained_methods(owner.clone(), None).await?.expect("no project").is_empty()
		);

		let AgentSnapshotResult::Available(before) = client.query().await? else {
			panic!("snapshot")
		};
		let criteria = "Compare morning peaks in the station time zone.";
		let title = "Next harbor survey";
		let work = Work {
			id: "survey".into(),
			owner_agent_id: owner.as_str().into(),
			project_id: Some(project.as_str().into()),
			title: title.into(),
			state: WorkState::Open,
			requirements: WorkRequirements {
				id: "survey-v1".into(),
				goal: title.into(),
				criteria: criteria.into(),
				source: method.reference(),
			},
			assessment: None,
			user_hold: false,
			reason: None,
			resume_condition: None,
		};
		let save =
			AgentActionDto::ManageWork { agent_id: owner, command: WorkCommand::Create { work } };

		assert!(matches!(
			client.execute(save, IdempotencyKey::new("save-survey").expect("save")).await?,
			AgentCommandResponse::Accepted { .. }
		));

		let work_id = EntityId::new("survey").expect("saved goal");
		let detail = client.work_detail(work_id.clone()).await?;
		let usage = client.usage_evidence(UsageEvidenceScope::Work { work_id }).await?;

		assert!(
			matches!(usage, UsageEvidenceResult::Available { totals, .. } if totals.turns == 0)
		);
		assert_eq!(detail.method_origin.as_ref(), Some(method));
		assert_eq!(detail.works[0].requirements.criteria, criteria);
		assert!(
			detail.results.is_empty()
				&& detail.feedback.is_empty()
				&& detail.collaborations.is_empty()
		);

		let AgentSnapshotResult::Available(after) = client.query().await? else {
			panic!("updated snapshot")
		};

		assert_eq!(after.pending_events, before.pending_events);
		assert_eq!(after.work_status.revision, before.work_status.revision + 1);

		Ok(())
	};

	tokio::select! {
		error = server => error,
		result = desktop => result,
	}
}
