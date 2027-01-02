---
type: Reference
title: "Retained upstream product capabilities"
description: "Current native integration, account and conversation scope, with excluded duplicate surfaces."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T09:46:59.246Z
sources:
  - id: openwiki-source-586227b5591e5f24cdfe6427
    resource: repo://apps/decodex-cli/src/agent.rs
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-44aa55887b54590ecc5f8adc
    resource: repo://apps/decodex-client/src/composer/attachments.rs
  - id: openwiki-source-1a68a5d329c6103a6cd7f239
    resource: repo://apps/decodex-client/src/composer/details/resources.rs
  - id: openwiki-source-712aec84cbf36be653d4f0ee
    resource: repo://apps/decodex-client/src/composer/suggestions.rs
  - id: openwiki-source-b1483c83d4b69a58308453be
    resource: repo://apps/decodex-client/src/composer/usage.rs
  - id: openwiki-source-6cd357ac4689faa2d8166501
    resource: repo://apps/decodex-client/src/islands/status.rs
  - id: openwiki-source-759b817b68ad8f0d1eb964b7
    resource: repo://apps/decodex-client/src/islands/status/delivery.rs
  - id: openwiki-source-eb88c17a8448e5b1e983d1fb
    resource: repo://apps/decodex-client/src/prompt.rs
  - id: openwiki-source-64277aeed315f914a96a92a9
    resource: repo://apps/decodex-client/src/prompt/jobs.rs
  - id: openwiki-source-a3724d960bbabd58038454ae
    resource: repo://apps/decodex-client/src/prompt/recovery.rs
  - id: openwiki-source-6b9f815602ec204b34e0bf05
    resource: repo://apps/decodex-client/src/prompt/view.rs
  - id: openwiki-source-db677a1a49d79aa582cd4f1f
    resource: repo://apps/decodex-client/src/settings/agents.rs
  - id: openwiki-source-85be06543fe6608d138fce3b
    resource: repo://apps/decodex-client/src/settings/components.rs
  - id: openwiki-source-5943824c572191e1173db2d0
    resource: repo://apps/decodex-client/src/settings/diagnostics.rs
  - id: openwiki-source-4e0b0cb63b5a53af88a53255
    resource: repo://apps/decodex-client/src/sidebar/catalog/page.rs
  - id: openwiki-source-35e85a1805673e76fe8570af
    resource: repo://apps/decodex-client/src/tabs.rs
  - id: openwiki-source-a11ce5a0ea72d45f43e8ab7f
    resource: repo://apps/decodex-client/src/tabs/memory.rs
  - id: openwiki-source-633426c21cddfc21a460d82c
    resource: repo://apps/decodex-client/src/tabs/options.rs
  - id: openwiki-source-6a9ce9ff937109b829e63617
    resource: repo://apps/decodex-client/src/timeline/find/context.rs
  - id: openwiki-source-adbdf2b821428f511bc84beb
    resource: repo://apps/decodex-client/src/timeline/pages.rs
  - id: openwiki-source-784acef896096825c555f092
    resource: repo://apps/decodex-client/src/timeline/process.rs
  - id: openwiki-source-6cff318b5b56d90e89d4c014
    resource: repo://apps/decodex-client/src/timeline/rich_text.rs
  - id: openwiki-source-471604eaa6ea219a765af16a
    resource: repo://apps/decodex-client/src/work.rs
  - id: openwiki-source-28aeae6362f62ed0a6720dbe
    resource: repo://apps/decodex-client/src/work/files.rs
  - id: openwiki-source-4901f461c0c4082c91c7cb5b
    resource: repo://apps/decodex-client/src/work/keep.rs
  - id: openwiki-source-d3150ae619c8c781abd42785
    resource: repo://apps/decodex-client/src/work/relations/data.rs
  - id: openwiki-source-3c793186ffb048f2ac143ef8
    resource: repo://apps/decodex-client/src/work/usage.rs
  - id: openwiki-source-cccf1ac7350dbcd1b60f9502
    resource: repo://apps/decodex-components/src/plugins.rs
  - id: openwiki-source-14193a66abfb7d3230f476bf
    resource: repo://automations/portfolio.toml
  - id: openwiki-source-ac3a52e89a6632ea457c56b7
    resource: repo://automations/upstream/duty.json
  - id: openwiki-source-7dcbb082d2502f1ec4386c39
    resource: repo://automations/upstream/prompts/maintainer.md
  - id: openwiki-source-8b67a68a7ef89772aa8180d1
    resource: repo://automations/upstream/README.md
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-ce544b0e849ab01b45307c54
    resource: repo://packages/decodex-codex/src/app_server_client/context_preferences.rs
  - id: openwiki-source-eee4503b4d05bb92cd896323
    resource: repo://packages/decodex-codex/src/app_server_client/prediction.rs
  - id: openwiki-source-02891e5cb8fe59bcce91b6c5
    resource: repo://packages/decodex-codex/src/app_server_client/provider_recovery.rs
  - id: openwiki-source-a6905a2917fa4a10eb60c37a
    resource: repo://packages/decodex-codex/src/app_server_client/sample.rs
  - id: openwiki-source-b5bcd4929a8d240e90c88624
    resource: repo://packages/decodex-codex/src/app_server_client/thread_fork.rs
  - id: openwiki-source-6d0adcb5a8e9c47aa0755b5a
    resource: repo://packages/decodex-codex/src/conversation.rs
  - id: openwiki-source-1a9778c49490d97726509b50
    resource: repo://packages/decodex-core/src/conversation.rs
  - id: openwiki-source-14c689e3eea99a411cf50ccb
    resource: repo://packages/decodex-database/schema.sql
  - id: openwiki-source-914b5ea78c3133e2eabb3890
    resource: repo://packages/decodex-database/src/agent_fork.rs
  - id: openwiki-source-f083d7f80f0eb23b0a329078
    resource: repo://packages/decodex-database/src/agent_process/attachments.rs
  - id: openwiki-source-9719f8a03697b4871fbfb430
    resource: repo://packages/decodex-database/src/agent.rs
  - id: openwiki-source-292c8546dcac70b1b1eff377
    resource: repo://packages/decodex-database/src/agent/collaboration.rs
  - id: openwiki-source-4a2f89735ffbede55dbdcf33
    resource: repo://packages/decodex-database/src/agent/delegation.rs
  - id: openwiki-source-bcf19d10fe9512b006a1ba7a
    resource: repo://packages/decodex-protocol/src/lib.rs
  - id: openwiki-source-fcaf16fe3cd805fbbe7247ae
    resource: repo://packages/decodex-protocol/src/model_catalog.rs
  - id: openwiki-source-5bf626b6c0ea6d600f479b57
    resource: repo://packages/decodex-protocol/src/wire.rs
  - id: openwiki-source-bd265a6114a4e652895641df
    resource: repo://packages/decodex-runtime/src/account_api.rs
  - id: openwiki-source-2069ad729d135377ded7d4d3
    resource: repo://packages/decodex-runtime/src/account_api/activation.rs
  - id: openwiki-source-39f06ed8128df904a8a84a2e
    resource: repo://packages/decodex-runtime/src/account_api/connected.rs
  - id: openwiki-source-ee0868332494b40c48ce44a0
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_context_tests.rs
  - id: openwiki-source-52ba125d438b8fd5dbd05320
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_fork_tests.rs
  - id: openwiki-source-d8f30c11a71d57933e26e530
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_layerfs_tests.rs
  - id: openwiki-source-f84e7ddff3e947fcd7b09758
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_mcp_sharing_tests.rs
  - id: openwiki-source-8276c0aec499eeb3ef9458a8
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_mcp_socket_tests.rs
  - id: openwiki-source-cfda33d9352074a99f6b8a99
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process.rs
  - id: openwiki-source-3961236414810425de5a7e71
    resource: repo://packages/decodex-runtime/src/account_launch/process_native_control_tests.rs
  - id: openwiki-source-a0ce3a835c15c1381f204d11
    resource: repo://packages/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-1ed63d2d40979b51b31bce1f
    resource: repo://packages/decodex-runtime/src/account_service/personal_access_token.rs
  - id: openwiki-source-43efce6c4d81969225e74bcc
    resource: repo://packages/decodex-runtime/src/agent_detail.rs
  - id: openwiki-source-28588acfd35271f8c19f51eb
    resource: repo://packages/decodex-runtime/src/agent_permissions.rs
  - id: openwiki-source-ee602d9972f55dd5bfd5b635
    resource: repo://packages/decodex-runtime/src/agent_plugins.rs
  - id: openwiki-source-704559b70930684b45e1e3e3
    resource: repo://packages/decodex-runtime/src/agent_read_state.rs
  - id: openwiki-source-4a035c89991a37bbaf1e3381
    resource: repo://packages/decodex-runtime/src/agent_skills.rs
  - id: openwiki-source-8f9d4418860499e35f465618
    resource: repo://packages/decodex-runtime/src/agent_titles.rs
  - id: openwiki-source-40705b8cefebf7b5912bbb64
    resource: repo://packages/decodex-runtime/src/agent_titles/host.rs
  - id: openwiki-source-b6c7e1ff59c73b0e854405e3
    resource: repo://packages/decodex-runtime/src/agent.rs
  - id: openwiki-source-1980c27cade944e9e6241eea
    resource: repo://packages/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-0459cac06ba03e8f53d6dfac
    resource: repo://packages/decodex-runtime/src/agent/global_guardian.rs
  - id: openwiki-source-04b97d5dba0e5fdfd028ddee
    resource: repo://packages/decodex-runtime/src/agent/guardian_details.rs
  - id: openwiki-source-471255e6f942ce5f6f5dd369
    resource: repo://packages/decodex-runtime/src/agent/project.rs
  - id: openwiki-source-cf50185633c9a86a70525e0c
    resource: repo://packages/decodex-runtime/src/agent/tests/auth_recovery.rs
  - id: openwiki-source-de93048e9c81c4c2db07f473
    resource: repo://packages/decodex-runtime/src/agent/tests/external_context.rs
  - id: openwiki-source-da695a60fde221eed7f598c1
    resource: repo://packages/decodex-runtime/src/agent/work_delivery.rs
  - id: openwiki-source-f3a862f75e057947c429664e
    resource: repo://packages/decodex-runtime/src/agent/work.rs
  - id: openwiki-source-19ebe537abb8a57fe49cf7f7
    resource: repo://packages/decodex-runtime/src/application.rs
  - id: openwiki-source-3092d1c21706c0d3f2b94802
    resource: repo://packages/decodex-runtime/src/host_credentials.rs
generated: { by: "codex", at: "2026-12-28T14:33:41.867Z" }
---

# Product scope and native ownership

Decodex supplies a local workspace, account policy, work relationships and readable evidence. Codex supplies native conversation and tool execution. Adopt native capabilities through the admitted protocol rather than building a parallel execution system.

The user selected the [Assistant lifecycle extension](assistant-lifecycle.md) for implementation: authorized persistent-Agent teams, multiple durable wakes, optional RAGFlow Memory and invisible fresh-thread renewal. This is new authorized product scope. The lifecycle is implemented in the current source, with source and selected-native verification. It does not reopen unrelated deferred experiments or establish live RAGFlow or installed-app acceptance. The extension keeps the native execution and durable Work owners below.

## Implemented coordination and Guardian

The [Project, Agent and Work contract](project-agent-work.md) is the accepted and implemented contract for general-purpose collaboration. It defines shared English names for code and UI, an optional Assistant, existing Agents acting as Project Leads, one owner per Work, native Subagents, and scoped Collaboration Requests between independent Agents. It does not use fixed L0/L1/L2 business levels. The current ownership boundary is documented below.

Native permissions and private Review Details are selected product scope. Each conversation owns its permission mode; the global Guardian control only enables optional review records. Review Details are observation, not permission or Work acceptance. The retained contract catalog records an earlier installed scenario with two Projects, four Works, independent-Agent input and approval ownership, Pause/Resume, restart recovery and a Workspace/Full Access sequence. That historical qualification does not establish the current installed artifact or general model quality. Official Codex desktop Project presentation remains unobserved.

The [coordination tools](../architecture/chief-coordination.md#owners-and-flow) expose `work_read` and `work_manage` over MCP. Users create persistent Agents directly. The selected Assistant can also create them under an exact delivered user delegation. Native Subagents own temporary execution. Retired tool names cannot create workers, managers, goals or dependencies. The service leaves each conversation and its native history in place.

Permission changes use the selected native conversation's supported profile and reviewer settings. Existing child captures and pending human approvals retain native ownership. Optional private details retain bounded assistant output and terminal metadata without raw reasoning. Exact action associations are unavailable in the selected runtime and remain explicit. This does not select the separate native Guardian V3 experiment.

The current schema and [local protocol](../architecture/runtime-architecture.md) store the business model directly. Decodex reads scoped goals and their links with `GetWorkMap`. This query does not add a tool or a prompt to Codex. Native Projects provide catalog identity and directory context; Decodex retains Work and responsibility associations. A native Project entry does not prove synchronization with desktop saved Projects. Work association is not a new execution sandbox or automatic directory switch.

The retained-conversation repair reconciles unassigned native Project membership before input and preserves conflicts for inspection. The current schema retains actual native child-input receipts for Work attribution when native configuration permits nested V2 Code Mode. Recovery joins exact evidence without replay. V1 nesting remains supported; V2 keeps its direct-only default. These are repairs to retained integration contracts. Native Project identity and membership and Decodex Project presentation passed in the separate installed qualification. Official desktop saved-Project/sidebar presentation remains unobserved. See the [canonical contract](project-agent-work.md#qualification-and-evidence-limits).

The lifecycle follow-up preserves this scope. The schema records independent Agent ownership on a shared admitted native process and distinguishes visible input from native task-name proof for encrypted assignments. Guardian history recovery uses supported native reads after restart and preserves missing action associations. These changes repair retained behavior; they add no new reviewer or helper executor. The later installed qualification also repaired independent Agents that lacked conversation controls or sent input to the first Agent. It records the exact development artifact, preserved data scope and three unexplained complete-suite cleanup markers separately from the earlier full-workspace pass. Isolated controls passed; they do not establish the cleanup cause.

## Selected read-only views

The selected scope includes three views in the existing desktop:

- **Native memory summary:** Read and copy the current loaded root conversation's native summary. Codex selects the memory version and availability. Decodex adds no memory writer, automatic retention policy or implicit resume.
- **Collaboration history:** Retain exact local question replies, their delivery and receiving-turn outcome, plus independent contribution cycles and explicit owner assessments. A reply or returned contribution does not establish resolution or complete Work. Missing external reply bodies remain unknown.
- **Actual usage:** Read known whole-turn token deltas and recorded duration for a persistent Agent or retained Work references. Shared Work references, missing counters and unobserved child usage remain explicit. Linked turns can contain other activity; recorded duration is not Work elapsed time and these values are not a bill.

These views are available through the local protocol and the same source owners. Their reusable regression identities, exact-artifact checks and limits are in `selected_read_views` in the [stable retained contract catalog](../../automations/upstream/retained-contracts.json). Use `archived_desktop_evidence` in the catalog to recover the exact source, selectors and results for the retired client. Check the current NSH app separately.

### Delegated task previews

The [approved task preview](https://github.com/acg-box/decodex/issues/2756) lets users identify assignments across Agents. Decodex shows a short excerpt of the latest confirmed assignment for the current conversation. A peer request must still match its current instruction and receiving turn. The task, Agent name and execution status have separate meanings. The preview cannot accept a contribution or complete a Work.

For a new direct assignment, Decodex marks eligible opening `decodex/work_instruction` text as `delegation`. Codex can show the first such input in a thread preview. If the full and saved pages are unavailable, Decodex shows identified opening instructions as **Task input** in the incomplete summary. The instruction keeps its application authority. A wake, retry, mixed update or mid-turn steer cannot supply this opening prompt. Decodex never resends an instruction to repair history.

Decodex omits recognized credentials from previews and excludes the new excerpts from CLI status output. Ordinary task text can appear before the user opens a chat. See [conversation input and recovery](../workflows/conversations-and-recovery.md) and the [retained contract](../../automations/upstream/retained-contracts.json).

## Current optional decisions

In the earlier six-item review, items 1–3 are delivered through the selected read-only views above. The user selected **item 4, persistent attached branches**. An explicit completed-turn branch uses native attachment, retains the exact source relationship and can be reopened from the Side chats menu. Creation sends no input and copies no native Goal. The child-visible history starts empty, while native inference retains the reviewed parent context. Source turn IDs preserve boundary provenance. Native attachment requires paginated source history; the public branch flow already checks this. It adds no automatic follow-up, scheduling, result merge or deletion policy. The retained `retained_attached_forks` evidence identifies its regressions and qualification limits.

A single conversation shows its title. **New temporary side chat** opens a separate draft without sending a message. The source and open Side chats then share a tab strip. Switching tabs preserves drafts and reading positions. **Hide tab** preserves a saved branch for **Side chats > Reopen**. **Discard temporary Side chat** removes the temporary branch.

Conversation topics are automatic. The service summarizes the first completed user exchange and checks for a sustained topic change after seven more exchanges. Side chat tabs use the topic. The personal Assistant tab reads **Assistant**. Other top-level source tabs read **Main**. A delegated task shows the recipient name and, when assigned, the agent number. A task without side chats uses the same space for its title. This policy reuses isolated native structured requests and native naming. It does not rename the Agent, add a title-generation turn to the source, or change the deferred general exploration of `thread/sample`. See [automatic titles](../workflows/conversations-and-recovery.md#automatic-conversation-titles).

Use **Ask in side chat** on a completed response or a selection. It opens an attached Side chat and stages the passage in its draft. The source draft stays separate. When **Quote reply** is available in the conversation outline, it appends the reply to the current draft. Review either draft before you send it. The manual **Ask separately** sampler is retired. See [conversation presentation](../architecture/conversation-presentation.md).

The native `thread/sample` API remains for next-message suggestions. It produces one response on a temporary inherited fork without executing tools or adding input to the source. Native Codex owns cleanup. Persistent Side chats use `thread/fork` with `attachToSource`. Subsequent messages use normal turns.

**Item 5, the native Guardian V3 experiment, waits for upstream maturity** ([issue #2563](https://github.com/acg-box/decodex/issues/2563)). Existing global Guardian controls retain their scope.

Decodex provides the same user controls for every verified account. Organization administration is outside the product scope. This excludes a [custom managed configuration server](https://github.com/acg-box/decodex/issues/2564) (item 6), [workspace announcements](https://github.com/acg-box/decodex/issues/2747), administrator billing, workspace usage dashboards and email requests to an owner. Codex still enforces applicable configuration and permissions.

[Local file viewing](https://github.com/acg-box/decodex/issues/2746) is supported. Decodex keeps its text reader and inline attachment previews. An explicit action can open supported local documents and media in a trusted macOS application. See [Open a local file](../architecture/conversation-presentation.md#open-a-local-file).

Use the [reply link hint](../architecture/conversation-presentation.md#prose-links-and-formulas) to inspect a destination. The design calls for a host-only hint on labelled web links. The current NSH text view supplies its own destination hint. Opening a web address requires a press. Hovering must not send a request.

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

**Item 26** covers optional [next-message suggestions](../workflows/conversations-and-recovery.md#next-message-suggestions). Use a single native sample for a new answer. It can supply a follow-up draft or two replies to a highlighted question. Opening history can reuse a matching result without generating one. Leave the decision to send with the user. The setting is on by default. Sampling can use quota.

**Original items 19 and 69**, authenticated remote execution, remain deferred in [issue 1693](https://github.com/acg-box/decodex/issues/1693). **Item 21** retains Decodex account management. A matching Codex connection can supply [usage and reset inventory](../operations/accounts-and-routing.md#usage-refresh). The Decodex account client still handles independent checks and credit redemption. Those direct requests keep their own network policy.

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

**Item 36** is covered by the existing Decodex warning system. An unchanged warning stays dismissed until its source changes or recovers. Opening Settings preserves the dismissal. For conversation and Work reminders, see [Decisions and deliveries](../architecture/desktop-workspace.md#decisions-and-deliveries). This does not select a new native warning viewer or pin controls.

**Items 32, 33, 37, 40, 52, 54, 56 and 81 are excluded.** Codex owns its app-server self-diagnostics. Decodex diagnoses its own product and integration failures. The standalone Codex startup-configuration UI, query and dedicated qualification helper are retired. Diagnostic export and upload capabilities are not selected. Ordinary conversation Markdown export and normal error or warning presentation remain retained.

[GitHub Issues](https://github.com/acg-box/decodex/issues) tracks product choices and deferred research. Follow the [upstream maintenance procedure](../operations/codex-upstream-autopilot.md#publish-a-checkpoint) when new evidence changes a choice. Deferred research grants no permission to implement a feature, enable an experiment or add a setting. Microphone selection does not select independent output-device or input-channel controls. The [retained contracts](../../automations/upstream/retained-contracts.json) preserve the scope and limits of earlier decisions. The [qualification index](../../automations/upstream/retained-evidence.json) separates executed Decodex tests, source inspection, unchanged runtime identities and installed-app limits.

## Conversation list and remaining manual scope

**Item 59** specifies a Fork action on managed conversation rows. Its original [qualification](https://github.com/acg-box/decodex/pull/2559) predates the NSH client. In the current client, choose **Fork after turn** from the message actions. The provider recovery banner also uses the latest completed turn. The external Codex catalog is for preview and adoption.

**Item 74** calls for independent conversation and Work filters. The Work list stores its own selection. Use **All statuses** to clear it. The external Codex browser has its own title search and ordering. It does not supply local Agent status.

The following native options remain deferred research:

| Item | Scope | Tracking |
| --- | --- | --- |
| 49 | Guardian selects root evidence around native child handoffs. | [Issue 2556](https://github.com/acg-box/decodex/issues/2556) |
| 66 | Fresh native Subagent client-tool inheritance and upstream readiness. | [Issue 2553](https://github.com/acg-box/decodex/issues/2553) |
| 68 | Native Guardian decision-comparison readiness. | [Issue 2554](https://github.com/acg-box/decodex/issues/2554) |
| 70 | Native managed-worktree tools. The [LayerFS decision](layerfs-workspaces.md) selects one owner for Decodex working files. Its macOS integration check runs separately. | [Issue 2555](https://github.com/acg-box/decodex/issues/2555) |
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

Keep the test for an explicit legacy helper under the experimental 2026-07-28 MCP protocol separate from the default connection-sharing tests. An explicit 2025-06-18 version can be rejected at thread start. Do not use the result of a default-mode test to qualify the mixed configuration.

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

Decodex omits `disableImplicitProjectTrust` on `thread/start`. The Codex app-server applies its default without a separate Decodex prompt. Project trust can change which configuration Codex loads. [Confirm each proposed change with the user](https://github.com/acg-box/decodex/issues/2800) after you explain which projects it affects and what Codex would trust. This includes changes to the server default.

Codex can continue a saved conversation on its configured provider when the default changes. If the live connection reports a structured `modelProviderMismatch` or `modelProviderNotConfigured`, Decodex checks the original and current providers and the exact thread. Choose **Fork** to review the destination. **Cancel** leaves the original draft in place. **Create fork** creates a separate branch without sending input. A later explicit send uses the new provider. Ordinary branches and Side chats retain the source provider. See [provider recovery](../workflows/conversations-and-recovery.md).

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

Use the [native launch defaults](../workflows/models-and-settings.md#native-launch-defaults) for experimental features. Codex controls helper context limits, fork prefixes and tool ordering. The pinned CLI uses gRPC over standard input and output for the packaged Code Mode host.

**Settings → Agents → Context defaults** uses the same native configuration as manual `config.toml` edits. An omitted value follows the native default. Project configuration can override a saved user value. Explicit off remains valid. Changing a default does not restart a loaded thread. The panel displays effective values and any differing saved values.

Recorded instruction delivery requests retention only for `work_instruction` outputs. This covers initial delegation and explicit follow-up instructions while keeping application tool authority. Wakes, capacity retries and arbitrary external results remain unselected. Codex owns the retention decision and budget.

The context panel does not expose a switch to hide native collaboration tools, and launch policy does not force that native option. Replacing the model's native collaboration surface remains a separate product decision. Persistent Decodex work records and native subagent execution keep their current owners.

See [Runtime architecture](../architecture/runtime-architecture.md#context-defaults), [Agent coordination](../architecture/chief-coordination.md) and [Acceptance boundaries](../testing/upstream-acceptance-boundaries.md).

## Adoption and evidence

The managed [HumanCommand checkpoint](https://github.com/acg-box/decodex/issues/2585) is outside product scope. Leave that capability unadvertised. Keep ordinary approval requests, native denials and required runtime checks in effect.

Inspect official upstream source and the schema generated by the installed binary before adding an adapter. Separate upstream capability, local implementation, automated checks and installed-app acceptance. A retained DTO or database receipt alone does not establish an active UI or writer.

The previous numbered optional-feature table was a dated review, not permanent permission to preserve every feature. Its original decisions remain in Git history. Keep this page focused on current boundaries and use focused integration pages for behavior.

See [Tools and integrations](../integrations/tools-plugins-and-apps.md), [Agent coordination](../architecture/chief-coordination.md), [Subscription voice](../integrations/subscription-voice.md) and [Acceptance boundaries](../testing/upstream-acceptance-boundaries.md).
