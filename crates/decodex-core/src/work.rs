//! Project Work and Collaboration contracts. Native execution has a separate lifecycle.
mod feedback;
pub use feedback::{
	Comparison, FeedbackKind, MethodCheck, MethodDecision, MethodResult, RetainedMethod,
	ReviewPoint, SavedReviewPoint, WorkFeedback, WorkTurnLink,
};
mod inputs;
mod map;
pub use map::{WORK_MAP_LINK_LIMIT, WorkDependency, WorkMap, WorkMapQuery, WorkScope};
mod overview;
mod plan;
pub use inputs::{InputEvidence, InputState, WorkInputCheck, WorkInputGate, WorkLink};
pub use plan::{
	PlanAssignment, PlanChoice, PlanLabel, PlanProposal, PlanStart, PlanStep, PlanSummary, WorkPlan,
};
mod review;
pub use review::{DecisionReply, WorkAcceptance, WorkDecision, WorkOverviewGrant, WorkReuse};

pub use overview::{
	WORK_PAGE_SIZE, WorkCard, WorkFilter, WorkNext, WorkNotice, WorkNoticeKind, WorkPage,
	WorkQuery, WorkStatus,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::agent_schedule::AgentWake;

/// A user-created persistent collaborator with one current native conversation.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Agent {
	/// Stable local identity.
	pub id: String,
	/// User-visible name, shared across its Works.
	pub name: String,
	/// Current native identity, absent before first execution.
	pub native_thread_id: Option<String>,
	/// Additional conversations this Agent manages, by stable local conversation ID.
	#[serde(default)]
	pub managed_conversation_ids: Vec<String>,
	/// Optional personal-assistance responsibility. This grants no other Agent's history.
	pub assistant: bool,
	/// Independent continuing duties. These do not select a personal Assistant.
	#[serde(default)]
	pub scheduled_wakes: Vec<AgentWake>,
}

/// Choose a permanent home for a native conversation at adoption.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ThreadRegistration {
	/// Adopt under this existing Agent.
	Assign {
		/// Stable local ID of the Agent that will manage the conversation.
		agent_id: String,
	},
	/// Adopt as an independent Agent in Chats.
	Promote {},
}

/// Conversation operations available to an Agent through work_manage.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentThreadCommand {
	/// Queue an Agent-authored instruction for its managed conversation.
	MessageThread {
		/// Native conversation ID.
		thread_id: String,
		/// Required for a personal Assistant follow-up on an independent chat.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		expected_revision: Option<String>,
		/// An exact, relevant excerpt of the current user's decision. Not an approval.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		decision_quote: Option<String>,
		/// Criteria for an outcome the user asked the Assistant to check and correct.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		criteria: Option<String>,
		/// Instruction from the managing Agent.
		text: String,
		/// Current owned Work and requirements served by this instruction.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		work: Option<ThreadInstructionWork>,
	},
	/// Update an outstanding check on the user's direct instruction. Changing a
	/// check cannot interrupt an active native turn or authorize new work.
	AmendReview {
		/// Exact chat binding at the time of the change.
		thread_id: String,
		/// Latest instruction shown on that chat.
		instruction_id: i64,
		/// An exact excerpt of the user's revised choice, if any.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		decision_quote: Option<String>,
		/// Replace only the acceptance tests. Keep the remaining correction budget.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		criteria: Option<String>,
		/// Explicit cancellation is required to withdraw a check.
		#[serde(default)]
		cancel: bool,
	},
	/// Assess one public answer delivered to this Assistant turn.
	ReviewReply {
		/// The delivered receipt fixes the target, source, criteria and repair limit.
		receipt_id: i64,
		/// A repair requests a corrected answer in the original conversation.
		verdict: ReplyVerdict,
		/// Evidence for the verdict. For repair, send only this gap to the author.
		reason: String,
	},
}

/// An assessment of the returned answer grants no permission for an external action.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplyVerdict {
	/// The returned answer satisfies the request.
	Accept,
	/// Ask the same conversation for a bounded correction.
	Repair,
	/// The outcome requires a decision, new evidence or a change of scope.
	Blocked,
}

/// The exact Work revision an Agent assigned to its managed conversation.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ThreadInstructionWork {
	/// Existing business Work.
	pub work_id: String,
	/// Requirements revision at the time of assignment.
	pub requirements_id: String,
}

/// Business state of an outcome, independent of a native turn.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkState {
	/// The outcome still needs work or assessment.
	#[default]
	Open,
	/// A named condition or explicit hold prevents continuation.
	Blocked,
	/// The owner assessed the current requirements and evidence.
	Completed,
	/// The authorized scope ended without completion.
	Cancelled,
}

/// One authoritative, immutable requirements revision.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkRequirements {
	/// Stable revision identity.
	pub id: String,
	/// Outcome to deliver.
	pub goal: String,
	/// Conditions that establish completion.
	pub criteria: String,
	/// Exact decision or authorized input reference; never a synthesized user message.
	pub source: String,
}

impl WorkRequirements {
	/// A reference to a local comparison is never an authorization event.
	pub fn method_decision(&self) -> Option<&str> {
		self.source.strip_prefix("feedback:")
	}
}

/// One durable outcome and its accountable Agent.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Work {
	/// Stable business identity, never a native thread identity.
	pub id: String,
	/// Continuing context, if the user selected one.
	pub project_id: Option<String>,
	/// Sole accountable persistent Agent.
	pub owner_agent_id: String,
	/// Concise outcome name.
	pub title: String,
	/// Current immutable requirements.
	pub requirements: WorkRequirements,
	/// Current business state.
	pub state: WorkState,
	/// Concrete blocker or cancellation reason.
	pub reason: Option<String>,
	/// Exact dependency, decision or explicit-release condition.
	pub resume_condition: Option<String>,
	/// A user hold requires explicit user release.
	pub user_hold: bool,
	/// Current completed assessment, if any.
	pub assessment: Option<WorkAssessment>,
}

/// Input that can be shared only through an explicit scoped reference.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
	/// Stable identity within its Work.
	pub id: String,
	/// Work that owns the reference.
	pub work_id: String,
	/// Human-readable purpose.
	pub title: String,
	/// Explicit file, URL or immutable decision reference. Does not grant full chat access.
	pub reference: String,
	/// Required for a mutable artifact; absent for immutable decision references.
	pub sha256: Option<String>,
}

/// Exact evidence identity; the service verifies source inclusion before saving it.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ResultSource {
	/// Exact public native output, including a genuine native Subagent output.
	NativeItem {
		/// Native conversation that produced the item.
		thread_id: String,
		/// Exact producing turn.
		turn_id: String,
		/// Exact public item.
		item_id: String,
	},
	/// An exact version of a file within the authorized Project directory.
	Artifact {
		/// Canonical local file path.
		path: String,
		/// SHA-256 of its actual bytes.
		sha256: String,
	},
}

/// A contribution returned against a specific instruction and requirements revision.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkResult {
	/// Stable identity; duplicate delivery retains the original.
	pub id: String,
	/// Outcome this evidence supports.
	pub work_id: String,
	/// Requirements used during execution, never silently rewritten.
	pub requirements_id: String,
	/// Exact contributor instruction, absent for a self-produced Result.
	pub instruction_id: Option<String>,
	/// Exact native Subagent contribution, absent for self-produced or peer Results.
	pub native_contribution_id: Option<String>,
	/// Persistent Agent accountable for the contribution.
	pub agent_id: String,
	/// Outcome actually produced.
	pub summary: String,
	/// Exact evidence, not the Agent's latest reply.
	pub source: ResultSource,
	/// Unmeasured or incomplete parts.
	pub limits: String,
}

/// The Work owner's current assessment.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkAssessment {
	/// Current required input checks. A change before commit invalidates this assessment.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub input_check_ids: Vec<String>,
	/// Requirements being assessed.
	pub requirements_id: String,
	/// Exact Results, including explicitly rechecked older Results.
	pub result_ids: Vec<String>,
	/// What was delivered and why it meets the criteria.
	pub summary: String,
	/// Explicit retained qualification limits.
	pub limits: String,
}

/// Independent Agent contribution state. Delivery is recorded separately.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CollaborationState {
	/// Saved or queued; native admission does not imply acceptance.
	Pending,
	/// The named recipient explicitly accepted the current instruction.
	Accepted,
	/// Exact Results await the requesting owner's assessment.
	Returned,
	/// The owner assessed or cancelled the contribution, or the recipient declined.
	Closed,
}

/// One immutable contribution instruction; a repair appends another one.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CollaborationInstruction {
	/// Stable instruction identity, reused for retries.
	pub id: String,
	/// Work requirements current when this instruction was issued.
	pub requirements_id: String,
	/// Actual bounded request sent through application-origin input.
	pub text: String,
	/// Only these Material references can be shared with the recipient.
	pub material_ids: Vec<String>,
	/// Exact retained inbox event, used for transport recovery.
	pub event_id: Option<i64>,
	/// Acknowledged native receiving turn; absence is not proof of non-execution.
	pub delivered_turn_id: Option<String>,
}

/// A scoped exchange between existing independent Agents. It never changes Work ownership.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CollaborationRequest {
	/// Stable request identity across repair cycles.
	pub id: String,
	/// Requesting outcome.
	pub work_id: String,
	/// Independent existing recipient.
	pub recipient_agent_id: String,
	/// Current contribution cycle.
	pub instruction: CollaborationInstruction,
	/// Business acceptance and return state.
	pub state: CollaborationState,
	/// Whether completion requires this contribution to be handled.
	pub required: bool,
	/// Final used, not_used, declined, cancelled or failed disposition.
	pub outcome: Option<String>,
	/// Current disposition or conflict explanation.
	pub note: Option<String>,
}

/// Attribution of a native helper. Native Codex remains the only executor and mailbox.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NativeContribution {
	/// Stable intent identity, saved before native spawn.
	pub id: String,
	/// Accountable outcome.
	pub work_id: String,
	/// Requirements actually assigned.
	pub requirements_id: String,
	/// Bounded assignment text, excluding the service-generated attribution marker.
	pub instruction: String,
	/// Exact native child after positive binding; absent means binding is unconfirmed.
	pub child_thread_id: Option<String>,
	/// Exact parent native turn with the verified collaboration or child activity.
	pub parent_turn_id: Option<String>,
	/// Exact native parent activity, matched through received input or native task identity.
	pub parent_item_id: Option<String>,
}
impl NativeContribution {
	/// A native-compatible name retained across retries of this assignment.
	pub fn native_task_name(&self) -> String {
		Self::task_name_for(&self.id)
	}

	/// Match a recorded Work assignment to its native activity without exporting its prompt.
	pub fn task_name_for(id: &str) -> String {
		let digest: String = Sha256::digest(id.as_bytes())
			.iter()
			.take(16)
			.map(|byte| format!("{byte:02x}"))
			.collect();

		format!("work_{digest}")
	}

	/// Exact prompt to pass to the native helper. A missing binding never authorizes duplicate
	/// spawn.
	pub fn native_prompt(&self) -> String {
		format!(
			"[Work: {}; Requirements: {}; Contribution: {}]\n{}",
			self.work_id, self.requirements_id, self.id, self.instruction
		)
	}
}

/// Exact native input observed before its parent activity is necessarily available.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct NativeWorkDelivery {
	/// Native owner conversation, verified from the child's source.
	pub parent_thread_id: String,
	/// Native root turn that issued this instruction.
	pub parent_turn_id: String,
	/// Genuine native child that received the instruction.
	pub child_thread_id: String,
	/// Exact receiving turn; other turns cannot supply this contribution's Results.
	pub child_turn_id: String,
	/// Exact inbound native message, independent of a later parent activity.
	pub message_id: String,
	/// How the native receiving message was associated with its prepared assignment.
	pub assignment_proof: NativeAssignmentProof,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
/// Retained evidence used to associate a native assignment with a Work.
pub enum NativeAssignmentProof {
	/// The exact prepared prompt was visible in native input.
	#[default]
	Plaintext,
	/// The exact native task name matched; the provider encrypted the prompt.
	NativeTaskName,
}
impl NativeAssignmentProof {
	/// Stable storage spelling for the observed proof.
	pub fn as_str(self) -> &'static str {
		match self {
			Self::Plaintext => "plaintext",
			Self::NativeTaskName => "native_task_name",
		}
	}
}
/// A single immutable attempt summary in the local user's task inspector.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct FileDraft {
	/// Name given to this alternative.
	pub title: String,
	/// Agent responsible for the file.
	pub agent_id: String,
	/// Only an active native writer can change the file.
	pub writing: bool,
	/// A closed draft with no accepted evidence stays separate from results.
	pub stopped: bool,
	/// Relative output paths, in the same order as the results after capture.
	pub files: Vec<String>,
	/// Verified results from the same revision.
	pub result_ids: Vec<String>,
	/// The first result from each input branch of a merge.
	pub sources: Vec<String>,
	/// Publication is internal to the managed project.
	pub publication: Option<String>,
	/// The saved draft, which can differ from the published commit.
	pub revision: Option<String>,
}

/// A bounded detail view. Older evidence is retained in SQLite and can be queried per Work.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkPortfolio {
	/// File alternatives are included on exact local detail reads only.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub file_drafts: Vec<FileDraft>,
	/// Captured versions for earlier replies. Exclude these from current decisions.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub previous_file_drafts: Vec<FileDraft>,
	/// Methods available from this delivery. Only the user can start a draft.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub retained_methods: Vec<RetainedMethod>,
	/// Origin of the method selected for this goal, visible to its owner and the user.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub method_origin: Option<RetainedMethod>,
	/// Local user's link to the plan for a single outcome.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub plan: Option<PlanLabel>,
	/// User-planned comparisons with the original accepted evidence.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub review_points: Vec<SavedReviewPoint>,
	/// Later outcomes, factual corrections and preferences.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub feedback: Vec<WorkFeedback>,
	/// Unsaved proposals from replies. Only the local user can review these on a delivery.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub feedback_drafts: Vec<WorkFeedback>,
	/// Current action from the same authorized projection as the list. Only for exact reads.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub next: Option<WorkNext>,
	/// Exact question that the user can answer and send to the task owner in one action.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub continue_after: Option<String>,
	/// Private relationships touching the selected Work.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub links: Vec<WorkLink>,
	/// Private input history of the selected consumer.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub input_checks: Vec<WorkInputCheck>,
	/// Current checks required for completion, with no private upstream details.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub input_gates: Vec<WorkInputGate>,
	/// Accepted deliveries in reverse order. The user and the owner can read these.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub acceptances: Vec<WorkAcceptance>,
	/// Earlier Results checked for use with the selected requirements.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub reuses: Vec<WorkReuse>,
	/// Decision history for the selected outcomes, only for the user and the owner.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub decisions: Vec<WorkDecision>,
	/// Current user grants for the selected outcomes. Visible only to the local user.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub overview_grants: Vec<WorkOverviewGrant>,
	/// Open Works with current returned evidence that still needs an owner assessment.
	pub awaiting_assessment: Vec<String>,
	/// This view contains Work headers only. Read the selected Work before using its evidence.
	pub summary_only: bool,
	/// Saved native execution attribution; unbound intent requires exact history reconciliation.
	pub native_contributions: Vec<NativeContribution>,
	/// Selected current outcomes.
	pub works: Vec<Work>,
	/// Selected scoped exchanges.
	pub collaborations: Vec<CollaborationRequest>,
	/// Exact Results; a returned Result does not establish completion.
	pub results: Vec<WorkResult>,
	/// Explicitly authorized Materials.
	pub materials: Vec<Material>,
	/// At least one collection has more retained entries.
	pub has_more: bool,
}

/// Authorized business mutations. Identities make retries idempotent; expected revisions fence
/// races.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkCommand {
	/// Offer a plan for review. This creates no assignments, links or authority to run.
	ProposePlan {
		/// Ordered outcomes and the user decision that requested them.
		plan: WorkPlan,
	},
	/// Resolve the exact proposal in a local user action.
	ResolvePlan {
		/// Immutable command that proposed this graph.
		proposal_id: String,
		/// Project in the reviewed view. Detaching a project invalidates that view.
		expected_project_id: Option<String>,
		/// Save without running, start the assignments, or dismiss.
		choice: PlanChoice,
	},
	/// Assign the remaining outcomes in a saved plan after a fresh local review.
	StartPlan {
		/// The saved plan to start.
		proposal_id: String,
		/// Project in the reviewed view. Detaching a project invalidates that view.
		expected_project_id: Option<String>,
		/// The sequence the user reviewed.
		expected_revision: i64,
	},
	/// Ask to revisit an accepted result on a local calendar day.
	PlanReview {
		/// Expected effect and comparison date.
		point: ReviewPoint,
	},
	/// Cancel only this outstanding comparison.
	CancelReview {
		/// Selected outcome.
		work_id: String,
		/// The original accepted requirements.
		requirements_id: String,
		/// Checkpoint to cancel.
		review_id: String,
	},
	/// Append a personal preference, factual correction or observation.
	RecordFeedback {
		/// User-supplied evidence about the original result.
		entry: WorkFeedback,
	},
	/// Link a source to a consumer. Linking does not authorize a new action or grant access.
	LinkInput {
		/// New link identity.
		id: String,
		/// Consumer.
		work_id: String,
		/// Current consumer revision.
		expected_requirements: String,
		/// Supplier.
		input_work_id: String,
		/// Current supplier revision.
		expected_input_requirements: String,
		/// False for a reference.
		required: bool,
	},
	/// Remove a particular link from an unfinished Work.
	UnlinkInput {
		/// Consumer.
		work_id: String,
		/// Current consumer revision.
		expected_requirements: String,
		/// Active link identity.
		link_id: String,
	},
	/// Check evidence without altering the accepted delivery or dispatching an Agent.
	CheckInput {
		/// Consumer.
		work_id: String,
		/// Current consumer revision.
		expected_requirements: String,
		/// Active link identity.
		link_id: String,
		/// Current supplier revision.
		expected_input_requirements: String,
		/// Exact accepted upstream Result or answer.
		evidence: InputEvidence,
		/// Why this evidence applies.
		assessment: String,
	},
	/// Share the current header with the selected personal Assistant or withdraw access.
	ShareOverview {
		/// Exact existing outcome.
		work_id: String,
		/// The user's grant never extends to changed requirements.
		expected_requirements: String,
		/// The personal Assistant shown to the user.
		assistant_id: String,
		/// True to grant the overview, false to withdraw it.
		shared: bool,
	},
	/// Record a question requiring the user's choice before completion.
	AskDecision {
		/// Stable question identity.
		id: String,
		/// Existing outcome.
		work_id: String,
		/// Current requirements identity.
		expected_requirements: String,
		/// The choice and its consequences.
		question: String,
	},
	/// Save the user's answer without granting permission for an external action.
	AnswerDecision {
		/// Exact pending question.
		id: String,
		/// Existing outcome.
		work_id: String,
		/// Current requirements identity.
		expected_requirements: String,
		/// The local user's answer.
		answer: String,
	},
	/// Save attribution intent before using native spawn or follow-up; creates no executor.
	PrepareSubagent {
		/// Native contribution intent, saved before dispatch.
		contribution: NativeContribution,
	},
	/// Bind an actual native collaboration event and verified child, without spawning or messaging.
	BindSubagent {
		/// Exact saved native contribution identity.
		contribution_id: String,
		/// Exact parent turn that issued the native instruction.
		parent_turn_id: String,
		/// Exact native collaboration item.
		parent_item_id: String,
		/// Verified native child identity.
		child_thread_id: String,
	},
	/// Create an outcome; does not create an executor or dispatch a turn.
	Create {
		/// New open outcome and its requirements.
		work: Work,
	},
	/// Create a user-assigned outcome and wake its owner to deliver it.
	Assign {
		/// New open outcome and the action authorized by its requirements.
		work: Work,
	},
	/// Assign a saved standalone goal after the user reviews the current requirements.
	Start {
		/// The saved outcome.
		work_id: String,
		/// The exact revision the user chose to send.
		expected_requirements: String,
		/// An explicit request to save this answer and queue the same task atomically.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		reply: Option<DecisionReply>,
	},
	/// Change only this Work's requirements and retain all prior instructions and Results.
	Revise {
		/// Exact existing Work identity.
		work_id: String,
		/// Last read current requirements identity; a mismatch rejects the change.
		expected_requirements: String,
		/// New immutable authorized requirements revision.
		requirements: WorkRequirements,
	},
	/// Pause or release Work without changing its independent business state. Only the user can do
	/// this.
	SetHold {
		/// Exact existing Work identity.
		work_id: String,
		/// Reject an action on superseded requirements.
		expected_requirements: String,
		/// Preserve the blocker and its release condition while paused.
		held: bool,
	},
	/// Set a blocker, cancel, or resume an authorized current Work.
	SetState {
		/// Exact existing Work identity.
		work_id: String,
		/// Last read current requirements identity; a mismatch rejects the change.
		expected_requirements: String,
		/// Requested business state; completion uses an assessment.
		state: WorkState,
		/// Concrete blocker or cancellation explanation.
		reason: Option<String>,
		/// Condition needed to clear a blocker.
		resume_condition: Option<String>,
	},
	/// Add one authorized reference; does not grant whole-conversation access.
	AddMaterial {
		/// Exact authorized Material reference.
		material: Material,
	},
	/// Return exact verified evidence. A recipient can accept and return in the same operation.
	RecordResult {
		/// Exact verified Result and source identity.
		result: WorkResult,
	},
	/// Explicitly recheck older evidence against current requirements, preserving its source
	/// revision.
	ReuseResult {
		/// Exact existing Work identity.
		work_id: String,
		/// Last read current requirements identity; a mismatch rejects the change.
		expected_requirements: String,
		/// Retained Result selected for explicit reuse.
		result_id: String,
		/// Owner judgment and its supporting evidence or reuse explanation.
		assessment: String,
	},
	/// Complete with an atomic current-owner assessment.
	Complete {
		/// Exact existing Work identity.
		work_id: String,
		/// Last read current requirements identity; a mismatch rejects the change.
		expected_requirements: String,
		/// Owner judgment and its supporting evidence or reuse explanation.
		assessment: WorkAssessment,
	},
	/// Send a scoped request to an existing Agent. A busy recipient remains Pending.
	Request {
		/// New scoped request targeting an existing independent Agent.
		request: CollaborationRequest,
	},
	/// Explicit recipient acceptance or decline of the current instruction.
	Respond {
		/// Exact existing Collaboration Request identity.
		request_id: String,
		/// Exact current contribution instruction.
		instruction_id: String,
		/// Whether the actual recipient accepts the request.
		accept: bool,
		/// Acceptance, conflict or assessment explanation.
		note: String,
	},
	/// Request repair in the same logical exchange, preserving previous Results.
	Repair {
		/// Exact existing Collaboration Request identity.
		request_id: String,
		/// Last read current instruction identity.
		expected_instruction: String,
		/// New immutable repair instruction in the same logical request.
		instruction: CollaborationInstruction,
	},
	/// Assess, cancel or mark a returned contribution not used.
	CloseRequest {
		/// Exact existing Collaboration Request identity.
		request_id: String,
		/// Exact current contribution instruction.
		instruction_id: String,
		/// Explicit contribution disposition; this does not close the Work.
		outcome: String,
		/// Acceptance, conflict or assessment explanation.
		note: String,
	},
}
