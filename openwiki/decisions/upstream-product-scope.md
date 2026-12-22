---
type: Reference
title: "Retained upstream product capabilities"
description: "Current native integration, account and conversation scope, with excluded duplicate surfaces."
tags: ["decodex", "architecture"]
sources:
  - id: openwiki-source-586227b5591e5f24cdfe6427
    resource: repo://apps/decodex-cli/src/agent.rs
  - id: openwiki-source-bf03f317e64cfefd11f6ea83
    resource: repo://apps/decodex-gpui/src/agent_attached_branches.rs
  - id: openwiki-source-c76550e85b25876b339f9255
    resource: repo://apps/decodex-gpui/src/agent_context_settings.rs
  - id: openwiki-source-1bf529ea3f1649ac9a28334a
    resource: repo://apps/decodex-gpui/src/agent_conversation_tabs.rs
  - id: openwiki-source-77ad5024b567271a0f618fd7
    resource: repo://apps/decodex-gpui/src/agent_list_branch.rs
  - id: openwiki-source-02f8a02cdfa0616877cdad62
    resource: repo://apps/decodex-gpui/src/agent_list_status.rs
  - id: openwiki-source-2c7bc314483bf44378b72882
    resource: repo://apps/decodex-gpui/src/agent_live_side_chat.rs
  - id: openwiki-source-d010bdbb1b3aa74e508f8e66
    resource: repo://apps/decodex-gpui/src/agent_local_files.rs
  - id: openwiki-source-b2084dffd07b4229957a0f94
    resource: repo://apps/decodex-gpui/src/agent_prompt_edit.rs
  - id: openwiki-source-5e245e8cc4db92f2dbe2ba47
    resource: repo://apps/decodex-gpui/src/agent_prompt_fork.rs
  - id: openwiki-source-0f9840ddf9e841a062aa905a
    resource: repo://apps/decodex-gpui/src/agent_prompt_suggestions.rs
  - id: openwiki-source-56b561d7e6dd906d218aa9d1
    resource: repo://apps/decodex-gpui/src/agent_read_state.rs
  - id: openwiki-source-296a92a9cefecb19f0fc1f95
    resource: repo://apps/decodex-gpui/src/agent_sample_tests.rs
  - id: openwiki-source-912dbe8f46e7ec6026887bbe
    resource: repo://apps/decodex-gpui/src/agent_sample.rs
  - id: openwiki-source-012d0a3289dff03dd84a5971
    resource: repo://apps/decodex-gpui/src/agent_side_chat_question.rs
  - id: openwiki-source-01379a7fb49ab2d638863891
    resource: repo://apps/decodex-gpui/src/agent_skills.rs
  - id: openwiki-source-04e81f339ea9d70e791f5b0e
    resource: repo://apps/decodex-gpui/src/agent_text_link_hover_tests.rs
  - id: openwiki-source-5492b1cbc68c3bd377b618c8
    resource: repo://apps/decodex-gpui/src/agent_timeline_media.rs
  - id: openwiki-source-5606e779f593d160176b0a27
    resource: repo://apps/decodex-gpui/src/agent_transcript.rs
  - id: openwiki-source-40c9c6a55485557343853517
    resource: repo://apps/decodex-gpui/src/agent_usage_estimates.rs
  - id: openwiki-source-3fa6d6c49e3542409542045b
    resource: repo://apps/decodex-gpui/src/agent_work_browser.rs
  - id: openwiki-source-59ed67d26d1c310707a365e5
    resource: repo://apps/decodex-gpui/src/component_plugins.rs
  - id: openwiki-source-a16804a567889414868e5d67
    resource: repo://apps/decodex-gpui/src/settings_surface.rs
  - id: openwiki-source-5afd606185b0f01d8fc4f429
    resource: repo://apps/decodex-gpui/src/shell_diagnostics.rs
  - id: openwiki-source-2986b39185cca5c00a29ad1d
    resource: repo://apps/decodex-gpui/src/shell_status.rs
  - id: openwiki-source-14193a66abfb7d3230f476bf
    resource: repo://automations/portfolio.toml
  - id: openwiki-source-ac3a52e89a6632ea457c56b7
    resource: repo://automations/upstream/duty.json
  - id: openwiki-source-8b67a68a7ef89772aa8180d1
    resource: repo://automations/upstream/README.md
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-b1948e1beb6e361503aa2db1
    resource: repo://crates/decodex-codex/src/app_server_client.rs
  - id: openwiki-source-02bd3cfc9d4db9d1d1d8fd59
    resource: repo://crates/decodex-codex/src/app_server_client/context_preferences_tests.rs
  - id: openwiki-source-2b08587e9b26e203156110c8
    resource: repo://crates/decodex-codex/src/app_server_client/context_preferences.rs
  - id: openwiki-source-ecdf4586908bb6226955607a
    resource: repo://crates/decodex-codex/src/app_server_client/history_item.rs
  - id: openwiki-source-830a575f82404942511da59b
    resource: repo://crates/decodex-codex/src/app_server_client/prediction.rs
  - id: openwiki-source-38991dd5f5687970bfc48ba1
    resource: repo://crates/decodex-codex/src/app_server_client/sample.rs
  - id: openwiki-source-787f8ad27b8519fbed2bd039
    resource: repo://crates/decodex-codex/src/app_server_client/thread_fork.rs
  - id: openwiki-source-e379b8a714d71f87371ae328
    resource: repo://crates/decodex-components/src/plugins.rs
  - id: openwiki-source-3f3906c6a18399735bd2c213
    resource: repo://crates/decodex-core/src/conversation.rs
  - id: openwiki-source-cc0439b23243c3697ba49199
    resource: repo://crates/decodex-protocol/src/lib.rs
  - id: openwiki-source-0d29990b5fd295fa89a495ad
    resource: repo://crates/decodex-protocol/src/model_catalog.rs
  - id: openwiki-source-84719462dc44acb0bf71023b
    resource: repo://crates/decodex-runtime/src/account_api.rs
  - id: openwiki-source-a490ea3fbcddb9c007caf196
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_context_tests.rs
  - id: openwiki-source-4a57fba4bea69171318c6323
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_fork_tests.rs
  - id: openwiki-source-ead7f3ba21ec266ad1e56243
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_mcp_sharing_tests.rs
  - id: openwiki-source-a0063c7b07a1bc990ee9af6c
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process.rs
  - id: openwiki-source-f5d073da07bcb17ee416f3b5
    resource: repo://crates/decodex-runtime/src/account_launch/process_native_control_tests.rs
  - id: openwiki-source-b2869e6da778a74cb6afc667
    resource: repo://crates/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-e2f4e298ab0a4c683b92158d
    resource: repo://crates/decodex-runtime/src/account_service/personal_access_token.rs
  - id: openwiki-source-4e8482c0f2dbe370858a1b11
    resource: repo://crates/decodex-runtime/src/agent_context_settings_native_tests.rs
  - id: openwiki-source-720a745d503e0e60ebcad0c5
    resource: repo://crates/decodex-runtime/src/agent_detail.rs
  - id: openwiki-source-5bc08ad67fcdb104dfcde7bf
    resource: repo://crates/decodex-runtime/src/agent_permissions.rs
  - id: openwiki-source-d8df4be72e86f8bd3d65cce8
    resource: repo://crates/decodex-runtime/src/agent_plugins.rs
  - id: openwiki-source-3d25cb6558fde84d70520ac2
    resource: repo://crates/decodex-runtime/src/agent_read_state.rs
  - id: openwiki-source-8b32cad13ab2428dd54bd986
    resource: repo://crates/decodex-runtime/src/agent_skills.rs
  - id: openwiki-source-dbc533dc306a3f520c4241e0
    resource: repo://crates/decodex-runtime/src/agent.rs
  - id: openwiki-source-13f64682e8d77fd2c031de39
    resource: repo://crates/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-a4a2658e06fa2cf48ff4589e
    resource: repo://crates/decodex-runtime/src/agent/global_guardian.rs
  - id: openwiki-source-a7886792ad3e47b8e1afb7fa
    resource: repo://crates/decodex-runtime/src/agent/guardian_details.rs
  - id: openwiki-source-419a87794b421322302c7d9e
    resource: repo://crates/decodex-runtime/src/agent/project.rs
  - id: openwiki-source-2a0e86d8a9789b05a13deccc
    resource: repo://crates/decodex-runtime/src/agent/prompt_edit.rs
  - id: openwiki-source-e32adebfd6d3bf27dc186bad
    resource: repo://crates/decodex-runtime/src/agent/tests/auth_recovery.rs
  - id: openwiki-source-30c7edf894a639091ecbafc6
    resource: repo://crates/decodex-runtime/src/agent/tests/external_context.rs
  - id: openwiki-source-88f0c8f25b91c6fdaa9933ae
    resource: repo://crates/decodex-runtime/src/agent/timeline/summary.rs
  - id: openwiki-source-4f59431f3f6264a65208bdcb
    resource: repo://crates/decodex-runtime/src/agent/work_delivery.rs
  - id: openwiki-source-2da6601c3f30e806c504e991
    resource: repo://crates/decodex-runtime/src/host_credentials.rs
  - id: openwiki-source-003f00974f49a9f106bbcbea
    resource: repo://database/schema.sql
  - id: openwiki-source-58c0167d31c3e40dc89591ab
    resource: repo://database/src/agent_fork.rs
  - id: openwiki-source-fc5ad70343bb20c4e9d12540
    resource: repo://database/src/agent_process/attachments.rs
  - id: openwiki-source-6197a876b2effbe992b1e2ec
    resource: repo://database/src/agent.rs
  - id: openwiki-source-7c1fe4a0f054521cb1d94e08
    resource: repo://database/src/agent/collaboration.rs
generated: { by: "codex", at: "2026-12-22T06:52:11.872Z" }
verified:
  - by: openwiki/0.11.0
    at: 2026-12-22T06:52:11.872Z
---

# Product scope and native ownership

Decodex supplies a local workspace, account policy, work relationships and readable evidence. Codex supplies native conversation and tool execution. Adopt native capabilities through the admitted protocol rather than building a parallel execution system.

The user selected the [Assistant lifecycle extension](assistant-lifecycle.md) for implementation: authorized persistent-Agent teams, multiple durable wakes, optional RAGFlow Memory and invisible fresh-thread renewal. This is new authorized product scope. The lifecycle is implemented in the current source, with source and selected-native verification. It does not reopen unrelated deferred experiments or establish live RAGFlow or installed-app acceptance. The extension keeps the native execution and durable Work owners below.

## Implemented coordination and Guardian

The [Project, Agent and Work contract](project-agent-work.md) is the accepted and implemented contract for general-purpose collaboration. It defines shared English names for code and UI, an optional Assistant, existing Agents acting as Project Leads, one owner per Work, native Subagents, and scoped Collaboration Requests between independent Agents. It does not use fixed L0/L1/L2 business levels. The current ownership boundary is documented below.

Native permissions and private Review Details are selected product scope. Each conversation owns its permission mode; the global Guardian control only enables optional review records. Review Details are observation, not permission or Work acceptance. The retained contract catalog records an earlier installed scenario with two Projects, four Works, independent-Agent input and approval ownership, Pause/Resume, restart recovery and a Workspace/Full Access sequence. That historical qualification does not establish the current installed artifact or general model quality. Official Codex desktop Project presentation remains unobserved.

The default coordination surface uses `work_read` and `work_manage`. Users create persistent Agents directly. The selected Assistant can also create them under an exact delivered user delegation. Native Subagents own temporary execution. Managed-worker/manager creation and old goal/dependency tools are absent from tool descriptors and dispatch. Unsupported names receive the ordinary unknown-tool refusal. Native history and recorded tool declarations stay bound to their original conversations.

Permission changes use the selected native conversation's supported profile and reviewer settings. Existing child captures and pending human approvals retain native ownership. Optional private details retain bounded assistant output and terminal metadata without raw reasoning. Exact action associations are unavailable in the selected runtime and remain explicit. This does not select the separate native Guardian V3 experiment.

Decodex currently omits `disableImplicitProjectTrust` on `thread/start`. The Codex app-server applies its default without a separate Decodex prompt. Project trust can affect which configuration Codex loads. [Confirm each proposed change with the user](../../automations/upstream/retained-contracts.json) after explaining which projects it affects and what Codex would trust. This includes changes to the server default.

The current schema and protocol 4.32 store the business model directly. Native Projects provide catalog identity and directory context; Decodex retains Work and responsibility associations. A native Project entry does not prove synchronization with desktop saved Projects. Work association is not a new execution sandbox or automatic directory switch.

The retained-conversation repair reconciles unassigned native Project membership before input and preserves conflicts for inspection. The current schema retains actual native child-input receipts for Work attribution when native configuration permits nested V2 Code Mode. Recovery joins exact evidence without replay. V1 nesting remains supported; V2 keeps its direct-only default. These are repairs to retained integration contracts. Native Project identity and membership and Decodex Project presentation passed in the separate installed qualification. Official desktop saved-Project/sidebar presentation remains unobserved. See the [canonical contract](project-agent-work.md#qualification-and-evidence-limits).

The lifecycle follow-up preserves this scope. The schema records independent Agent ownership on a shared admitted native process and distinguishes visible input from native task-name proof for encrypted assignments. Guardian history recovery uses supported native reads after restart and preserves missing action associations. These changes repair retained behavior; they add no new reviewer or helper executor. The later installed qualification also repaired independent Agents that lacked conversation controls or sent input to the first Agent. It records the exact development artifact, preserved data scope and three unexplained complete-suite cleanup markers separately from the earlier full-workspace pass. Isolated controls passed; they do not establish the cleanup cause.

## Selected read-only views

The selected scope includes three views in the existing desktop:

- **Native memory summary:** Read and copy the current loaded root conversation's native summary. Codex selects the memory version and availability. Decodex adds no memory writer, automatic retention policy or implicit resume.
- **Collaboration history:** Retain exact local question replies, their delivery and receiving-turn outcome, plus independent contribution cycles and explicit owner assessments. A reply or returned contribution does not establish resolution or complete Work. Missing external reply bodies remain unknown.
- **Actual usage:** Read known whole-turn token deltas and recorded duration for a persistent Agent or retained Work references. Shared Work references, missing counters and unobserved child usage remain explicit. Linked turns can contain other activity; recorded duration is not Work elapsed time and these values are not a bill.

These views are available through local protocol 4.32 and the same source owners. Their reusable regression identities, exact-artifact checks and limits are in `selected_read_views` in the [stable retained contract catalog](../../automations/upstream/retained-contracts.json). Installed-app acceptance remains separate.

### Delegated task previews

The [approved task preview](https://github.com/acg-box/decodex/issues/2756) lets users identify assignments across Agents. Decodex shows a short excerpt of the latest confirmed assignment for the current conversation. A peer request must still match its current instruction and receiving turn. The task, Agent name and execution status have separate meanings. The preview cannot accept a contribution or complete a Work.

For a new direct assignment, Decodex marks eligible opening `decodex/work_instruction` text as `delegation`. Codex can show the first such input in a thread preview. If the full and saved pages are unavailable, Decodex shows identified opening instructions as **Task input** in the incomplete summary. The instruction keeps its application authority. A wake, retry, mixed update or mid-turn steer cannot supply this opening prompt. Decodex never resends an instruction to repair history.

Decodex omits recognized credentials from previews and excludes the new excerpts from CLI status output. Ordinary task text can appear before the user opens a chat. See [conversation input and recovery](../workflows/conversations-and-recovery.md) and the [retained contract](../../automations/upstream/retained-contracts.json).

## Current optional decisions

In the earlier six-item review, items 1–3 are delivered through the selected read-only views above. The user selected **item 4, persistent attached branches**. An explicit completed-turn branch uses native attachment, retains the exact source relationship and can be reopened from the Side chats menu. Creation sends no input and copies no native Goal. The child-visible history starts empty, while native inference retains the reviewed parent context. Source turn IDs preserve boundary provenance. Native attachment requires paginated source history; the public branch flow already checks this. It adds no automatic follow-up, scheduling, result merge or deletion policy. The retained `retained_attached_forks` evidence identifies its regressions and qualification limits.

The source and open Side chats share a tab strip. **+** starts a temporary Side chat without sending a message. Switching tabs preserves drafts and reading positions. **Hide tab** preserves a saved branch for **Side chats > Reopen**. **Discard temporary Side chat** removes the temporary branch.

Conversation topics are automatic. The service summarizes the first completed user exchange and checks for a sustained topic change after seven more exchanges. Side chat tabs use the topic. The source tab reads **Assistant** for the personal Assistant and **Main** for other conversations. This policy reuses isolated native structured requests and native naming. It does not rename the Agent, add a title-generation turn to the source, or change the deferred general exploration of `thread/sample`. See [automatic titles](../workflows/conversations-and-recovery.md#automatic-conversation-titles).

The user replaced the manual **Ask separately** popover with **Ask in side chat**. Completed-response and text-selection actions create an attached Side chat and stage the referenced passage in its unsent draft. The source draft stays separate. The user sends through the normal composer and can continue asking questions. The manual sampler toolbar and menu entries are removed. See [conversation presentation](../architecture/conversation-presentation.md).

The native `thread/sample` API remains for next-message suggestions. It produces one response on a temporary inherited fork without executing tools or adding input to the source. Native Codex owns cleanup. Persistent Side chats use `thread/fork` with `attachToSource`; subsequent messages use normal turns. These are different API contracts. This product choice retains sampling and changes only the manual question presentation.

**Item 5, the native Guardian V3 experiment, waits for upstream maturity** ([issue #2563](https://github.com/acg-box/decodex/issues/2563)). Existing global Guardian controls retain their scope.

Decodex provides the same user controls for every verified account. Organization administration is outside the product scope. This excludes a [custom managed configuration server](https://github.com/acg-box/decodex/issues/2564) (item 6), [workspace announcements](https://github.com/acg-box/decodex/issues/2747), administrator billing, workspace usage dashboards and email requests to an owner. Codex still enforces applicable configuration and permissions.

[Local file viewing](https://github.com/acg-box/decodex/issues/2746) is supported. Decodex keeps its text reader and inline attachment previews. An explicit action can open supported local documents and media in a trusted macOS application. See [Open a local file](../architecture/conversation-presentation.md#open-a-local-file).

Decodex owns the [reply link hint](../architecture/conversation-presentation.md#prose-links-and-formulas). Show only the host of a labelled HTTP or HTTPS destination on hover. Keep navigation explicit. Do not request the destination, resolve redirects or add a runtime setting.

## Approved desktop refinements

The later manual review approved original items **2, 3, 6, 7, 9, 10, 12 and 15**. These are delivered in [PR 2537](https://github.com/acg-box/decodex/pull/2537):

| Original item | Retained capability |
| --- | --- |
| 2 | Reviewed native branching from a locked conversation, with source and draft preservation. |
| 3 | Bounded structured math, including aligned equations, boxed models and grouped scripts. |
| 6 | Host hour-cycle and time-zone formatting for reset and expiry labels. |
| 7 | Clickable prose URLs with complete destinations and literal code handling. |
| 9 | Native V3 public reasoning summaries supplied as quiet voice context. |
| 10 | A call stays with its owner while the user browses other conversations. |
| 12 | Unsent question drafts return to the composer after exact terminal turn evidence. |
| 15 | Rich streaming previews withhold unfinished link destinations until closure, newline or completion. |

**Original items 13 and 31, board-only native messaging and the related coordination choice, remain undecided** in [issue 2539](https://github.com/acg-box/decodex/issues/2539). The current native collaboration surface stays available. These eight approvals do not select other historical proposals.

The [retained contracts](../../automations/upstream/retained-contracts.json) and [validation index](../../automations/upstream/retained-evidence.json) record source references and qualified limits. The implementation used focused desktop, storage and wire tests. It did not install or release an application or add a new live-provider or physical-audio qualification.

## Model retirement and native catalogs

For **original item 28**, use the explicit native default when a complete catalog omits the selected model or its retirement deadline has passed. An upgrade suggestion alone does not trigger a change. New Agent settings and idle loaded Agent recovery use the existing native settings and receipt paths. The desktop no longer cycles through a fixed model or reasoning-effort list when a current catalog is unavailable.

The native model catalog already refreshes automatically; this work does not add another model directory, poller or provider. See [model retirement](../workflows/models-and-settings.md#unavailable-models-and-speed) for the preserved settings and validation limits, and `retained_model_retirement_defaults` in the [retained contracts](../../automations/upstream/retained-contracts.json).

Diagnostic-log upload (**original item 24**) is excluded at the user's request to protect privacy. Terminal queue-navigation keys, copy-on-select and additional semantic range-copy gestures (**items 16, 17 and 25**) are not selected. Clipboard latency (**item 22**) requires a reproduced defect before maintenance work starts. Existing desktop copy behavior remains supported.

## Next-message suggestions and current choices

The user selected **original item 26** with automatic generation, controlled by **Settings > Agents > Assistance > Next-message suggestions**: a newly completed answer in the selected independent root conversation requests one suggestion when its composer is empty. The latest eligible visible answer can be considered after reopening or enabling suggestions. An existing draft prevents automatic generation. The composer menu retains **Suggest next message…** for an explicit request. Press **Tab** in the focused empty message field to place the current suggestion in the composer as one undoable edit. Other fields, Shift-Tab and nonempty drafts keep normal focus navigation. Later edits are preserved, and acceptance does not send a message. The switch defaults on. Disabling prevents automatic requests. The feature uses the existing native sampler and conversation refresh; it adds no separate poller. See [the suggestion workflow](../workflows/conversations-and-recovery.md#next-message-suggestions) and `retained_prompt_suggestions` in the [retained contracts](../../automations/upstream/retained-contracts.json).

**Original items 19 and 69**, authenticated remote execution, remain deferred in [issue 1693](https://github.com/acg-box/decodex/issues/1693). **Item 21** retains Decodex account management: independent account observations and reset-credit requests use the existing account API client. This decision does not make those operations inherit native `application.network` policy.

**Item 27 is deferred until the final research review**, tracked in [issue #2562](https://github.com/acg-box/decodex/issues/2562). Do not implement or enable deferred mailbox preemption from this review. The user rejected the proposed schema-size risk indication for **item 30**; its diagnostic gap remains tracked in [issue 2546](https://github.com/acg-box/decodex/issues/2546). Do not add that indication or automatic budget tuning. **Item 29** is selected as a per-server switch in **Settings > Agents > Context defaults**. It edits only an existing user-configured server’s native `startup_readiness`: `catalog` when on, `connection` when off. A valid native cache can satisfy startup; tool execution still needs a live connection. The configuration roundtrip qualifies the setting boundary, not MCP cache performance or installed-app behavior. No global enablement is selected.

## Selected conversation improvements

The current selected desktop scope includes these original review items:

| Item | Retained behavior |
| --- | --- |
| 39 | One Decodex cloud identity for work, loading and the welcome entrance, including menu-bar loading. |
| 42 | A color-only working-text sweep with a static reduced-motion presentation. |
| 50 | Reconnect the same live, saved, never-dispatched follow-up slot. Changed sources, uncertain delivery, pending requests and compaction keep their existing fences. |
| 65 | Find in loaded retained conversation text, including folded activity and the current live revision, with explicit earlier-history loading. |
| 78 | Native child model and effort with distinct resolved-creation, requested-legacy and current-thread provenance. |

The user also approved these bounded additions:

| Item | Retained behavior |
| --- | --- |
| 35 | Locate an exact known item in the main conversation. Reuse loaded content; read an unloaded same-turn window through native anchors and cursors. Keep the return action in the header and omit per-message nearby-history buttons. |
| 43 | Show the native-retained command output line count while output is collapsed. |
| 67 | Find conversations with the same registered native resource type and identity, including archive filtering and paging. No historical upload or PDF scan is selected. |
| 72 | Show cost beside Context. Prefer reported native dollars. If needed, estimate text-token cost from recorded usage and official API prices. Keep the scope to one conversation. |

Item 67 uses the current shared native store. Exact current local conversations can open; hidden archived, replaced or unmanaged owners provide a copied native reference. This does not adopt external conversations or create new associations. **Item 71** is deferred in [issue 2549](https://github.com/acg-box/decodex/issues/2549). **Item 77** is not selected. Items 57 and 64 add no speaker or channel configuration.

**Item 36** is covered by the existing Decodex warning system. Exact unchanged notices stay dismissed until their source changes or recovers; opening Settings does not reset dismissal. This does not select a new native warning viewer or pin controls.

**Items 32, 33, 37, 40, 52, 54, 56 and 81 are excluded.** Codex owns its app-server self-diagnostics. Decodex diagnoses its own product and integration failures. The standalone Codex startup-configuration UI, query and dedicated qualification helper are retired. Diagnostic export and upload capabilities are not selected. Ordinary conversation Markdown export and normal error or warning presentation remain retained.

The manual proposal records have current dispositions. Deferred research does not authorize implementation, experimental activation, a new setting or daily maintenance debt. Microphone selection does not select independent output-device or input-channel controls. The [current contracts](../../automations/upstream/retained-contracts.json) retain approvals, deferrals, exclusions and duplicates. The [qualification index](../../automations/upstream/retained-evidence.json) separates executed Decodex tests, source inspection, unchanged runtime identities and installed-app limits. Pause the maintenance owner during manual catch-up. Resume the internal Decodex duty only under explicit user authorization. Keep the former desktop definition paused while the internal duty owns the workload.

## Conversation list and remaining manual scope

**Item 59 is delivered** in [PR 2559](https://github.com/acg-box/decodex/pull/2559). A locally managed conversation row offers **Fork**. The action opens that exact source, reads its latest completed native turn and reuses the existing explicit after-turn confirmation. Source and unrelated drafts survive navigation and cancellation. Creation sends no input. Native inventory rows without a local managed source gain no adoption path. The focused client checks do not establish installed-app or live-provider acceptance.

**Item 74 is implemented** as independent status filters in the existing conversation browser and Project-grouped Work list. Each view saves its selection through the existing host-local presentation preference owner and offers **All statuses** to clear it. The filter reuses displayed status facts and combines with Project and search filters. Exact row opening, source drafts and Work details retain their existing owners. It adds no model grouping, command center, execution policy or native runtime change. The [retained contract](../../automations/upstream/retained-contracts.json) records the source and original qualification limits. Physical app restart, installed UI and live-provider acceptance remain separate, and native maintenance state owns merge reconciliation.

The following native options remain deferred research:

| Item | Scope | Tracking |
| --- | --- | --- |
| 49 | Guardian selects root evidence around native child handoffs. | [Issue 2556](https://github.com/acg-box/decodex/issues/2556) |
| 66 | Fresh native Subagent client-tool inheritance and upstream readiness. | [Issue 2553](https://github.com/acg-box/decodex/issues/2553) |
| 68 | Native Guardian decision-comparison readiness. | [Issue 2554](https://github.com/acg-box/decodex/issues/2554) |
| 70 | Native managed-worktree tools, considered with LayerFS research. | [Issue 2555](https://github.com/acg-box/decodex/issues/2555) |
| 79 | Structured JSON evidence for native Guardian review. | [Issue 2557](https://github.com/acg-box/decodex/issues/2557) |

Items 44 and 82 are not selected. Item 46 shares the retired parser scope of item 38. Item 58 adds no separate next-message suggestion feature. The ignored native async-classifier override in item 62 must not become an ineffective setting; it is distinct from the retained background-compaction control.

Conditional research on [account-safe cross-process MCP sharing](https://github.com/acg-box/decodex/issues/2524) and [a supported complete critical-path interface](https://github.com/acg-box/decodex/issues/2525) also retains its existing issues. These records preserve deferred scope; they do not authorize implementation or add daily maintenance debt.

## Maintenance ownership and current qualification

The Codex app owns the standalone daily upstream maintenance automation. Each
occurrence starts a new chat in its assigned managed worktree. The [duty declaration](../../automations/upstream/duty.json)
and [operating procedure](../operations/codex-upstream-autopilot.md) define the cadence,
run isolation and checkpoint publisher. Keep the former Decodex Agent wake cancelled.
An authorized manual catch-up pauses the standalone automation. Resuming it requires
explicit user authorization.

The [current review](../../automations/upstream/current-review.json) records the
fixed upstream delta. The [qualification](../../automations/upstream/qualification.json)
records the exact signed artifact and named retained consumers. The qualified native
runtime enables same-process MCP sharing by default and honors its native setting.
Decodex uses that setting for compatible connections and private legacy fallback.
Check [MCP qualification](../../automations/upstream/qualification.json#local_mcp_sharing)
for the selected artifact. Task-preview checks cover a separate contract.
Cross-process sharing and Guardian V3 remain deferred at their existing decisions.

## Native compatibility maintenance

Keep native execution, enforcement and algorithms in Codex. Decodex maintains its actual launch, configuration, custom-tool routing, authorization, protocol and presentation consumers. Native source inclusion alone does not establish configured activation, supported client behavior or artifact qualification.

| Item | Retained Decodex boundary |
| --- | --- |
| 55 | Keep launch environment and verified helpers correct; native Codex restores login-shell PATH. |
| 60 | Preserve the native model source and configuration boundary; retain one model-context catalog owner. |
| 73 | Keep supported client-tool routing, callback content and authorization if strict Code Mode exposure is explicitly selected later. |
| 75 | Check supported native/model capability and the current client-tool discovery boundary if ranked search is explicitly selected later. |
| 76 | Preserve real parent/root turn attribution where the supported caller contract requires it. Work relationships do not establish native turn causality. |

Items 45 and 48 also retain native ownership. These decisions select no replacement executor or search algorithm and enable no experiment. Source inspection has not reproduced an item-76 defect; retain the narrow caller-attribution check without claiming scenario qualification. Run affected Decodex checks when a concrete integration change requires proof.

## Current integration boundary

Native Codex resumes and continues an existing conversation on its saved configured provider after the default changes; new conversations use the new default. The existing user-approved recovery action requires an actual structured `modelProviderMismatch` on the live native connection. Clicking **Fork** in the input bar creates and opens the branch without a second confirmation or Cancel control. Decodex retains the existing completed-turn source preparation and durable fork receipt. Creation keeps the original conversation and draft and sends no message. The next explicit send shares inherited context with that provider. Ordinary branches and Side chats still retain their source provider. This decision adds no automatic service switch or native policy bypass. See [provider recovery](../workflows/conversations-and-recovery.md#continue-after-a-provider-change) and the [retained contract](../../automations/upstream/retained-contracts.json).

| Area | Decodex responsibility |
| --- | --- |
| Conversations | Preserve native identity, canonical inputs, drafts and complete history export. Explicit native branches keep the original conversation; same-thread edits remain a separate choice. |
| Agent coordination | Keep one accountable owner per Work, current requirements, exact Results, assessment and scoped independent Collaboration. Native Subagents remain native execution. |
| Tools and connections | Show observed capabilities and origin, and select enabled native skills for input. Configure plugin installation and connections per account in Codex. Discovery does not install or enable tools. |
| Rich output | Render supported Markdown and structured content. The embedded MCP HTML viewer and its callback execution path are retired. |
| Approvals and recovery | Use exact current request identity and native enforcement. Unknown outcomes require reconciliation, not automatic replay. |
| Accounts | Accept verified credentials across plans. Use native identity, permissions and quota for account routing. Treat plan names as metadata. Imported ChatGPT PAT accounts use their verified identity without synthetic OAuth expiry or refresh tokens. |
| Voice | Retain the subscription dictation and live paths described in the voice integration page. Source support is not an installed-app acceptance result. |

The bridge admits installed-plugin observations but rejects local plugin list/read/install/reconcile management and MCP configuration reload. Historical plugin observations remain readable; these records do not restore removed management controls.

Provider authentication recovery recording, formerly O24, is also retired. Saved recovery history remains readable without generating new notifications or outgoing work.

The desktop does not need a duplicate plugin marketplace, plugin publishing workflow or embedded browser to use these native capabilities. A local skill picker selects an already enabled skill. The explicit [EGM Component](../integrations/elephant-goldfish.md) controls invoke the original native plugin lifecycle; they do not reopen generic plugin management through the Agent bridge.

## Retained native additions

Tool and file-change details use exact native thread, turn and item identities. The detail path uses the current native item-read API and preserves an unavailable result when that request fails. This detail path does not replace bulk transcript paging.

Eligible root conversations expose native read receipts in **Conversation settings**. Read and unread marks require the reviewed native revision and local source identity. Reading does not acknowledge a result, and these receipts do not replace Dock handoff or attention state.

The client also exposes a bounded, explicitly invoked ephemeral prediction fork. It inherits the loaded parent's context, tools and permissions. It is not a tool-free recap or an automatic background job. Its caller must own authorization and event routing. Next-message suggestions use the separate native sampling path described above; the isolated recap path remains separate.

Native launch policy requests full-fork prefix preservation, model-specific subagent context defaults and Agent message wakeups. Tool ordering stays native-owned; the removed description-first feature is not requested. The pinned native CLI uses gRPC over standard input and output for the packaged Code Mode host.

Background compaction and retention of marked client tool outputs are configurable native additions. Settings > Agents > Context defaults Native and Agent preferences > Context defaults read and write the same native configuration used by manual `config.toml` edits. An omitted value follows the native feature default; explicit effective project configuration takes priority. Explicit off values remain valid, and saving a default does not restart loaded conversations. The panel distinguishes saved user and effective project values. This preserves the existing controls when native defaults change.

Recorded instruction delivery requests retention only for `work_instruction` outputs. This covers initial delegation and explicit follow-up instructions while keeping application tool authority. Wakes, capacity retries and arbitrary external results remain unselected. Codex owns the retention decision and budget.

The context panel does not expose a switch to hide native collaboration tools, and launch policy does not force that native option. Replacing the model's native collaboration surface remains a separate product decision. Persistent Decodex work records and native subagent execution keep their current owners.

See [Runtime architecture](../architecture/runtime-architecture.md#context-defaults), [Agent coordination](../architecture/chief-coordination.md) and [Acceptance boundaries](../testing/upstream-acceptance-boundaries.md).

## Adoption and evidence

The managed [HumanCommand checkpoint](https://github.com/acg-box/decodex/issues/2585) is outside product scope. Leave that capability unadvertised. Keep ordinary approval requests, native denials and required runtime checks in effect.

Inspect official upstream source and the schema generated by the installed binary before adding an adapter. Separate upstream capability, local implementation, automated checks and installed-app acceptance. A retained DTO or database receipt alone does not establish an active UI or writer.

The previous numbered optional-feature table was a dated review, not permanent permission to preserve every feature. Its original decisions remain in Git history. Keep this page focused on current boundaries and use focused integration pages for behavior.

See [Tools and integrations](../integrations/tools-plugins-and-apps.md), [Agent coordination](../architecture/chief-coordination.md), [Subscription voice](../integrations/subscription-voice.md) and [Acceptance boundaries](../testing/upstream-acceptance-boundaries.md).
