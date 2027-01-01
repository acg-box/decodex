---
type: Decision
title: "Project, Agent and Work contract"
description: "Accepted architecture, shared English vocabulary, minimum Work and Collaboration contracts, recovery, and global Guardian controls."
tags: ["decodex", "architecture", "agents", "contracts", "guardian"]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-01T19:18:25.562Z
sources:
  - id: openwiki-source-9f74f8cc21d2fa33e52b5171
    resource: repo://apps/decodex-cli/src/agent/work.rs
  - id: openwiki-source-e60692d6afa5e7546549b70f
    resource: repo://apps/decodex-cli/tests/signal_shutdown/local_work.rs
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-87579f563b92dea38decb6e8
    resource: repo://apps/decodex-client/src/client/delivery.rs
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-66b800d93c5373e8e2dd2b23
    resource: repo://apps/decodex-client/src/requests.rs
  - id: openwiki-source-4929b55ea96ecb704f760727
    resource: repo://apps/decodex-client/src/service.rs
  - id: openwiki-source-ca3614b6b603cc3c5850241e
    resource: repo://apps/decodex-client/src/sidebar.rs
  - id: openwiki-source-388832889562de53e30a3c5e
    resource: repo://apps/decodex-client/src/sidebar/search.rs
  - id: openwiki-source-471604eaa6ea219a765af16a
    resource: repo://apps/decodex-client/src/work.rs
  - id: openwiki-source-7c62754dd8954a85c75c4d47
    resource: repo://apps/decodex-client/src/work/evidence.rs
  - id: openwiki-source-e4a47fe3dc5e0a337002a867
    resource: repo://apps/decodex-client/src/work/feedback.rs
  - id: openwiki-source-9ae6e89df547eb5a4aad9f27
    resource: repo://apps/decodex-client/src/work/list.rs
  - id: openwiki-source-5c6a67850ae4e9439aabbf3f
    resource: repo://apps/decodex-client/src/work/overview.rs
  - id: openwiki-source-7846d0d33dc64e48f7eae691
    resource: repo://apps/decodex-client/src/work/overview/flow.rs
  - id: openwiki-source-23291ec1d6fd44bed7d670fd
    resource: repo://apps/decodex-client/src/work/overview/flow/layout.rs
  - id: openwiki-source-86484951f673922b6bf72d8a
    resource: repo://apps/decodex-client/src/work/overview/inspector.rs
  - id: openwiki-source-ff8a789414eb0a20a4031ce6
    resource: repo://apps/decodex-client/src/work/relations/scene.rs
  - id: openwiki-source-d569fad38b6d7da93f10dc87
    resource: repo://apps/decodex-client/src/workspace.rs
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-47730245223cca23a023f914
    resource: repo://packages/decodex-core/src/assistant.rs
  - id: openwiki-source-95fea1bcf35b7fb00febe531
    resource: repo://packages/decodex-core/src/permissions.rs
  - id: openwiki-source-fd88af758be46f03903305e7
    resource: repo://packages/decodex-core/src/work.rs
  - id: openwiki-source-754d0a08f4f12589ecd28830
    resource: repo://packages/decodex-core/src/work/overview.rs
  - id: openwiki-source-14c689e3eea99a411cf50ccb
    resource: repo://packages/decodex-database/schema.sql
  - id: openwiki-source-71cf41c12e36a57a6b359695
    resource: repo://packages/decodex-database/src/agent_native_turns.rs
  - id: openwiki-source-f083d7f80f0eb23b0a329078
    resource: repo://packages/decodex-database/src/agent_process/attachments.rs
  - id: openwiki-source-9719f8a03697b4871fbfb430
    resource: repo://packages/decodex-database/src/agent.rs
  - id: openwiki-source-f481660441a21bcc4441f1b8
    resource: repo://packages/decodex-database/src/assistant.rs
  - id: openwiki-source-1b68d2cf70725f1bf4dc6289
    resource: repo://packages/decodex-database/src/guardian_settings.rs
  - id: openwiki-source-244559324f893bf10a1de9e1
    resource: repo://packages/decodex-database/src/works.rs
  - id: openwiki-source-434251e5d3026b2b048e5c1a
    resource: repo://packages/decodex-database/src/works/chat.rs
  - id: openwiki-source-dd0bc1b3d5781cb144b86d79
    resource: repo://packages/decodex-database/src/works/collaboration.rs
  - id: openwiki-source-cce5786f75d7c9c9ff2880cc
    resource: repo://packages/decodex-database/src/works/commands.rs
  - id: openwiki-source-8a0bc9c1569ac197b9fecb53
    resource: repo://packages/decodex-database/src/works/feedback.rs
  - id: openwiki-source-ee9ace0804c8e7e465fad2cc
    resource: repo://packages/decodex-database/src/works/inputs.rs
  - id: openwiki-source-061a00e3fbb260b9270b31b9
    resource: repo://packages/decodex-database/src/works/overview.rs
  - id: openwiki-source-f2176c75bacf099dc4be3702
    resource: repo://packages/decodex-database/src/works/plans.rs
  - id: openwiki-source-e62e92136873fcb7705ebcaf
    resource: repo://packages/decodex-database/src/works/tests.rs
  - id: openwiki-source-91575f3df1fd218c8a034d4b
    resource: repo://packages/decodex-database/src/works/tests/inputs.rs
  - id: openwiki-source-bdb1bc6a60130d64f5d13dfb
    resource: repo://packages/decodex-database/src/works/tests/reply.rs
  - id: openwiki-source-f161fa7b52a6580ab58da5d9
    resource: repo://packages/decodex-database/src/works/tests/review.rs
  - id: openwiki-source-2bf3ae5406cb0c51c99a0184
    resource: repo://packages/decodex-database/src/works/tests/wakes.rs
  - id: openwiki-source-bcf19d10fe9512b006a1ba7a
    resource: repo://packages/decodex-protocol/src/lib.rs
  - id: openwiki-source-c287970e1175d9246e0e1394
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_project_sync_tests.rs
  - id: openwiki-source-787aa57812be7bea7fbaa11b
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_registration_tests.rs
  - id: openwiki-source-bb5257de7915f0d5811a3668
    resource: repo://packages/decodex-runtime/src/agent_host.rs
  - id: openwiki-source-7630716de9053aae8a2a29b7
    resource: repo://packages/decodex-runtime/src/agent_initial_settings.rs
  - id: openwiki-source-28588acfd35271f8c19f51eb
    resource: repo://packages/decodex-runtime/src/agent_permissions.rs
  - id: openwiki-source-b6c7e1ff59c73b0e854405e3
    resource: repo://packages/decodex-runtime/src/agent.rs
  - id: openwiki-source-1980c27cade944e9e6241eea
    resource: repo://packages/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-0459cac06ba03e8f53d6dfac
    resource: repo://packages/decodex-runtime/src/agent/global_guardian.rs
  - id: openwiki-source-04b97d5dba0e5fdfd028ddee
    resource: repo://packages/decodex-runtime/src/agent/guardian_details.rs
  - id: openwiki-source-fcb0fe3e932809d75fb2029f
    resource: repo://packages/decodex-runtime/src/agent/guardian.rs
  - id: openwiki-source-1c3e78f5cdba8ad344e3d4da
    resource: repo://packages/decodex-runtime/src/agent/managed_tools.rs
  - id: openwiki-source-63ff4388fc5243c0dc54561c
    resource: repo://packages/decodex-runtime/src/agent/native_settings.rs
  - id: openwiki-source-cd2fa3fa2c2195a4bd2f6ab9
    resource: repo://packages/decodex-runtime/src/agent/native_turns.rs
  - id: openwiki-source-471255e6f942ce5f6f5dd369
    resource: repo://packages/decodex-runtime/src/agent/project.rs
  - id: openwiki-source-da695a60fde221eed7f598c1
    resource: repo://packages/decodex-runtime/src/agent/work_delivery.rs
  - id: openwiki-source-50cd04e75e6f27447f404279
    resource: repo://packages/decodex-runtime/src/agent/work_manage.md
  - id: openwiki-source-f3a862f75e057947c429664e
    resource: repo://packages/decodex-runtime/src/agent/work.rs
  - id: openwiki-source-72909210ef624ec1dd6d5a43
    resource: repo://packages/decodex-runtime/src/agent/work/delivery.rs
  - id: openwiki-source-b5466c875abe974c334a30ad
    resource: repo://packages/decodex-runtime/src/agent/work/layerfs.rs
  - id: openwiki-source-338a8cbb74474ac05ddf3337
    resource: repo://packages/decodex-runtime/src/agent/work/layerfs/writer.rs
  - id: openwiki-source-0b3b2cc522405a962522ba64
    resource: repo://packages/decodex-runtime/src/application_workspace.rs
  - id: openwiki-source-fb40cb974208d69dfb1297e1
    resource: repo://packages/decodex-runtime/src/work_portfolio.rs
generated: { by: "codex", at: "2026-12-28T14:45:13.990Z" }
---

# Project, Agent and Work contract

## Decision and implementation status

**Accepted.** This decision defines the common vocabulary, Work contracts and global Guardian controls for the desktop, CLI and service.

This decision applies to general-purpose work, including research, planning, writing, operations, analysis and software. It does not authorize installation, release, changes to a maintenance schedule, or automatic execution of all historical optional proposals. It does not certify an installed application. Documentation alone does not establish a migration of an installed application. Review Details remains an explicit global opt-in.

The sections below define the contract. See [Current implementation and persistence](#current-implementation-and-persistence) for the implemented paths and [Review and reuse Work](../workflows/work-review-and-reuse.md) for a complete user workflow.

## Canonical vocabulary

Use one English vocabulary in the UI, code, database and documentation. Identifier formatting can differ, for example ProjectLead and Project Lead. Do not introduce a second set of business aliases.

| Term | Definition |
| --- | --- |
| Project | A continuing context for related Work, Materials and decisions. It is not an executing Agent and does not require a Git repository. |
| Agent | A persistent collaborator created by the user, with one current native conversation and an explicit mandate. |
| Assistant | The personal-assistance responsibility of an Agent. It replaces Main as a target product term. |
| Project Lead | The responsibility of an existing Agent selected to coordinate a Project. It is not a separate Agent class or management level. |
| Work | A durable outcome with one accountable Agent, current requirements and completion criteria. It is not a native thread or turn. |
| Subagent | A native Codex helper dispatched for bounded execution. Preserve the native term. |
| Collaboration | Cooperation between independent Agents without changing their ownership relationship. |
| Collaboration Request | A scoped request for a contribution, with acceptance, Results and an explicit assessment. It is a record associated with Work, not another management layer. |
| Material | An authorized input, such as a file, link, reference or decision. |
| Result | An output or outcome associated with specific Work requirements. A Result can await assessment. |
| Guardian | The native action-review mechanism. Each conversation controls its permission mode; optional review-record observation is global. |
| Review | Guardian's assessment of one action. It is separate from assessment of a Work Result. |
| Review Details | Supported detailed native reviewer records associated with a Review. |

Native Thread, Turn and Goal keep their distinct execution meanings and protocol names. Viewport identifiers do not define the business model. The current business schema and public protocol use Project, Agent and Work.

## Responsibilities and native ownership

The implemented [Assistant lifecycle](assistant-lifecycle.md) supports delegated independent Agents, reusable teams, independent wakes, optional RAGFlow Memory and fresh native contexts behind one stable Agent. The selected Assistant cites an exact delivered user decision for creation; its initial instruction retains application provenance. Existing Work and scoped Collaboration retain assignment, Results and assessment ownership. The user can still create and use Agents directly.

The core business objects are Project, Agent and Work. Materials, Results, decisions, delegation records and Collaboration Requests belong to those objects. Do not create a parallel role system or execution engine for them.

| Owner | Responsibility |
| --- | --- |
| User | Create persistent Agents, select responsibilities, set goals and authority, and decide changes that exceed delegation. |
| Assistant | Help the user directly and summarize or coordinate authorized Work when asked. It is an optional entry point, not a mandatory router or reviewer. |
| Project Lead | Discuss requirements with the user, organize Work and maintain relevant Project decisions. Store each Work owner explicitly. |
| Work owner | Arrange execution, inspect Results, request repair, manage blockers and make the completion judgment within the user's authority. |
| Independent contributing Agent | Accept or decline a Collaboration Request and own the agreed contribution. It retains its own conversation and execution permissions. |
| Native Codex | Own native conversations, Subagent execution, messages, context management, native Goals, execution permission and enforcement. |
| Decodex service | Own durable business relationships, scoped access, input provenance, delivery receipts, state validation, recovery and presentation. |

An Agent can participate in several Works. Selecting an existing Agent as Project Lead does not create another conversation or manager. The user can talk directly to that Agent through discussion, execution, verification and changes. Do not create permanent research or review Agents merely because a Work needs those activities. Use Subagents when a bounded contribution benefits from separate execution; simple Work can remain with its owner.

Project membership does not grant unrestricted conversation access, broadcast every decision, or send every Result to the Assistant. A Work context selects relevant requirements and authorized Materials. It does not erase the Agent's existing conversation or establish a separate sandbox. Use a separate native execution context when hard isolation is required.

## Contract 1: Bind Work, requirements, execution and Results

Each Work retains:

- Stable identity, Project association and one accountable Agent.
- Goal, current requirements, completion criteria and the source of authoritative decisions.
- Business state, user pause, blocker and condition needed to continue.
- Relevant Materials, Results, assessments and their limits.

Every contribution retains its Work reference, the instruction actually issued, the requirements it used, its target and its return route. A Collaboration Request also has its own stable identity. Instructions can use existing immutable event references; a separate global version service is not required.

The required chain is **Work -> requirements -> instruction -> execution -> Result -> assessment**. Bind native evidence to its exact thread, turn and item where applicable. Bind each file Result to the reviewed version. Never use an Agent's latest reply as the Result of every Work that Agent owns.

For managed files, follow the [LayerFS workspace decision](layerfs-workspaces.md). Select a file from the native conversation directory and supply its SHA-256. The service records a read-only export path that identifies a specific Commit. The owner assesses that version under the current requirements. Record later edits as new Results. For separate drafts, the owner or the recipient of an accepted instruction selects the permitted files. Each independent native turn returns its own version for assessment. Only the owner can publish a selected draft after acceptance.

Native Subagents remain native. Associate their actual spawn and message events with the Work; do not promote them into persistent local Agents or launch them through a second local executor. If native admission occurs before a local binding is saved, recover the binding from exact native evidence. An ambiguous binding stays Unknown and does not authorize another spawn.

Authority remains attached to the source. A contributor's suggestion is not a new user instruction. A Collaboration Request cannot grant the recipient unrestricted history access, change its execution permissions, or be replayed as user input. Reuse native Material storage and scoped references instead of copying whole conversations into a shared brain.

## Contract 2: Separate delivery, acceptance, return and assessment

The minimum Work states are Open, Blocked, Completed and Cancelled. A pending Result can produce an Awaiting Assessment activity label while the Work remains Open. A native turn ending does not itself change Work to Completed.

| Transition | Authority and condition |
| --- | --- |
| Open -> Blocked | The owner records a concrete missing decision, permission, dependency or unavailable source. |
| Blocked -> Open | The recorded condition is satisfied and continuation remains authorized. |
| Open -> Completed | The current owner supplies an assessment against current requirements and exact Result evidence. |
| Open or Blocked -> Cancelled | An authorized cancellation records the affected scope and stops new related admission. |
| Completed -> Open | A new authorized requirement or explicit reassignment reopens the Work. Late old receipts cannot do this. |

A user pause is independent of the Work state. A user can pause Open or Blocked Work. Only the user can release the pause. For example, if a venue still needs to confirm 80 seats, releasing a pause keeps that blocker and the condition to clear it. A new requirements revision clears the obsolete blocker and retains the pause. The queue and the dispatch transaction both check the pause. A receipt from an action already in progress stays available for review. It cannot complete paused Work.

A Collaboration Request progresses through Pending, Accepted, Returned and Closed. A Closed request retains its outcome, such as contribution used, not used, declined, cancelled or failed. Repair appends a new instruction to the same request and starts another assessment cycle. Preserve earlier instructions and Results.

Delivery has separate facts: not sent, admitted or delivered, explicitly rejected, or Unknown. These are not business acceptance. Native Running, Waiting, Failed and Interrupted observations are execution facts, not a second Work scheduler.

| Action | Responsible party |
| --- | --- |
| Issue a request or repair instruction | Work owner. |
| Accept, decline, or explain inability to contribute | Receiving independent Agent. A quick response can accept and return a Result in one operation. |
| Record native execution admission or failure | Service, from exact native evidence. Native admission does not prove Result quality. |
| Return a contribution | Bound executor or receiving Agent, with instruction and Result references. |
| Use, reject, or request repair of a contribution | Requesting Work owner. |
| Judge the complete Work | Its current accountable Agent. |

Use two execution paths with this shared attribution contract:

- Native Subagent contributions use native spawn, message, follow-up, wait, interruption and recovery behavior. Do not add a second mailbox for those native messages.
- Independent Agent contributions use the existing Decodex inbox and root-conversation admission path, extended with request identities and explicit acceptance. Preserve tool authority for application-origin input.

The selected native interface must actually support each operation. A helper follow-up API must not be assumed to be a generic bus for unrelated root conversations. The [inspected native implementation](https://github.com/openai/codex/blob/970111f6cb62cc02fe36a82ea7d71b37a2889c97/codex-rs/core/src/agent/control/api.rs#L126-L147) rejects a follow-up that targets a root. The original architecture qualification used this source. The [qualification record](../../automations/upstream/qualification.json) lists the tests run on the current signed package. Verify behavior on the selected binary.

When an independent Agent is busy, a durable request can wait without being reported as accepted. The recipient can decline or identify a conflict. The requester then chooses another path or records a blocker. Do not add an automatic global priority optimizer or require the Assistant to arbitrate every request. Preserve user-input priority, explicit pauses and current native ownership gates.

## Contract 3: Apply changes to the affected scope

Record a meaningful requirement change with its authority, affected Works and current requirement reference. Ordinary discussion need not create a Work or revision. An owner can refine execution within its mandate; changing the user's budget, permissions or objective requires the relevant authority.

For each affected contribution, preserve the old instruction and append the change. Record separately that the change was saved, delivered, and acknowledged or acted on. Check the current requirement reference before new local admission and before accepting completion.

Use native follow-up or interruption where supported. An in-flight tool may already have acted; a message does not guarantee immediate cancellation or rollback. Record unresolved execution instead of reporting that every helper has switched to the new requirements.

An old Result can be retained and reused only after the owner checks which parts remain valid. That check links the original evidence to the current requirements; it does not rewrite the historical Result as if it was produced under the new instruction. Old completion cannot close a newer request.

Cancel only the related contribution. Cancelling one Collaboration Request must not interrupt the independent Agent's unrelated Work. A late Result remains history and cannot reopen cancelled Work. Shared Project decisions must identify affected Work explicitly; unrelated Projects do not inherit a requirement change.
A required link names an upstream decision or Result. The consumer checks the exact evidence at the current revision before a dependent assignment or completion can proceed. A reference gives context without blocking. Keep the accepted evidence with the original delivery. A correction or a missed comparison changes the check for direct consumers of that Result. It does not rerun the upstream action or propagate an assumed failure to every descendant.

## Contract 4: Complete Work through a current assessment

The owner's assessment states what was delivered, which requirements it meets, the supporting evidence and material limits. The service validates current ownership, the expected requirement reference and related Result identities in the same transaction as the completion write. Reject a stale or foreign assessment without discarding its evidence.

For Agent delivery, use the existing `work_manage` tool in the owner's turn.

1. Submit `complete` with the current requirements, checked inputs, selected Results and draft assessment. The service checks the exact native items or file versions. The first response has `recorded: false`. It includes the goal, criteria, current answers and evidence the owner may see. For a failed or declined operation, the response shows the failure. If every selected operation failed, repair the assignment or provide the actual diagnostic finding as a Result.
2. Check coverage and limits. Read the authorized source if a sample is insufficient. An excerpt can contain at most 2,048 bytes. Answers and Result samples share a 24 KiB budget. A peer's Result shares its summary and limits. The service excludes the peer's private text, raw tool arguments and private input evidence. Binary files have no text excerpt.
3. If the evidence meets the criteria, repeat `complete` with the same `commandId` and put the returned `reviewId` beside `command`. The owner can refine the assessment. Decodex rechecks the sources and the local Work version before recording acceptance. A changed version requires another check. Only a successful receipt confirms completion.

When the user [confirms a version in chat](../architecture/conversation-presentation.md#review-a-delivery-in-chat), the owner uses the same two calls to check the evidence and record completion. The service attributes the operation to the Agent. A request to read or edit a file leaves the decision open. The client does not match phrases or simulate a user click. Acceptance does not authorize publication or external delivery. Routine checks start no additional reviewer or conversation. A verified file can still omit a required date. The owner remains responsible for that judgment.

Required contributions must be assessed. Unneeded contributions can be explicitly cancelled or marked not used. Work completion need not wait for every redundant helper to succeed. Self-produced Results use the same evidence and assessment rule as delegated Results.

Subagent completion, contributor return, Guardian approval, user read status and Work completion remain distinct facts. Human acceptance is required only when the agreed outcome or a missing decision requires it. The Assistant is not a mandatory reviewer. Use bounded additional review when its value justifies it; do not create a permanent review role by default.

Completion criteria are domain-specific. A researched venue candidate does not prove a reservation. A draft itinerary does not prove a trip occurred. If the user asked for the reservation, the Work remains open until that outcome is evidenced or explicitly changed.

## Failure and restart recovery

Persist intent and identity before a local external submission. A transport timeout does not prove that execution did not start. Local deduplication does not guarantee exactly-once effects in an external service.

| Condition | Recovery contract |
| --- | --- |
| Known unsent or Busy | Keep the pending instruction. Submit only when the exact target and admission rules permit it; do not report acceptance. |
| Submission without an acknowledgment | Mark Unknown. Reconcile exact receipts and native history before any replay. Missing evidence is not proof of non-execution. |
| Native execution still active | Reattach to its original identity and observe it. Do not start another executor. |
| Native execution ended but its notification was missed | Recover the exact terminal Result once and leave assessment pending. |
| Result saved but owner assessment missing | Restore the pending assessment under current requirements and authority. |
| Duplicate or late event | Deduplicate by stable source identity. Preserve historical evidence without repeating acceptance or closing newer instructions. |
| Executor cannot be recovered | Record the unavailable source and affected contribution. Establish the old execution state before arranging replacement execution. |
| Recipient declines, is archived, or is owned elsewhere | Retain the request and reason. Do not auto-unarchive, create a replacement identity, or bypass the ownership gate. Continue independent Work. |
| User paused or cancelled | Preserve that decision. Restart is not new authority to continue. |
| Material is unavailable | Block only the current action that needs it. Preserve earlier assessed outcomes with an explicit evidence-availability limit. |
| External effect is uncertain | Reconcile with the external owner. Do not repeat a booking, message or payment merely because the local process restarted. |

On service restart, restore process ownership and native bindings first. Read the needed native state, exact turn or item history and effective permissions. Reconcile local receipts, then handle known pending input and Results. Reuse existing admission fences, inbox wakes and native continuation; do not create a polling controller or synthetic user turn for every open Work. A stopped or unsupported native continuation remains visible as a concrete blocker.

Native context compaction remains native-owned. Before a new assignment, recovery, assessment or other material decision, load the current Work requirements and relevant Project decisions. Do not depend on a compacted summary alone or broadcast entire transcripts to every Agent. This mechanism improves attribution; it does not prove the semantic correctness of a model's analysis.

## Global Guardian decision

Permission mode belongs to the native conversation. Settings supplies creation defaults; the input-bar shield changes the selected Agent's native policy without changing other independent Agents. Managed native requirements still apply. Guardian's global control only enables optional review records.

Keep the following separate:

| Concern | Target behavior |
| --- | --- |
| Permission mode | Ask for approval, Approve for me or Full access for the selected native conversation. |
| Execution permissions | Native filesystem, network, tool and approval rules. A review-record switch does not grant Full access. |
| Review observation | Existing action, decision, risk and rationale remain readable for the specific operation. |
| Review Details | Accepted global opt-in for supported private reviewer output and interruption records. It is diagnostic observation, not another reviewer. |

An effective setting requires native readback. Permission writes remain bound to the exact Agent, native thread and reviewed source. A save acknowledgment does not establish application to every loaded conversation. Reconnect and settings recovery must not silently reapply creation defaults or replay uncertain writes.

Changing the Review preference does not answer an already-pending approval. Ask Me requests remain human decisions; another Agent cannot impersonate that approval. Ordinary factual questions can be investigated or escalated within authority, but they do not confer execution permission. Automatic Review routes eligible approvals to the native reviewer and can deny them. Full Access remains a separate permission choice under native policy; approval_policy=never alone does not grant broader access.

Subagents follow the actual native parent permission rules. An independent Agent keeps its own native execution boundary. Changing a parent does not broadcast a policy update to existing children. A Work label does not create an isolated sandbox inside a shared conversation. The architecture does not promise simultaneous, independently enforced permission modes for several Works in one native execution context.

### Review Details lifecycle

The user selected this capability as part of the global design. Keep its opt-in in global Guardian settings, not on individual Agents. The implementation qualifies its native event subscription and configuration against the exact selected binary and helpers; future runtime changes must repeat the affected checks. Do not copy the reviewer or enforcement engine.

Observe only records exposed by the supported native protocol. Preserve the private reviewer's thread and turn identity, and associate records with the actual Review and target operation. Never attach them to the latest parent turn or latest Review by guesswork. A missing association remains explicit.

Private reviewer records do not enter the parent's canonical conversation, grant authority, complete Work, start another turn, or trigger action replay. A private reviewer's interruption must not complete or clear the parent's active turn. Use bounded subscription and buffering with the existing authorized storage and retention boundary. Reconnection must expose record gaps rather than invent a complete transcript. Turning observation off stops new optional observation; it does not decide pending approvals or require deletion of existing action-review history.

Review Details may contain structured output rather than a fuller explanation. The UI must not promise access to complete internal reasoning. Keep normal action conclusions concise and make detailed records available on demand. The [native event forwarding boundary](https://github.com/openai/codex/blob/970111f6cb62cc02fe36a82ea7d71b37a2889c97/codex-rs/core/src/session/mod.rs#L2763-L2790) retains reviewer identity and bypasses parent history. This is inspected source evidence, not installed-app acceptance.

## Two Projects and four Works

This example illustrates the contract. The places, amounts and outcomes are assumptions, not real quotes or execution receipts. The agreed outcomes are executable planning Results; reservation and payment are outside this example.

| Project | Project Lead and Work owner | Work |
| --- | --- | --- |
| Community Market | Sage | A1: Venue, event plan and visitor routes. |
| Community Market | Sage | A2: Budget and preparation checklist. |
| Family Trip | Iris | B1: Two-day itinerary and transport. |
| Family Trip | Iris | B2: Accommodation comparison and cost plan. |

1. The user discusses the goals directly with Sage and Iris. Work becomes explicit when an outcome and criteria are clear. The Assistant need not participate.
2. Each owner chooses direct execution or authorized native Subagents. The authority to delegate is explicit and does not depend on Ultra. The synthetic native matrix qualifies supported V1 and V2 paths. It does not measure live model judgment or delegation quality.
3. The user has permitted a bounded exchange of public venue and transport Materials. Sage asks Iris for those Materials for A1. The request waits while Iris is busy and becomes Accepted only when she accepts it. Her family information is not shared. This contribution is a Collaboration Request, not another permanent Agent or a fifth independent Work.
4. The user changes the market from 60 people to 80 people, fully indoors, with the same budget. Sage updates A1 and A2 and their affected instructions. B1 and B2 keep their requirements. Old venue capacity evidence cannot close A1; unchanged transport evidence can be checked for reuse.
5. Sage finds that insurance in A2 still uses 60 people and returns the same contribution for repair. Iris finds that a proposed hotel does not fit B1's accessible route and arranges a compatible revision. The original Work identities and owners remain.
6. Each owner checks current Results against the agreed criteria and closes its Works. The user can follow each Result back to requirements, Materials, Collaboration Requests and assessment. The plans do not claim that a venue or hotel has been booked.

## Current implementation and persistence

The current schema stores Project membership, persistent Agent responsibilities and separate Work directly. The [local protocol](../architecture/runtime-architecture.md) accepts one exact revision. The service does not carry a second business-name API, historical migration chain or Program model. Native identities, inbox receipts and recorded history remain distinct from current Result qualification.

Immutable native child-input receipts preserve exact delivery identity. Several independently owned native conversations can share an admitted account process. Received assignment proof records plaintext or native task identity. These records neither grant another Agent's private history nor invent missing input.

| Area | Implemented behavior |
| --- | --- |
| Agent identity | User-created independent Agent, one current native conversation. Assistant is built in and always available from the sidebar; first use creates an idle independent Agent without sending input. Project Lead selects an existing Agent. A legacy parent identifier does not confer business authority. |
| Work | Immutable requirements, one owner, state, holds, decisions, Materials, Result checks, scoped reuse, recorded acceptance, plans, dated reviews, feedback and comparisons on fresh cases. |
| Collaboration | Stable request and instruction identities, durable busy queue, exact delivered-turn acceptance, targeted return, assessment, repair and scoped cancellation. |
| Native execution | Intent before native call, exact direct-call attribution, verified child input or native task identity, native messages, waits and continuation. Saved identity can join native parent activity after restart. Ambiguous evidence stays Unknown without a duplicate spawn. |
| Project | Supported native Project create/read/list and exact idempotency. Retained unassigned conversations join their registered native Project before input; conflicts park only the affected Agent. Work and responsibilities stay local. Native catalog and membership do not prove official desktop saved-Project/sidebar presentation. |
| Guardian | Per-conversation native permission modes and global optional review records. No global override changes every Agent's permissions. |
| Review Details | Explicit global opt-in; verified private reviewer/parent identity; native assistant output and terminal metadata only. No raw reasoning frames, parent-history pollution, action replay or guessed action association. |
| Presentation | Existing desktop Work and Guardian entries, Project grouping, existing-Agent responsibility selectors, clickable Materials, Results and Collaboration evidence. |
| Native recovery | Preserve current execution, archive, forks, input, automation and evidence owners. Helper creation uses native tools. |

The Decodex MCP server advertises `work_read` and `work_manage` for Work. `work_read` lists Work owned by or shared with this Agent. It does not open other conversations. Codex handles temporary Subagents. The server rejects names from the former worker, manager, goal and dependency tools as unknown. Existing automation and native recovery remain available.

Ordinary chat retains its native context. [Work tools](../architecture/chief-coordination.md#owners-and-flow) use MCP on the same thread after a restart. The selected Assistant can renew at a safe input boundary through a fresh native thread. Exact creation receipts and the existing thread-revision relationship preserve its identity and history. If a native effect is uncertain, read it back. Prior history alone grants no input authority.

A Project association is business scope. A native conversation still has one actual execution directory, Project and permission boundary. Work association does not switch them. In **Task actions**, **Put on hold** blocks new assignments, watched checks and completion. Running tasks can still return Results. Use native controls for actions, Goals and children already running. **Release hold** preserves any separate blocker.

Use **Set up Assistant** in **New task** to prepare an idle Assistant if needed. Opening the form does not create an owner. **Save task** stores the goal without assigning it. **Save and start** queues a new assignment. An eligible assignment can establish the first native connection without a separate chat message. It keeps its original application authority. A scheduled check alone cannot take this path.

For a saved standalone goal, **Start task** assigns the existing requirements once. Only the user can authorize it. Check the owner, project, required inputs, hold state, current revision and any selected method in the write transaction. A plan keeps its own start decision. This prevents a second click or a stale page from sending an obsolete request.

For **Send and continue**, save the answer and queue the task in the same transaction. Check that no other question or assignment is pending and that the task can proceed. If a check fails, keep the answer editable. For a previously delivered assignment, bind the new queue entry to the question ID as well as the task and requirements. Send the question and answer to the owner as evidence through the existing Codex turn. The answer gives no permission to execute a command.

Ask for a plan in the conversation. A proposal grants no assignment authority. Select **Review plan** below the reply or in **Overview**. The user can dismiss the proposal, save it or start eligible assignments. Check the Project again before starting. Required inputs and holds still apply. A saved plan stays accessible from its original reply.

The owner can prepare an editable observation, correction or preference on an accepted Result. Only a user can record the feedback. Bind the draft to the original Work, requirements and Result. A draft does not change an assessment, schedule a review or select a method. Keep these actions with the [original reply](../architecture/conversation-presentation.md#native-answer-display).

### Find Work from a fresh session

Press Command-B for **Overview**. Select a pending question here or in **Notifications**. For one current question, the composer can save the answer and restore the chat draft. Multiple questions and protected input use a separate review. Use **View** → **All tasks** for the full list. To add a dependency or change the requirements, use **Task actions** (…) in the full record. Only one of these forms is active at a time. The list and map use the acceptance time for the completed revision when available. They never substitute the chat time. Choose **Map** from the list title menu to follow a required input to its consumer. References stay in the details. Only links with both endpoints on the page appear on the map. Inspect the selected goal if the map omits links. The Assistant still needs its own access to each header or item of evidence.

Use the **Agents** Dock (Command-J) to inspect the participants in a conversation or Project. It keeps the same purpose when Work exists.

Search Work or use Command-K to find a title, current goal, completion criterion or result filename. You can also find the current question, blocker, condition to resume, delivery preview or pending feedback preview. For example, search for `stairs` to find a route whose pending question mentions stairs. The service checks these fields before pagination. Agent and Assistant queries still match titles only. Search does not open files or inspect conversation text. In the CLI, use `decodex agent work --search venue --filter blocked`. Use `--id` for evidence or `--after` with the continuation from the previous page. The overview shows the owner, state and next step. For the local user it can also show the reason, resume condition and current Result reference. The list is separate from the ordinary chat snapshot. The client reloads it when the service session, Work revision or query changes.

The service selects Work visible to the caller, then applies project, title and status filters before the 100-row page limit. An Agent can inspect its own outcomes and current collaboration grants. A contributor cannot inspect an owner's private reason, unrelated Results or other instructions. The personal Assistant can also see the current headers the user explicitly shares. A new requirements revision ends the earlier share.

Use `work_read` to inspect a page or select one `workId` for evidence. Local setup, record changes and pause controls do not require a running model. A command that dispatches work or needs native evidence must use the Agent host. If a selection becomes stale, read the list again before acting.

## Qualification and evidence limits

Test each boundary separately. Use the command-line and desktop paths to select two independent Agents in different Projects. Send input and address an approval in the second conversation. Verify that the selected Agent receives both. Check a required dependency after a correction, a paused delivery and a restart. Keep the original assessment and command receipts.
For supported native nesting, visible plaintext can prove the saved prompt, child ancestry and receiving turn. A prepared native task name can instead prove the assignment route when input is encrypted. Recovery verifies native parent metadata, root turn and one unique parent activity; it never claims to decrypt the prompt. An exact `work_read` request can reconcile recent history without another spawn. Original unnamed encrypted or ambiguous assignments stay Unknown. Store-reopen qualification and service restart are not physical machine crash tests.
The original [control record](../../automations/upstream/retained-contracts.json) checks a write outside a Project before and after selecting Full Access and after restoring workspace permissions. This tests a different capability from observing Review Details. Verify the selected permission and the native thread again after restart.
Read the [official package lock](../../codex-runtime.lock.json) and [qualification record](../../automations/upstream/qualification.json) together. Earlier runs apply to the artifacts they identified. See [Acceptance boundaries](../testing/upstream-acceptance-boundaries.md) before interpreting a test as evidence for the installed app, physical voice or a live provider.
