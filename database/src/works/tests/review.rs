use super::*;
use decodex_core::work::WorkNoticeKind;

async fn assistant(store: &SqliteStore) {
	store
		.create_assistant(AgentWorkItem {
			id: "assistant".into(),
			parent_goal_id: None,
			kind: AgentWorkKind::Goal,
			title: "Assistant".into(),
			instructions: "Keep the user informed".into(),
			codex_thread_id: None,
			active_turn_id: None,
			status: AgentWorkStatus::Wait,
			dispatch_state: AgentDispatchState::Idle,
			next_check_at_micros: None,
			created_at_micros: 1,
			updated_at_micros: 1,
		})
		.await
		.unwrap();
}

fn share(agent: &str, shared: bool) -> WorkCommand {
	WorkCommand::ShareOverview {
		work_id: "venue".into(),
		expected_requirements: "r1".into(),
		assistant_id: agent.into(),
		shared,
	}
}
fn ask() -> WorkCommand {
	WorkCommand::AskDecision {
		id: "capacity".into(),
		work_id: "venue".into(),
		expected_requirements: "r1".into(),
		question: "Should we include the 20 additional campers?".into(),
	}
}
fn answer() -> WorkCommand {
	WorkCommand::AnswerDecision {
		id: "capacity".into(),
		work_id: "venue".into(),
		expected_requirements: "r1".into(),
		answer: "Include all 80 campers.".into(),
	}
}
fn decisions() -> WorkQuery {
	WorkQuery { filter: WorkFilter::Decision, ..Default::default() }
}

fn reply_and_continue(id: &str) -> WorkCommand {
	WorkCommand::Start {
		work_id: "venue".into(),
		expected_requirements: "r1".into(),
		reply: Some(decodex_core::work::DecisionReply {
			id: id.into(),
			answer: "Include all 80 campers.".into(),
		}),
	}
}

#[tokio::test]
async fn answers_start_and_resume_once_on_the_same_owner_and_revision() {
	let (_home, store) = persistent_store();
	agents(&store).await;
	apply(&store, "sage", "save", WorkCommand::Create { work: work("venue", "sage") }).await;
	let read = || store.work_portfolio(Some("venue".into()));
	let pending = || store.list_agent_wake_events("sage".into(), 10);
	for id in ["first", "next"] {
		let mut q = ask();
		if let WorkCommand::AskDecision { id: question, .. } = &mut q {
			*question = id.into();
		}
		apply(&store, "sage", &format!("ask-{id}"), q).await;
		let status = store.work_status().await.unwrap();
		assert_eq!(
			status.first(WorkNoticeKind::Decision).unwrap().question_owner.as_deref(),
			Some("sage")
		);
		assert_eq!(read().await.unwrap().continue_after.as_deref(), Some(id));
		let request = reply_and_continue(id);
		for _ in 0..2 {
			apply(&store, "sage", id, request.clone()).await;
		}
		assert!(
			store.apply_work_command("sage".into(), "again".into(), request, true).await.is_err()
		);
		let events = pending().await.unwrap();
		assert_eq!(events.len(), 1);
		let payload: serde_json::Value = serde_json::from_str(&events[0].payload).unwrap();
		assert_eq!(payload["decision"]["id"], id);
		assert_eq!(payload["decision"]["question"], "Should we include the 20 additional campers?");
		assert_eq!(payload["decision"]["answer"], "Include all 80 campers.");
		assert_eq!(payload["workId"], "venue");
		assert_eq!(read().await.unwrap().next, Some(decodex_core::work::WorkNext::Assigned));
		store.begin_agent_dispatch_with_events("sage".into(), vec![events[0].id]).await.unwrap();
		store.acknowledge_agent_dispatch("sage".into(), id.into()).await.unwrap();
		assert_eq!(
			store
				.assigned_work_goals("sage".into(), "sage".into(), [id.into()].into())
				.await
				.unwrap()
				.len(),
			1
		);
		store
			.dispose_agent_event(
				events[0].id,
				crate::AgentDisposition::Resolved,
				"Applied the answer.".into(),
				None,
			)
			.await
			.unwrap();
		store.complete_agent_turn("sage".into(), id.into()).await.unwrap();
	}
	assert!(pending().await.unwrap().is_empty());
	assert!(store.list_agent_wake_events("iris".into(), 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_pending_assignment_cannot_be_sent_twice_and_a_revised_question_cannot_start_it() {
	let (_home, store) = persistent_store();
	agents(&store).await;
	apply(&store, "sage", "assign", WorkCommand::Assign { work: work("venue", "sage") }).await;
	apply(&store, "sage", "ask", ask()).await;
	let read = || store.work_portfolio(Some("venue".into()));
	let send = || {
		store.apply_work_command("sage".into(), "send".into(), reply_and_continue("capacity"), true)
	};
	assert!(read().await.unwrap().continue_after.is_none());
	assert!(send().await.is_err());
	assert_eq!(store.list_agent_wake_events("sage".into(), 10).await.unwrap().len(), 1);
	assert!(read().await.unwrap().decisions[0].answer.is_none());
	apply(
		&store,
		"sage",
		"change",
		WorkCommand::Revise {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			requirements: requirements("r2"),
		},
	)
	.await;
	assert!(send().await.is_err());
	assert!(store.list_agent_wake_events("sage".into(), 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_changed_gate_rolls_back_the_answer_and_allows_save_only() {
	let (_home, store) = persistent_store();
	agents(&store).await;
	apply(&store, "sage", "save", WorkCommand::Create { work: work("venue", "sage") }).await;
	apply(&store, "sage", "ask", ask()).await;
	let read = || store.work_portfolio(Some("venue".into()));
	let send = |owner: &str, user| {
		store.apply_work_command(owner.into(), "send".into(), reply_and_continue("capacity"), user)
	};
	assert!(send("sage", false).await.is_err());
	assert!(send("iris", true).await.is_err());
	let mut q = ask();
	if let WorkCommand::AskDecision { id, .. } = &mut q {
		*id = "another".into();
	}
	apply(&store, "sage", "another", q).await;
	assert!(read().await.unwrap().continue_after.is_none());
	assert!(send("sage", true).await.is_err());
	assert!(read().await.unwrap().decisions.iter().all(|d| d.answer.is_none()));
	apply(&store, "sage", "local", answer()).await;
	assert_eq!(read().await.unwrap().continue_after.as_deref(), Some("another"));
	apply(
		&store,
		"sage",
		"pause",
		WorkCommand::SetHold {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			held: true,
		},
	)
	.await;
	assert!(read().await.unwrap().continue_after.is_none());
	assert!(
		store
			.apply_work_command("sage".into(), "send".into(), reply_and_continue("another"), true)
			.await
			.is_err()
	);
	assert!(store.list_agent_wake_events("sage".into(), 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn assistant_grants_are_revision_bound_header_only_and_never_injected_into_chat() {
	let (_home, store) = persistent_store();
	agents(&store).await;
	assistant(&store).await;
	for i in 0..102 {
		let id = format!("other-{i}");
		apply(&store, "iris", &id, WorkCommand::Create { work: work(&id, "iris") }).await;
	}
	apply(&store, "sage", "venue", WorkCommand::Create { work: work("venue", "sage") }).await;
	apply(
		&store,
		"sage",
		"venue-block",
		WorkCommand::SetState {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			state: WorkState::Blocked,
			reason: Some("Personal contact information".into()),
			resume_condition: Some("Get family details".into()),
		},
	)
	.await;
	apply(&store, "sage", "ask", ask()).await;
	let page = || store.assistant_work_page("assistant".into(), WorkQuery::default());
	assert!(page().await.unwrap().works.is_empty());
	for (actor, grant, user) in
		[("sage", "assistant", false), ("iris", "assistant", true), ("sage", "iris", true)]
	{
		assert!(
			store
				.apply_work_command(actor.into(), "share".into(), share(grant, true), user)
				.await
				.is_err()
		);
	}
	apply(&store, "sage", "share", share("assistant", true)).await;
	let shared = page().await.unwrap();
	assert_eq!(shared.works.len(), 1);
	assert!(shared.next_after.is_none());
	let card = &shared.works[0];
	assert_eq!(card.next, WorkNext::Decision);
	assert_eq!(card.title, "venue");
	assert!(
		card.reason.is_none()
			&& card.question.is_none()
			&& card.resume_condition.is_none()
			&& card.result_id.is_none()
	);
	let search = |term: &str| WorkQuery { search: term.into(), ..Default::default() };
	for term in ["additional campers", "FAMILY DETAILS", "personal contact"] {
		let query = search(term);
		let page = store.work_page(query.clone()).await.unwrap();
		assert!(page.matches_query(&query));
		assert_eq!(page.works.len(), 1);
		assert_eq!(page.works[0].id, "venue");
		let hit = page.works[0].search_excerpt.as_deref().unwrap();
		assert!(hit.to_lowercase().contains(&term.to_lowercase()));
		assert!(
			store.agent_work_page("sage".into(), query.clone()).await.unwrap().works.is_empty()
		);
		assert!(
			store.assistant_work_page("assistant".into(), query).await.unwrap().works.is_empty()
		);
	}
	assert!(
		store
			.agent_work_page("assistant".into(), WorkQuery::default())
			.await
			.unwrap()
			.works
			.is_empty()
	);
	let detail =
		store.agent_work_portfolio("assistant".into(), Some("venue".into())).await.unwrap();
	assert!(detail.works.is_empty() && detail.decisions.is_empty() && detail.materials.is_empty());
	let turn = store.agent_turn_work("assistant".into(), &[]).await.unwrap().unwrap();
	assert!(turn.works.is_empty() && turn.decisions.is_empty());
	let local = store.work_portfolio(Some("venue".into())).await.unwrap();
	assert_eq!(local.overview_grants[0].assistant_id, "assistant");
	assert_eq!(store.work_page(WorkQuery::default()).await.unwrap().works[0].id, "venue");
	let owner = store.agent_work_portfolio("sage".into(), Some("venue".into())).await.unwrap();
	assert!(owner.overview_grants.is_empty());
	assert_eq!(owner.decisions.len(), 1);
	apply(&store, "sage", "unshare", share("assistant", false)).await;
	assert!(page().await.unwrap().works.is_empty());
	// Replaying the old grant receipt cannot restore a revoked permission.
	apply(&store, "sage", "share", share("assistant", true)).await;
	assert!(page().await.unwrap().works.is_empty());
	apply(&store, "sage", "share-again", share("assistant", true)).await;
	apply(
		&store,
		"sage",
		"revision",
		WorkCommand::Revise {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			requirements: requirements("r2"),
		},
	)
	.await;
	assert!(page().await.unwrap().works.is_empty());
	assert!(store.work_page(decisions()).await.unwrap().works.is_empty());
	for term in ["additional campers", "family details", "personal contact"] {
		assert!(store.work_page(search(term)).await.unwrap().works.is_empty());
	}
	assert!(store.apply_work_command("sage".into(), "stale".into(), answer(), true).await.is_err());
	let current = store.work_portfolio(Some("venue".into())).await.unwrap();
	assert!(current.overview_grants.is_empty());
	assert_eq!(current.decisions[0].requirements_id, "r1");
}

#[tokio::test]
async fn only_the_user_can_answer_and_the_answer_does_not_complete_or_dispatch() {
	let (home, store) = persistent_store();
	agents(&store).await;
	apply(&store, "sage", "venue", WorkCommand::Create { work: work("venue", "sage") }).await;
	apply(
		&store,
		"sage",
		"receipt",
		WorkCommand::RecordResult { result: result("itinerary", "venue", "r1", "sage", None) },
	)
	.await;
	store.apply_work_command("sage".into(), "ask".into(), ask(), false).await.unwrap();
	let finish = WorkCommand::Complete {
		work_id: "venue".into(),
		expected_requirements: "r1".into(),
		assessment: assessment("r1", &["itinerary"]),
	};
	assert!(
		store
			.apply_work_command("sage".into(), "finish".into(), finish.clone(), false)
			.await
			.is_err()
	);
	assert!(
		store.apply_work_command("sage".into(), "answer".into(), answer(), false).await.is_err()
	);
	assert!(
		store.apply_work_command("iris".into(), "answer".into(), answer(), true).await.is_err()
	);
	assert!(store.agent_work_page("iris".into(), decisions()).await.unwrap().works.is_empty());
	drop(store);
	let store = SqliteStore::open_test(&home.path().join("work.db")).unwrap();
	let pending = store.work_page(decisions()).await.unwrap();
	assert!(pending.works[0].question.as_ref().unwrap().contains("20 additional"));
	apply(&store, "sage", "answer", answer()).await;
	apply(&store, "sage", "answer", answer()).await;
	assert!(
		store.apply_work_command("sage".into(), "different".into(), answer(), true).await.is_err()
	);
	let current = store.agent_work_portfolio("sage".into(), Some("venue".into())).await.unwrap();
	assert_eq!(current.works[0].state, WorkState::Open);
	assert_eq!(current.decisions.len(), 1);
	assert_eq!(current.decisions[0].answer.as_deref(), Some("Include all 80 campers."));
	assert!(store.work_page(decisions()).await.unwrap().works.is_empty());
	let search = WorkQuery { search: "additional campers".into(), ..Default::default() };
	assert!(store.work_page(search).await.unwrap().works.is_empty());
	assert!(store.list_agent_wake_events("sage".into(), 100).await.unwrap().is_empty());
	apply(&store, "sage", "finish", finish).await;
}

#[tokio::test]
async fn keeping_a_response_is_user_only_atomic_and_never_dispatches() {
	use decodex_core::work::KeptResponse;
	let (_home, store) = persistent_store();
	agents(&store).await;
	let source = KeptResponse {
		id: "response".into(),
		project_id: None,
		title: "Review venue".into(),
		criteria: "Check the seating plan".into(),
		thread_id: "sage".into(),
		turn_id: "turn".into(),
		item_id: "answer".into(),
		excerpt: "The hall has 78 seats".into(),
	};
	let command = || WorkCommand::KeepResponse { response: source.clone() };
	assert!(
		store
			.apply_work_command("sage".into(), "automatic".into(), command(), false)
			.await
			.is_err()
	);
	assert!(
		store.apply_work_command("iris".into(), "other".into(), command(), true).await.is_err()
	);
	assert!(
		store
			.apply_work_command(
				"sage".into(),
				"wrong-project".into(),
				WorkCommand::KeepResponse {
					response: KeptResponse { project_id: Some("other".into()), ..source.clone() }
				},
				true
			)
			.await
			.is_err()
	);
	assert!(store.work_page(WorkQuery::default()).await.unwrap().works.is_empty());
	apply(&store, "sage", "keep", command()).await;
	apply(&store, "sage", "keep", command()).await;
	let view = store.work_portfolio(Some("response".into())).await.unwrap();
	assert_eq!(view.works.len(), 1);
	assert_eq!(view.results.len(), 1);
	assert_eq!(view.awaiting_assessment, ["response"]);
	assert_eq!(view.next, Some(decodex_core::work::WorkNext::Review));
	assert_eq!(view.results[0].summary, source.excerpt);
	assert!(store.list_agent_wake_events("sage".into(), 10).await.unwrap().is_empty());
	// Force a Result ID collision after the Work insert. The insert must roll back too.
	apply(
		&store,
		"sage",
		"old-result",
		WorkCommand::RecordResult { result: result("occupied", "response", "r1", "sage", None) },
	)
	.await;
	assert!(
		store
			.apply_work_command(
				"sage".into(),
				"collision".into(),
				WorkCommand::KeepResponse {
					response: KeptResponse { id: "occupied".into(), ..source }
				},
				true
			)
			.await
			.is_err()
	);
	assert!(store.work_portfolio(Some("occupied".into())).await.unwrap().works.is_empty());
	assert!(store.agent_turn_work("sage".into(), &[]).await.unwrap().is_none());
	// The record is still a valid target when the user explicitly requests collaboration.
	let WorkCommand::Request { mut request } = transport_request() else { unreachable!() };
	request.work_id = "response".into();
	apply(&store, "sage", "delegate", WorkCommand::Request { request }).await;
	let owner = store.agent_turn_work("sage".into(), &[]).await.unwrap().unwrap();
	assert_eq!(owner.works[0].id, "response");
	assert!(owner.results.is_empty());
	assert!(store.agent_turn_work("iris".into(), &[]).await.unwrap().is_none());
	let event = store.list_agent_wake_events("iris".into(), 10).await.unwrap()[0].id;
	let recipient = store.agent_turn_work("iris".into(), &[event]).await.unwrap().unwrap();
	assert_eq!(recipient.collaborations[0].id, "transport");
	assert_eq!(recipient.works[0].id, "response");
	assert!(recipient.results.is_empty());
}

#[tokio::test]
async fn only_local_completed_cards_include_the_current_acceptance_time() {
	let (_home, store) = persistent_store();
	agents(&store).await;
	assistant(&store).await;
	apply(&store, "sage", "create", WorkCommand::Create { work: work("venue", "sage") }).await;
	apply(&store, "sage", "share", share("assistant", true)).await;
	apply(
		&store,
		"sage",
		"evidence",
		WorkCommand::RecordResult { result: result("plan", "venue", "r1", "sage", None) },
	)
	.await;
	apply(
		&store,
		"sage",
		"accept",
		WorkCommand::Complete {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			assessment: assessment("r1", &["plan"]),
		},
	)
	.await;
	let detail = store.work_portfolio(Some("venue".into())).await.unwrap();
	let accepted = detail.acceptances[0].accepted_at_micros;
	let mut list = store.work_page(Default::default()).await.unwrap();
	let map = store.work_map(Default::default()).await.unwrap();
	assert_eq!(list.works[0].accepted_at_micros, Some(accepted));
	assert_eq!(map.page.works[0].accepted_at_micros, Some(accepted));
	assert!(map.matches_query(&Default::default()));
	for page in [
		store.agent_work_page("sage".into(), Default::default()).await.unwrap(),
		store.assistant_work_page("assistant".into(), Default::default()).await.unwrap(),
	] {
		assert_eq!(page.works[0].id, "venue");
		let wire = serde_json::to_value(&page.works[0]).unwrap();
		assert!(wire.get("accepted_at_micros").is_none());
		assert_eq!(
			serde_json::from_value::<decodex_core::work::WorkCard>(wire).unwrap(),
			page.works[0]
		);
	}
	assert!(store.agent_turn_work("sage".into(), &[]).await.unwrap().is_none());
	list.works[0].accepted_at_micros = None;
	assert!(list.matches_query(&Default::default()));
	list.works[0].accepted_at_micros = Some(0);
	assert!(!list.matches_query(&Default::default()));
	list.works[0].accepted_at_micros = Some(accepted);
	list.works[0].state = WorkState::Open;
	assert!(!list.matches_query(&Default::default()));
}

#[tokio::test]
async fn keep_the_original_acceptance_when_criteria_change_and_only_reuse_checked_results() {
	let (home, store) = persistent_store();
	agents(&store).await;
	apply(&store, "sage", "create", WorkCommand::Create { work: work("venue", "sage") }).await;
	apply(
		&store,
		"sage",
		"evidence",
		WorkCommand::RecordResult { result: result("plan", "venue", "r1", "sage", None) },
	)
	.await;
	let accept = |revision: &str, ids: &[&str]| WorkCommand::Complete {
		work_id: "venue".into(),
		expected_requirements: revision.into(),
		assessment: assessment(revision, ids),
	};
	assert!(
		store
			.apply_work_command("sage".into(), "dup".into(), accept("r1", &["plan", "plan"]), true)
			.await
			.is_err()
	);
	assert!(store.work_status().await.unwrap().notices.is_empty());
	let command = accept("r1", &["plan"]);
	apply(&store, "sage", "accepted", command.clone()).await;
	let accepted = store.work_status().await.unwrap();
	assert_eq!(accepted.notices.len(), 1);
	let receipt = accepted.first(WorkNoticeKind::Delivery).unwrap();
	assert_eq!(receipt.target, "venue");
	assert_eq!(receipt.sequence, accepted.revision);
	apply(&store, "sage", "accepted", command).await;
	assert_eq!(store.work_status().await.unwrap(), accepted);
	let mut revised = requirements("r2");
	revised.criteria = "Verify seating for 80".into();
	apply(
		&store,
		"sage",
		"revise",
		WorkCommand::Revise {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			requirements: revised.clone(),
		},
	)
	.await;
	assert!(store.work_status().await.unwrap().first(WorkNoticeKind::Delivery).is_none());
	assert!(
		store.work_page(Default::default()).await.unwrap().works[0].accepted_at_micros.is_none()
	);
	let mut request = transport_request();
	if let WorkCommand::Request { request } = &mut request {
		request.instruction.requirements_id = "r2".into();
		request.required = false;
	}
	apply(&store, "sage", "ask", request).await;
	let collaborator =
		store.agent_work_portfolio("iris".into(), Some("venue".into())).await.unwrap();
	assert_eq!(collaborator.works.len(), 1);
	assert!(collaborator.acceptances.is_empty());
	let w = store.work_portfolio(Some("venue".into())).await.unwrap();
	assert_eq!(w.acceptances.len(), 1);
	assert_eq!(w.acceptances[0].requirements, requirements("r1"));
	assert_eq!(w.acceptances[0].assessment, assessment("r1", &["plan"]));
	assert!(w.acceptances[0].by_user);
	assert!(w.works[0].assessment.is_none());
	assert_eq!(w.works[0].requirements, revised);
	assert!(w.reuses.is_empty());
	apply(
		&store,
		"sage",
		"reassess",
		WorkCommand::ReuseResult {
			work_id: "venue".into(),
			expected_requirements: "r2".into(),
			result_id: "plan".into(),
			assessment: "The floor plan includes 90 seats.".into(),
		},
	)
	.await;
	let collaborator =
		store.agent_work_portfolio("iris".into(), Some("venue".into())).await.unwrap();
	assert!(collaborator.reuses.is_empty());
	drop(store);
	let store = SqliteStore::open_test(&home.path().join("work.db")).unwrap();
	let detail = store.agent_work_portfolio("sage".into(), Some("venue".into())).await.unwrap();
	assert_eq!(detail.acceptances, w.acceptances);
	assert_eq!(detail.reuses.len(), 1);
	assert_eq!(detail.reuses[0].result_id, "plan");
	assert_eq!(detail.reuses[0].requirements_id, "r2");
	let command = accept("r2", &["plan"]);
	let reviewed = store.work_delivery("sage".into(), command.clone()).await.unwrap();
	store
		.accept_work_delivery("sage".into(), "second".into(), command, reviewed.version)
		.await
		.unwrap();
	let latest = store.work_portfolio(Some("venue".into())).await.unwrap();
	let updated = store.work_status().await.unwrap();
	assert!(updated.first(WorkNoticeKind::Delivery).unwrap().sequence > receipt.sequence);
	assert_eq!(latest.acceptances.len(), 2);
	assert!(!latest.acceptances[0].by_user);
	assert_eq!(latest.acceptances[0].requirements, revised);
	assert_eq!(latest.acceptances[1], w.acceptances[0]);
	let map = store.work_map(Default::default()).await.unwrap();
	assert_eq!(map.page.works.len(), 1);
	assert_eq!(
		map.page.works[0].accepted_at_micros,
		Some(latest.acceptances[0].accepted_at_micros)
	);
}

#[tokio::test]
async fn work_notices_follow_the_current_question_and_skip_paused_or_replaced_requirements() {
	let (_home, s) = persistent_store();
	agents(&s).await;
	apply(&s, "sage", "create", WorkCommand::Create { work: work("venue", "sage") }).await;
	assert_eq!(s.work_status().await.unwrap().revision, 1);
	assert!(s.work_status().await.unwrap().first(WorkNoticeKind::Decision).is_none());
	apply(&s, "sage", "ask", ask()).await;
	let status = s.work_status().await.unwrap();
	let revision = status.revision;
	let first = status.first(WorkNoticeKind::Decision).unwrap();
	assert!(status.is_valid());
	let mut duplicate = status.clone();
	duplicate.notices.push(first.clone());
	assert!(!duplicate.is_valid());
	assert_eq!(first.target, "venue");
	assert_eq!(revision, 2);
	let hold = |held| WorkCommand::SetHold {
		work_id: "venue".into(),
		expected_requirements: "r1".into(),
		held,
	};
	apply(&s, "sage", "hold", hold(true)).await;
	assert!(s.work_status().await.unwrap().first(WorkNoticeKind::Decision).is_none());
	apply(&s, "sage", "release", hold(false)).await;
	assert_eq!(s.work_status().await.unwrap().first(WorkNoticeKind::Decision), Some(first));
	apply(&s, "sage", "answer", answer()).await;
	assert!(s.work_status().await.unwrap().first(WorkNoticeKind::Decision).is_none());
	let mut new_question = ask();
	if let WorkCommand::AskDecision { id, .. } = &mut new_question {
		*id = "another-question".into();
	}
	apply(&s, "sage", "ask-again", new_question).await;
	assert!(
		s.work_status().await.unwrap().first(WorkNoticeKind::Decision).unwrap().sequence
			> first.sequence
	);
	apply(
		&s,
		"sage",
		"change",
		WorkCommand::Revise {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			requirements: requirements("r2"),
		},
	)
	.await;
	assert!(s.work_status().await.unwrap().first(WorkNoticeKind::Decision).is_none());
}

#[tokio::test]
async fn delivery_rechecks_user_answers_inside_the_commit_and_replays_only_the_same_receipt() {
	let (_dir, s) = persistent_store();
	agents(&s).await;
	let actor = || "sage".to_owned();
	apply(&s, "sage", "start", WorkCommand::Create { work: work("event", "sage") }).await;
	apply(
		&s,
		"sage",
		"add",
		WorkCommand::RecordResult { result: result("estimate", "event", "r1", "sage", None) },
	)
	.await;
	let command = WorkCommand::Complete {
		work_id: "event".into(),
		expected_requirements: "r1".into(),
		assessment: assessment("r1", &["estimate"]),
	};
	assert!(s.work_delivery("iris".into(), command.clone()).await.is_err());
	assert!(s.apply_work_command(actor(), "bypass".into(), command.clone(), false).await.is_err());
	let before = s.work_delivery(actor(), command.clone()).await.unwrap();
	assert!(before.decisions.is_empty());
	apply(
		&s,
		"sage",
		"ask",
		WorkCommand::AskDecision {
			id: "period".into(),
			work_id: "event".into(),
			expected_requirements: "r1".into(),
			question: "Which period?".into(),
		},
	)
	.await;
	assert!(s.work_delivery(actor(), command.clone()).await.is_err());
	apply(
		&s,
		"sage",
		"answer",
		WorkCommand::AnswerDecision {
			id: "period".into(),
			work_id: "event".into(),
			expected_requirements: "r1".into(),
			answer: "May only".into(),
		},
	)
	.await;
	let accept = |version| s.accept_work_delivery(actor(), "done".into(), command.clone(), version);
	assert!(accept(before.version).await.is_err());
	let checked = s.work_delivery(actor(), command.clone()).await.unwrap();
	assert_eq!(checked.decisions[0].answer.as_deref(), Some("May only"));
	accept(checked.version.clone()).await.unwrap();
	accept(checked.version).await.unwrap();
	let saved = s.work_portfolio(Some("event".into())).await.unwrap();
	assert_eq!(saved.acceptances.len(), 1);
	assert!(!saved.acceptances[0].by_user);
}
