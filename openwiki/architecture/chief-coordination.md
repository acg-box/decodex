---
type: Reference
title: "Project, Agent and Work coordination"
description: "Local work ownership, native conversation dispatch, explicit branches and recovery."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T09:35:20.916Z
sources:
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-aaad73c239fc171e8ea938fb
    resource: repo://apps/decodex-client/src/composer/voice.rs
  - id: openwiki-source-089416ff3a3d14ee079fa032
    resource: repo://apps/decodex-client/src/drafts.rs
  - id: openwiki-source-eb88c17a8448e5b1e983d1fb
    resource: repo://apps/decodex-client/src/prompt.rs
  - id: openwiki-source-a3724d960bbabd58038454ae
    resource: repo://apps/decodex-client/src/prompt/recovery.rs
  - id: openwiki-source-db677a1a49d79aa582cd4f1f
    resource: repo://apps/decodex-client/src/settings/agents.rs
  - id: openwiki-source-f1814041f71d2891eea4256e
    resource: repo://apps/decodex-client/src/settings/memory.rs
  - id: openwiki-source-35e85a1805673e76fe8570af
    resource: repo://apps/decodex-client/src/tabs.rs
  - id: openwiki-source-13f56920aebe772809cff1b1
    resource: repo://apps/decodex-client/src/tabs/branches.rs
  - id: openwiki-source-50df2bd2763e6d30f1a5eb4b
    resource: repo://apps/decodex-client/src/timeline/delivery.rs
  - id: openwiki-source-784acef896096825c555f092
    resource: repo://apps/decodex-client/src/timeline/process.rs
  - id: openwiki-source-ebf3e73ff3bc2c3e321e6795
    resource: repo://apps/decodex-client/src/work/context.rs
  - id: openwiki-source-7c62754dd8954a85c75c4d47
    resource: repo://apps/decodex-client/src/work/evidence.rs
  - id: openwiki-source-2c3d8796cca8357bf6d0be34
    resource: repo://apps/decodex-client/src/work/exchanges.rs
  - id: openwiki-source-2abe084d20cbd637b45a6b3f
    resource: repo://apps/decodex-client/src/work/graph.rs
  - id: openwiki-source-5c6a67850ae4e9439aabbf3f
    resource: repo://apps/decodex-client/src/work/overview.rs
  - id: openwiki-source-d3150ae619c8c781abd42785
    resource: repo://apps/decodex-client/src/work/relations/data.rs
  - id: openwiki-source-18f223c7492649048835802f
    resource: repo://apps/decodex-client/src/work/relations/data/calls.rs
  - id: openwiki-source-2887e5d94a58be35ae914b0b
    resource: repo://apps/decodex-client/src/work/saved.rs
  - id: openwiki-source-3c793186ffb048f2ac143ef8
    resource: repo://apps/decodex-client/src/work/usage.rs
  - id: openwiki-source-dd3d9c6f06aeda0d6934e766
    resource: repo://apps/decodex-components/src/ragflow_service.rs
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-7fd09b8381c77167be15c501
    resource: repo://packages/decodex-codex/src/app_server_client/archive.rs
  - id: openwiki-source-ce544b0e849ab01b45307c54
    resource: repo://packages/decodex-codex/src/app_server_client/context_preferences.rs
  - id: openwiki-source-02891e5cb8fe59bcce91b6c5
    resource: repo://packages/decodex-codex/src/app_server_client/provider_recovery.rs
  - id: openwiki-source-b5bcd4929a8d240e90c88624
    resource: repo://packages/decodex-codex/src/app_server_client/thread_fork.rs
  - id: openwiki-source-fd88af758be46f03903305e7
    resource: repo://packages/decodex-core/src/work.rs
  - id: openwiki-source-914b5ea78c3133e2eabb3890
    resource: repo://packages/decodex-database/src/agent_fork.rs
  - id: openwiki-source-0fe4a093d2535e867a220932
    resource: repo://packages/decodex-database/src/agent_guardian.rs
  - id: openwiki-source-8d204639a1f4d9371cab418e
    resource: repo://packages/decodex-database/src/agent_misalignment.rs
  - id: openwiki-source-f083d7f80f0eb23b0a329078
    resource: repo://packages/decodex-database/src/agent_process/attachments.rs
  - id: openwiki-source-9719f8a03697b4871fbfb430
    resource: repo://packages/decodex-database/src/agent.rs
  - id: openwiki-source-daf7edf6f82b3a3e5e95fab1
    resource: repo://packages/decodex-database/src/agent/archive.rs
  - id: openwiki-source-292c8546dcac70b1b1eff377
    resource: repo://packages/decodex-database/src/agent/collaboration.rs
  - id: openwiki-source-e0054fea7393cfe9b537ab46
    resource: repo://packages/decodex-database/src/agent/deletion.rs
  - id: openwiki-source-f481660441a21bcc4441f1b8
    resource: repo://packages/decodex-database/src/assistant.rs
  - id: openwiki-source-1b68d2cf70725f1bf4dc6289
    resource: repo://packages/decodex-database/src/guardian_settings.rs
  - id: openwiki-source-a8d013b21b0d39974826cc9f
    resource: repo://packages/decodex-database/src/usage_evidence.rs
  - id: openwiki-source-244559324f893bf10a1de9e1
    resource: repo://packages/decodex-database/src/works.rs
  - id: openwiki-source-dd0bc1b3d5781cb144b86d79
    resource: repo://packages/decodex-database/src/works/collaboration.rs
  - id: openwiki-source-cce5786f75d7c9c9ff2880cc
    resource: repo://packages/decodex-database/src/works/commands.rs
  - id: openwiki-source-ee9ace0804c8e7e465fad2cc
    resource: repo://packages/decodex-database/src/works/inputs.rs
  - id: openwiki-source-061a00e3fbb260b9270b31b9
    resource: repo://packages/decodex-database/src/works/overview.rs
  - id: openwiki-source-f2176c75bacf099dc4be3702
    resource: repo://packages/decodex-database/src/works/plans.rs
  - id: openwiki-source-f972ffa27e4fac2eb6855b7b
    resource: repo://packages/decodex-database/src/works/tests/plans.rs
  - id: openwiki-source-f161fa7b52a6580ab58da5d9
    resource: repo://packages/decodex-database/src/works/tests/review.rs
  - id: openwiki-source-fcaf16fe3cd805fbbe7247ae
    resource: repo://packages/decodex-protocol/src/model_catalog.rs
  - id: openwiki-source-52ba125d438b8fd5dbd05320
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_fork_tests.rs
  - id: openwiki-source-c287970e1175d9246e0e1394
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_project_sync_tests.rs
  - id: openwiki-source-091d1200454187567e826832
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_project_work_tests.rs
  - id: openwiki-source-787aa57812be7bea7fbaa11b
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_registration_tests.rs
  - id: openwiki-source-32abaefed7234dccfae76625
    resource: repo://packages/decodex-runtime/src/agent_collaboration_detail.rs
  - id: openwiki-source-bb5257de7915f0d5811a3668
    resource: repo://packages/decodex-runtime/src/agent_host.rs
  - id: openwiki-source-7630716de9053aae8a2a29b7
    resource: repo://packages/decodex-runtime/src/agent_initial_settings.rs
  - id: openwiki-source-9c1e71cd960343076d3103eb
    resource: repo://packages/decodex-runtime/src/agent_visibility.rs
  - id: openwiki-source-b6c7e1ff59c73b0e854405e3
    resource: repo://packages/decodex-runtime/src/agent.rs
  - id: openwiki-source-907d15be833b4734e666df7b
    resource: repo://packages/decodex-runtime/src/agent/archive.rs
  - id: openwiki-source-5771d43a1aea08f405c63e82
    resource: repo://packages/decodex-runtime/src/agent/assistant_instructions.md
  - id: openwiki-source-1980c27cade944e9e6241eea
    resource: repo://packages/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-1ce0fd77bfc3567b0e62efb7
    resource: repo://packages/decodex-runtime/src/agent/coordination.md
  - id: openwiki-source-04b97d5dba0e5fdfd028ddee
    resource: repo://packages/decodex-runtime/src/agent/guardian_details.rs
  - id: openwiki-source-29132fd75f96fb3ecc108fbf
    resource: repo://packages/decodex-runtime/src/agent/instructions.md
  - id: openwiki-source-1c3e78f5cdba8ad344e3d4da
    resource: repo://packages/decodex-runtime/src/agent/managed_tools.rs
  - id: openwiki-source-63ff4388fc5243c0dc54561c
    resource: repo://packages/decodex-runtime/src/agent/native_settings.rs
  - id: openwiki-source-0bb19c6e2188edbd42bcf944
    resource: repo://packages/decodex-runtime/src/agent/native_subagents.rs
  - id: openwiki-source-471255e6f942ce5f6f5dd369
    resource: repo://packages/decodex-runtime/src/agent/project.rs
  - id: openwiki-source-f2b17a23722d01afcad27a24
    resource: repo://packages/decodex-runtime/src/agent/prompt_edit.rs
  - id: openwiki-source-2f40077fa28c185c2b3fb95b
    resource: repo://packages/decodex-runtime/src/agent/tests.rs
  - id: openwiki-source-de93048e9c81c4c2db07f473
    resource: repo://packages/decodex-runtime/src/agent/tests/external_context.rs
  - id: openwiki-source-27d68226c8a805dd08e87d34
    resource: repo://packages/decodex-runtime/src/agent/tests/native_agent_wake.rs
  - id: openwiki-source-b9ac4c4832661a9ff874d9a7
    resource: repo://packages/decodex-runtime/src/agent/tests/task_history.rs
  - id: openwiki-source-da695a60fde221eed7f598c1
    resource: repo://packages/decodex-runtime/src/agent/work_delivery.rs
  - id: openwiki-source-f3a862f75e057947c429664e
    resource: repo://packages/decodex-runtime/src/agent/work.rs
  - id: openwiki-source-a0a78bc2a5e99b424fc7b59f
    resource: repo://packages/decodex-runtime/src/application_collaboration.rs
  - id: openwiki-source-0b3b2cc522405a962522ba64
    resource: repo://packages/decodex-runtime/src/application_workspace.rs
  - id: openwiki-source-19ebe537abb8a57fe49cf7f7
    resource: repo://packages/decodex-runtime/src/application.rs
generated: { by: "codex", at: "2026-12-28T11:44:16.030Z" }
---

# Project, Agent and Work coordination

Project, Agent and Work are separate durable objects. An Agent has one current native conversation. Assistant and Project Lead are responsibilities of an existing Agent. The user can work directly with the Project Lead from discussion through delivery. One Agent can own Work in several Projects. There is no fixed L0/L1/L2 hierarchy or mandatory personal router.

The [accepted contract](../decisions/project-agent-work.md) defines the shared vocabulary and state rules. A user can create a persistent Agent. The selected Assistant can do so under an exact, delivered user delegation. Native Codex owns temporary Subagents and their execution. The persistent owner decides whether their evidence meets the requirements.

## Owners and flow

The accepted [Assistant lifecycle design](../decisions/assistant-lifecycle.md) extends this model with delegated persistent-Agent management, optional RAGFlow Memory and fresh native contexts behind one Agent identity. The implementation reuses the existing Work, Collaboration and Inbox owners. Lightweight teams group existing Agents and responsibilities; membership grants no private-history access. Independent wakes retain their own due times. Assistant is built in and always available from the sidebar. Its first use creates an idle independent Agent and selects its role in one transaction. It does not submit a first message. Give it continuing instructions in chat. The optional RAGFlow component uses Install, Update and Uninstall. Installation prepares the service and account. The model form accepts one shared OpenAI-compatible Base URL and optional API key, plus separate extraction and embedding model IDs. Save verifies both APIs and initializes Memory automatically. There is no separate Connect action.

Ordinary chat uses native Codex instructions. When a manager thread starts or resumes, the service connects the `decodex` MCP server. Its `work_read` and `work_manage` tools let the user start Work in the same conversation. The service adds role instructions for the personal Assistant, an initial delegation or a parent assignment. Only the selected Assistant receives `assistant_read`, `assistant_manage`, `assistant_memory` and personal context. The service checks that role again at use. [Save reply](../workflows/work-review-and-reuse.md#keep-a-response) stores a private local reference. It leaves the next ordinary message unchanged.

The coordinator matches each MCP call to the active thread, turn, tool, arguments and process owner. It accepts the call once. A resumed thread can still contain a tool declaration from its original client. Decodex rejects those client calls without creating a pending question. It does not edit the native history or fork the thread to change its tools.

New Assistant Memory connections learn from completed public dialogue automatically. Bounded recall supplies relevant personal evidence to the Assistant through native untrusted `additionalContext`. Project Agents receive neither this memory context nor its connection. See the [Assistant lifecycle](../decisions/assistant-lifecycle.md#optional-ragflow-knowledge-and-memory) for extraction, scope and failure behavior.

The desktop sends typed commands to the service. SQLite owns Projects, Agent responsibilities, Work requirements, holds, Results, assessments and Collaboration Requests. The local service can save Assistant settings, schedule or cancel future duties and update review details while the native host is unavailable. Creating a delegated Agent needs the live coordinator. Codex owns threads, turns, Subagents, messages, waits, context, Goals, permissions and enforcement.

A new independent conversation can derive its initial settings from its actual first pending user input. An Assistant is not required. Explicit model and compatible effort choices are retained. If a complete catalog omits the selected model or shows an elapsed retirement deadline, creation uses its explicit default when available. The normal model workflow describes this [retirement policy](../workflows/models-and-settings.md#unavailable-models-and-speed). A bound conversation or uncertain native effect never uses this bootstrap path. After native creation, Decodex materializes the thread name before Project reconciliation.

Several independent conversations can share one admitted native process. Each Agent attaches only after that process has created or resumed its exact native thread. The binding preserves the process account, generation and live-owner fences; Project membership alone grants no process authority.

A Work has one accountable Agent, immutable requirements revisions and explicit completion criteria. Use `work_read` to page through authorized headers or inspect one outcome. Shared Assistant headers give access to the selected summary fields only. Use `work_manage` with a stable command ID and the same content for retries. The service checks authority and saves the result transactionally. A peer request carries no user authority.

An Agent can propose a [Work plan](../workflows/work-review-and-reuse.md) with `work_manage`. The proposal creates no assignments. The user can dismiss it, save its outcomes and required inputs, or start the plan. Starting a saved plan checks the current project and instructions. Dispatch uses the existing inbox and checks pauses and required inputs again. A native Codex turn plan describes the current turn and cannot start a Work plan.

The evidence chain is Work -> requirements -> issued instruction -> execution -> Result -> assessment. Native evidence keeps exact thread, turn and item identities. [LayerFS](../decisions/layerfs-workspaces.md) pins selected files from the native conversation folder. Identity checks establish provenance; the owner still judges whether the Result meets the requirements. Native completion, transport delivery, acceptance, a Guardian Review and a read receipt do not complete Work.

Follow [Review and reuse Work](../workflows/work-review-and-reuse.md) to keep an accepted answer, check an input against its source and record what happened later.

Codex owns skill selection. Use the optional [EGM workflow](../integrations/elephant-goldfish.md) for an independent review when a second opinion is useful. Decodex does not inject a recommendation into a turn.

Project membership does not grant private conversation access. Agent and granted Material scope is applied in SQL before bounded reads. A native conversation still has its actual execution directory and Project. Associating Work with another Project does not switch that directory, change permissions or create a sandbox. Use a separate execution context when hard isolation is required.

Before dispatch, Decodex resumes the exact retained native conversation and reconciles its registered Project. An unassigned conversation can join that native Project through `thread/metadata/update`. Existing matching membership is reused. Conflicting or unavailable membership and changed roots park that Agent's input for inspection; other queued Agents can continue. The operation keeps the conversation, execution directory and native permissions. Native catalog and membership readback do not establish the official desktop's saved-Project or sidebar presentation.

## Native contributions and independent Collaboration

The owner saves a contribution intent before native dispatch. A new helper uses the returned `nativeTaskName` as its native task name and `nativePrompt` as its message. Direct native calls retain their existing attribution. Visible child input can prove the exact prompt, sender, recipient, ancestry and receiving turn; one unique parent activity then completes the binding.

Native V2 can encrypt the child input. In that case, Decodex can verify the prepared task name, native parent metadata, root turn and unique parent activity. It records this as task-identity proof, not plaintext verification. Source history can recover a named assignment after a missed input event. The legacy unnamed encrypted Work bindings remain Unknown; their prompts are not reconstructed.

The control acceptance follow-up recovered the native owner and exact encrypted delivery for the old venue and lodging helpers. Their own returned messages identified the expected Work contributions. This corroborates the result association, but it does not prove that the encrypted input equals the prepared instruction. The follow-up did not write inferred Work bindings. See `retained_project_agent_work.controls_followup` in the [retained contract evidence](../../automations/upstream/retained-contracts.json).

An exact `work_read` request can inspect up to five recent parent turns and use native child history to recover an existing binding. It does not spawn, resend or run a polling controller. Result evidence must match the recorded receiving turn or verified root-turn assignment. Script text, quoted messages and timing do not establish dispatch. V1 retains its native prompt and activity path.

The selected native backend comes from native model metadata and configuration. A feature flag alone does not establish V1 or V2. Qualified V2 can wake its idle owner from native completion. V1 uses the native wait tool for required Results. Neither path needs Ultra or a local polling controller.

V2 exposes collaboration directly to the model by default. Nested V2 qualification uses the supported native `multi_agent_v2.non_code_mode_only=false` setting. Decodex does not change that default or add a second executor. The retained exact-artifact tests distinguish V1, permitted V2 nesting and default direct-only behavior.

Independent Agents cooperate through scoped Collaboration Requests in the existing durable inbox. Sending can queue while the recipient is busy. Delivery is distinct from acceptance; acceptance requires the exact delivered turn. A returned contribution remains pending until the owner accepts it or requests repair. Repair keeps the same request and adds a new immutable instruction. Required requests must be handled before Work completion. Cancellation affects that request; late evidence remains history.

Questions first stay within the assignment and existing authority. A Subagent uses native messages and waits. An independent Agent uses the scoped request. The owner escalates only missing decisions or authority to the user. Ask Me approvals remain human-owned. Agent conversations stay available after individual Work completes.

## Native child model metadata

Select a native child in the graph or its context view to inspect its last reported model and reasoning effort. Missing values stay unknown. These are thread settings. They cannot establish what ran on a particular turn. Match the child’s thread name and agent number to the graph. Read the actual assignment and reply to identify the review.

Native activity detail keeps a separate creation record. `subAgentActivity` model and effort are resolved creation settings and use **Created with**. Legacy collaboration metadata describes requested settings and uses **Spawn requested**. This presentation preserves native permission and speed ownership and adds no execution request. The retained contract and qualification limits are in `retained_desktop_feedback.child_model_metadata` in the [contract catalog](../../automations/upstream/retained-contracts.json).

## Read-only collaboration evidence and usage

Select a connection to see each interaction in order. **Show sources** gives the native event, turn and item. A completed turn points from the child back to the parent. A compact send can omit the message text. **Show latest reply** reads the verified child’s most recent public reply on demand. It can come from a different turn. The client never uses it to fill in a missing sent message.

Open collaboration history to inspect a retained question and its answer. The join uses the Agent, native thread and question ID. The UI distinguishes saved answers and delivery. A receipt or a finished receiving turn cannot establish resolution. An answer from another client can leave a question without a locally recorded body.

Independent contribution history uses the request and immutable instruction identities. A repair creates another cycle. Earlier cycles keep their own sources and do not borrow the current cycle's acceptance or owner assessment. Native admission observations append evidence in the existing inbox without rewriting the original request or waking an Agent. The display adds no automatic escalation or acceptance policy.

Expand **Recorded usage** in the Agent inspector. For a task in Work, expand **Details** first. Agent totals count each Agent, native thread and turn once. Work uses exact Result, native delivery and peer admission references across retained requirements. A turn referenced by several outcomes appears as shared and is excluded from the linked totals for any one Work. Missing receipts and unobserved child usage remain unknown.

The reader sums known whole-turn input and output deltas, and separately sums recorded native duration. It does not sum cumulative thread counters or convert provider amounts into a bill. Recorded durations can overlap and are not Work elapsed time. Bounded source examples identify the underlying turns; the aggregate still covers all retained matching receipts. See the [qualification limits](../testing/upstream-acceptance-boundaries.md#selected-read-only-views).

## Persistence and recovery

Work, instructions, inbox delivery, requirements, Results, assessments and command receipts survive restart. A retry with the same command ID and exact content returns its committed receipt before mutable external evidence is checked again. Unknown native effects are reconciled from exact history. No missing acknowledgment authorizes replay, a second spawn or optimistic completion.

Changes preserve earlier instructions, Results and accepted assessments. A revised Work can use an earlier Result only after an explicit reuse decision. Required inputs must still match their checks when the owner completes the Work. A user pause blocks new contributions and completion. Clearing the pause preserves any independent blocker. Running native actions, Goals and children continue unless interrupted through Codex.

Ordinary input resumes the retained native conversation. The selected Assistant can renew at a safe input boundary through a fresh native thread. Its stable Agent, Work and Inbox remain unchanged. Exact previous native contexts remain readable.

Known external ownership rejects input before enqueueing it. A race can leave accepted but unsent input; that input remains a user-decision record and needs a fresh explicit send when ownership returns. One Agent's external writer does not block unrelated Agents. Prior-boot process death still requires positive kernel evidence; optional metadata failures do not close the shared transport.

## Inbox and native queues

The existing inbox owns Decodex user input, async answers and peer application evidence. These retain different provenance and recovery rules. Decodex validates dispatch state and native ownership, records intent, then submits the exact native turn. It does not write the same input to a second native queue.

Keep one pending copy until the service can admit it. A native queue can start the next input after a turn stops for confirmation. This could bypass a pending decision. Decodex submits admitted input through `turn/start` or `turn/steer`. Use `clientUserMessageId` to match a receipt, never as proof that a retry is safe. A later wake cannot reuse a delivered message's text, attachments or one-time settings.

If Codex pauses for confirmation, the service records the finding and holds each unclaimed user message in one transaction. It retires replies tied to a specific question separately. A claimed send has an unknown outcome until Codex acknowledges it. See [Recover a queued follow-up](../workflows/conversations-and-recovery.md#recover-a-queued-follow-up).

**Retain marked tool outputs** in Context defaults edits the native `features.retain_client_tool_outputs` preference. A recorded `work_instruction` can request bounded retention. Wake events and capacity retries stay transient. The SQLite record remains authoritative even if Codex drops an output during compaction.

## Archive synchronization

Codex owns the archive state. The service observes the exact native thread IDs bound to retained local work. It searches active threads first, then searches archived threads for the remaining IDs. Both lists include every provider and source kind. A positive archived observation hides the exact conversation, including a root Agent; a positive active observation restores it. An absent ID, an empty title or a completed status does not authorize deletion.

The reader sends up to 100 `includedThreadIds` per `thread/list` request. It keeps confirmed matches when a later page fails and leaves the other bindings unchanged. It never widens the search to a full catalog scan. For unlisted Side chats, verify the native source of each fork and group only those with the same `attachedToThreadId`. Check both lists for that source, including empty forks. A failed read leaves the state unknown.

Archive observations refresh in the background on a five-second interval. Only one refresh runs at a time within a native process generation; a changed set of bindings can request an earlier refresh. Work snapshots use confirmed observations without waiting for the native read. A new process starts with no inherited observations, and a late result from an earlier process cannot replace them. The service does not write a second archive flag into SQLite.

The active snapshot supplies the conversation list and the Agents graph. The [task map](desktop-workspace.md) reads saved goals and their required inputs separately, on demand. Every positively confirmed archived conversation is hidden, including root Agents. Filtering removes incident relationships, pending-event entries and context references from the view. Hidden conversation records leave the active Project view. Live children of a hidden parent remain visible as independent roots in this projection. Stored work and the original hierarchy remain intact. A later positive active observation restores visibility without an application restart.

A confirmed archive ends local pending interactions. The service discards user input that never reached dispatch, cancels pending capacity retries, retires old questions and notices, and clears scheduled checks. It retains sent history, claimed delivery receipts and Work records. Native notifications, positive catalog observations and an archived resume rejection use the same cleanup. Restoring a conversation does not resend discarded input. The desktop removes the archived conversation from active navigation, hides retry controls and ends voice capture owned by that conversation. Archive preserves its saved draft.

The graph reads native descendants for each exact conversation. It bounds discovery to ten pages and tracks results by owner and thread. The Side chats strip uses a separate set of local branch receipts. Native Subagent activity does not create a local branch tab.

An unused local draft has no native archive state. Use the explicit service-owned cleanup command in [Commands and validation](../operations/commands-and-validation.md#discard-an-unused-local-draft). The service rejects cleanup when the target contains real work or references.

## Permanent conversation deletion

Deletion starts from an archived conversation. The service freezes the exact current native thread and its earlier Assistant contexts before it sends native delete requests. It deletes every recorded context, confirms native absence after uncertain replies, then purges local conversation content. A partial failure remains in the Archive list for retry. A repeated request uses the same frozen identities; it does not delete an unrelated conversation.

The local purge removes inbox text, partial outputs, usage, context revisions, pending questions and other conversation state. It keeps content-free completion receipts. Independently owned Work and Results survive. An Agent identity needed by those records can remain as an anonymous resolved record. On confirmation the desktop removes the matching drafts and transcript state, including stale references in other drafts.

Deleting the selected Assistant conversation preserves its stable identity, configuration and learned RAGFlow Memory. It clears the native binding and returns the Assistant to an empty idle conversation. Archive continues to retain history and does not have deletion semantics.

## Native child requests and approvals

Native child requests resolve through verified thread-spawn ancestry to the owning local work item, with cycle and depth bounds. A fork alone does not establish child authority. Child approvals retain the child's native identity; child ownership does not grant local manager-tool authority.

Guardian observations are durable review evidence. They neither authorize execution nor wake work by themselves. Approval UI must answer the exact pending request and preserve uncertainty when acknowledgment is unavailable.

Review Details can retain exposed native assistant output. The selected native protocol supports raw-event subscription at thread creation, but not on resume. After a completed review, bounded history recovery checks the newest 32 private candidates in the same directory and up to five turns per candidate. It verifies the native parent before retaining output. Raw reasoning is excluded. The protocol does not supply an exact action Review association; this remains explicit. Missing records remain possible, and these observations never authorize or replay an action.

## Explicit conversation branches

A user can create a native branch before an input, after its completed turn, or as an attached branch after that turn. This is a separate action from a same-thread history edit. The source conversation keeps its history. Codex owns the new thread and copied context. Ordinary forks defer copied Goal continuation. Attached forks use `attachToSource`, start without the source Goal snapshot and leave the original Goal with its original conversation.

Decodex reserves a new local work item before the native request. It saves the acknowledged native ID before a separate history read. A lost creation reply stays uncertain and cannot authorize another fork. Recovery of a known ID validates its exact source boundary and expected visible history without starting a model turn. An attached child starts with no visible turns; native inference still retains the reviewed parent context. The saved source turn IDs remain provenance for the branch boundary.

If Codex reports that the saved provider is missing, review the provider names before you choose **Create fork**. Decodex checks the native thread and configuration again. A change to the default alone does not start recovery. A policy conflict keeps the conversation read-only. You can start a new chat or contact your administrator. Failed input stays unsent until you choose what to do with it.

An ordinary branch is an independent user-created conversation. An attached branch keeps its exact source Agent as its local parent. Both forms are persistent conversations that retain the source role and Project association. Neither copies pending inbox work or dependency edges. An acknowledged fork has an explicit ownership record that permits it to use the source process. An old parent identifier does not grant this authority. A branch does not create another Assistant.

Before-input branches use the canonical input and draft handback. After-turn branches keep the source draft. When the new draft is empty and the user is still on the same source, the client copies ordinary text, attachments and references without sending anything.

Open **Conversation settings** and choose **Side chats** to inspect the most recent creation attempts. Refresh an uncertain or acknowledged receipt before taking another action. Only a verified target can open. Close a saved tab to hide it. Closing a temporary tab discards that side chat. An idle saved chat can be archived. See [conversation recovery](../workflows/conversations-and-recovery.md) for the recovery steps.

## Verification and navigation

Use the focused tests in `agent/tests/external_context.rs`, `agent/tests/native_subagents.rs`, `agent/tests/archive.rs`, `agent_host.rs` and `agent_visibility.rs`. Check `tabs.rs` and `client.rs` for side chat receipts, keyboard navigation and draft cleanup. Distinguish fixture tests, installed-runtime tests and provider runs.

See [Desktop workspace](desktop-workspace.md), [Subscription voice](../integrations/subscription-voice.md), and [Runtime architecture](runtime-architecture.md).

## Current workflow documentation

Read [conversation recovery](../workflows/conversations-and-recovery.md), [settings](../workflows/models-and-settings.md) and [approvals](../workflows/approvals-and-native-ownership.md) for the consolidated contracts. Native execution remains in Codex; completion reports remain evidence for the Agent to assess.
