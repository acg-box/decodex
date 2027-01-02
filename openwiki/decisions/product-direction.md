---
type: Decision
title: "Product direction, client architecture and feedback across iterations"
description: "The Mac client, direct Codex execution, external Agent delegation over ACP, pending actions and delivery across projects and accounts."
tags: [decodex, product, assistant, work, feedback, research, forecasting, nsh, macos, architecture, acp, grok]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T07:42:06.772Z
sources:
  - id: openwiki-source-33ae8d32cc179d343274671d
    resource: repo://apps/decodex-cli/src/service.rs
  - id: openwiki-source-bb00b4ac55e7582d5a15e8a4
    resource: repo://apps/decodex-client/Cargo.toml
  - id: openwiki-source-57d10841f5fb36da579b15f7
    resource: repo://apps/decodex-client/src/attention.rs
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-87579f563b92dea38decb6e8
    resource: repo://apps/decodex-client/src/client/delivery.rs
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-6cd357ac4689faa2d8166501
    resource: repo://apps/decodex-client/src/islands/status.rs
  - id: openwiki-source-759b817b68ad8f0d1eb964b7
    resource: repo://apps/decodex-client/src/islands/status/delivery.rs
  - id: openwiki-source-82eabf80f5f4afad5a926220
    resource: repo://apps/decodex-client/src/main.rs
  - id: openwiki-source-11b45efed81072ca9b970974
    resource: repo://apps/decodex-client/src/menu.rs
  - id: openwiki-source-66b800d93c5373e8e2dd2b23
    resource: repo://apps/decodex-client/src/requests.rs
  - id: openwiki-source-a8d72a32f3efb9415d90b4ad
    resource: repo://apps/decodex-client/src/requests/history.rs
  - id: openwiki-source-4e0b0cb63b5a53af88a53255
    resource: repo://apps/decodex-client/src/sidebar/catalog/page.rs
  - id: openwiki-source-471604eaa6ea219a765af16a
    resource: repo://apps/decodex-client/src/work.rs
  - id: openwiki-source-7c62754dd8954a85c75c4d47
    resource: repo://apps/decodex-client/src/work/evidence.rs
  - id: openwiki-source-e4a47fe3dc5e0a337002a867
    resource: repo://apps/decodex-client/src/work/feedback.rs
  - id: openwiki-source-bda336dd60fd8a79b9eba391
    resource: repo://apps/decodex-client/src/work/feedback/methods.rs
  - id: openwiki-source-4901f461c0c4082c91c7cb5b
    resource: repo://apps/decodex-client/src/work/keep.rs
  - id: openwiki-source-ae59ae7b7e537998187b15ec
    resource: repo://apps/decodex-client/src/work/keep/methods.rs
  - id: openwiki-source-9ae6e89df547eb5a4aad9f27
    resource: repo://apps/decodex-client/src/work/list.rs
  - id: openwiki-source-5c6a67850ae4e9439aabbf3f
    resource: repo://apps/decodex-client/src/work/overview.rs
  - id: openwiki-source-23291ec1d6fd44bed7d670fd
    resource: repo://apps/decodex-client/src/work/overview/flow/layout.rs
  - id: openwiki-source-86484951f673922b6bf72d8a
    resource: repo://apps/decodex-client/src/work/overview/inspector.rs
  - id: openwiki-source-2707db6496b2eb13039d5a41
    resource: repo://apps/decodex-client/src/work/overview/plans.rs
  - id: openwiki-source-8a460625c5629bcdcf173026
    resource: repo://apps/decodex-client/src/work/overview/tasks.rs
  - id: openwiki-source-d3150ae619c8c781abd42785
    resource: repo://apps/decodex-client/src/work/relations/data.rs
  - id: openwiki-source-ff8a789414eb0a20a4031ce6
    resource: repo://apps/decodex-client/src/work/relations/scene.rs
  - id: openwiki-source-49b48f654b16080350348cbe
    resource: repo://apps/decodex-client/src/work/reply.rs
  - id: openwiki-source-2887e5d94a58be35ae914b0b
    resource: repo://apps/decodex-client/src/work/saved.rs
  - id: openwiki-source-d569fad38b6d7da93f10dc87
    resource: repo://apps/decodex-client/src/workspace.rs
  - id: openwiki-source-8bd4795ab2a9a60d85c8d4e2
    resource: repo://packages/decodex-codex/src/app_server_client/goals.rs
  - id: openwiki-source-1caab64b7bb5f4503343ffc3
    resource: repo://packages/decodex-codex/src/app_server_client/history_item.rs
  - id: openwiki-source-fd88af758be46f03903305e7
    resource: repo://packages/decodex-core/src/work.rs
  - id: openwiki-source-2f053c0df9d0cc6283e844f6
    resource: repo://packages/decodex-core/src/work/feedback.rs
  - id: openwiki-source-14c689e3eea99a411cf50ccb
    resource: repo://packages/decodex-database/schema.sql
  - id: openwiki-source-fb0a0503d1cd11148495c687
    resource: repo://packages/decodex-database/src/agent_schedule.rs
  - id: openwiki-source-f481660441a21bcc4441f1b8
    resource: repo://packages/decodex-database/src/assistant.rs
  - id: openwiki-source-e72e44330768767bc5464654
    resource: repo://packages/decodex-database/src/development_reset.rs
  - id: openwiki-source-ec527a8554955e883d78f3f0
    resource: repo://packages/decodex-database/src/schema.rs
  - id: openwiki-source-cce5786f75d7c9c9ff2880cc
    resource: repo://packages/decodex-database/src/works/commands.rs
  - id: openwiki-source-8a0bc9c1569ac197b9fecb53
    resource: repo://packages/decodex-database/src/works/feedback.rs
  - id: openwiki-source-ee9ace0804c8e7e465fad2cc
    resource: repo://packages/decodex-database/src/works/inputs.rs
  - id: openwiki-source-6250185bfe582198f5b591a1
    resource: repo://packages/decodex-database/src/works/methods.rs
  - id: openwiki-source-061a00e3fbb260b9270b31b9
    resource: repo://packages/decodex-database/src/works/overview.rs
  - id: openwiki-source-f2176c75bacf099dc4be3702
    resource: repo://packages/decodex-database/src/works/plans.rs
  - id: openwiki-source-2fd3dbba1e13cafa7db478c9
    resource: repo://packages/decodex-database/src/works/review.rs
  - id: openwiki-source-e62e92136873fcb7705ebcaf
    resource: repo://packages/decodex-database/src/works/tests.rs
  - id: openwiki-source-868833d5e4f79d9c4151db3a
    resource: repo://packages/decodex-database/src/works/tests/inputs/observations.rs
  - id: openwiki-source-4a4db13475f3c1544b63c025
    resource: repo://packages/decodex-database/src/works/tests/method_checks.rs
  - id: openwiki-source-f972ffa27e4fac2eb6855b7b
    resource: repo://packages/decodex-database/src/works/tests/plans.rs
  - id: openwiki-source-bdb1bc6a60130d64f5d13dfb
    resource: repo://packages/decodex-database/src/works/tests/reply.rs
  - id: openwiki-source-f161fa7b52a6580ab58da5d9
    resource: repo://packages/decodex-database/src/works/tests/review.rs
  - id: openwiki-source-2bf3ae5406cb0c51c99a0184
    resource: repo://packages/decodex-database/src/works/tests/wakes.rs
  - id: openwiki-source-c1b666f83406859faaeb3ba7
    resource: repo://packages/decodex-protocol/src/client.rs
  - id: openwiki-source-d8f30c11a71d57933e26e530
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_layerfs_tests.rs
  - id: openwiki-source-b6c7e1ff59c73b0e854405e3
    resource: repo://packages/decodex-runtime/src/agent.rs
  - id: openwiki-source-1980c27cade944e9e6241eea
    resource: repo://packages/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-29f4cda1fb00d446787d29b4
    resource: repo://packages/decodex-runtime/src/agent/grok.rs
  - id: openwiki-source-bdfe890816e2b13b8abd9ba5
    resource: repo://packages/decodex-runtime/src/agent/grok/acp.rs
  - id: openwiki-source-1c3e78f5cdba8ad344e3d4da
    resource: repo://packages/decodex-runtime/src/agent/managed_tools.rs
  - id: openwiki-source-251e2de628f20c70aed37527
    resource: repo://packages/decodex-runtime/src/agent/tests/native_goal_recovery.rs
  - id: openwiki-source-2a9efc00b165e6981859454e
    resource: repo://packages/decodex-runtime/src/agent/tests/native_grok.rs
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
  - id: openwiki-source-19ebe537abb8a57fe49cf7f7
    resource: repo://packages/decodex-runtime/src/application.rs
  - id: openwiki-source-973364d9a37fc84f231cc623
    resource: repo://packages/decodex-runtime/src/auth_projection.rs
  - id: openwiki-source-39676d026258c7d0caa17795
    resource: repo://packages/decodex-runtime/src/native_board.rs
  - id: openwiki-source-fb40cb974208d69dfb1297e1
    resource: repo://packages/decodex-runtime/src/work_portfolio.rs
  - id: openwiki-source-7faaeeb00336bbb1dab06dfd
    resource: repo://scripts/vnext/prepare_work_store.py
generated: { by: "codex", at: "2027-01-02T07:42:06.772Z" }
---

# Product direction, client architecture and feedback across iterations

Decodex should help people manage ongoing work across projects and accounts. A person who returns after months away should be able to answer three questions. What changed? What needs my decision? What can continue with the evidence we already have?

The ownership and workflow sections describe the current implementation. Use the acceptance scenarios to evaluate further changes. See the [Work contract](project-agent-work.md), [Assistant lifecycle](assistant-lifecycle.md) and [native integration scope](upstream-product-scope.md).

## Client architecture and macOS cutover

**Decision.** Use one Rust client built with [Longbridge Native Shell](https://nsh.dev/docs/rust/) (NSH). Use its AppKit backend directly. This gives us one component model for conversation lists, selectable text and streaming Markdown. Keep the platform code needed for window behavior, sound, accessibility and system materials. Keep one rendering path. Do not add a compatibility renderer, a JavaScript runtime or a separate SwiftUI implementation. The active executable is `decodex-client`. It uses the Rust NSH crates and the macOS backend. See [Desktop workspace](../architecture/desktop-workspace.md) for layout ownership. The toolkit choice does not certify visual parity.

Only macOS is in scope for this cutover. Windows, iOS, iPadOS and other clients are future plans. Keep device-specific interaction separate from the service. The current service accepts local clients of the same OS user. A remote profile cannot open a session. Future device access needs its own pairing and authorization design.

| Owner | Responsibility |
| --- | --- |
| NSH client | Render the desktop, menu bar, conversation and Work views. Preserve selection, drafts, input composition, scroll position and animation continuity. Send typed requests and consume live revisions and saved history. |
| Local Rust service | Own account selection, credentials, access decisions, schedules, Work and external action receipts. Use one authorized query for each view and Assistant tool. Apply access rules before sorting, paging, counting or generating a summary. |
| [LayerFS](layerfs-workspaces.md) | Pin selected file inputs and deliveries on separate branches. The service checks a recorded Commit at acceptance. Use independent mounted drafts for alternative file versions. Keep ordinary chats and shared helpers in their current folders. |
| Codex adapter | Check the installed runtime and use supported app-server operations. Keep native thread, turn and item identities. Reconcile uncertain sends before retrying them. |
| Codex | Own ordinary conversations, language, context, execution, approvals, temporary helpers and supported messaging. Add coordination context only for an active assignment or an explicit Assistant responsibility. |

The client and the CLI use the same service. Keep one execution path for direct chat and managed work. Store outcomes and their dependencies independently of the thread tree. A completed turn alone cannot release an input that needs a decision. Retire superseded UI, dependencies, build patches and unused dispatch paths when their responsibilities have moved. Keep working integrations and their regression checks.

### Direct Codex execution and external Agents

**Decision.** Keep the [Assistant identity](assistant-lifecycle.md#status-and-purpose) in Decodex. Connect to Codex App Server directly. Codex owns its threads, turns, approvals, Goals and Subagents. The client distinguishes an account usage limit from a Goal budget limit. The [Codex ACP adapter](https://github.com/agentclientprotocol/codex-acp/blob/558cc0e297894c536bd3fac80122b25a6bcb5d6e/src/ThreadGoalSnapshot.ts#L8-L60) maps both limits to one status and restricts Goal updates to an extension. Routing Codex through that adapter would lose information that determines when work can continue.

**Responsibility and execution.** One [Agent](project-agent-work.md#canonical-vocabulary) can have a continuing responsibility. The personal Assistant and a Project Lead are roles. A Codex Subagent handles a bounded contribution. A provider session has no Decodex role, team membership or authority. Do not add a broker Agent or an extra model turn to choose a provider.

Keep everyday questions, project coordination and synthesis in the current Codex conversation. The Assistant can request a specific contribution from Grok Build. The user can ask for an independent assessment, research with sources, a public X search or a follow-up to an earlier contribution. Use a separate session for a fresh opinion. Use the saved session only for an authorized continuation in the same conversation. Keep the user's ability to ask another question while a contribution runs.

**Model choices.** The composer controls the current Codex conversation. Use the Codex catalog and its effort and speed options. In Settings, group sign-in and quota by account, model choices by execution environment, and continuing responsibilities by Agent. Use the provider's [ACP session options](https://agentclientprotocol.com/protocol/v1/session-config-options) when available. Keep the provider default unless the user selects a supported override. Check the actual selection before a prompt. Changing one provider must not change the other. Avoid separate dashboards and persistent controls for each provider.

**External delegation.** The current macOS integration supports an [approved X search](assistant-lifecycle.md#ask-grok-to-search-public-x-posts) through [Grok Build](https://docs.grok.com/build/cli/headless-scripting). The preceding analysis, research, continuation and model selection requirements are the target design. Qualify each against the signed CLI before enabling it.

1. Keep the request in the original chat. For an authorized external review, use the existing Assistant MCP boundary. Bind the recipient, allowed material and expected result to that request. Do not forward the full chat, project, credentials, private memory or other tool connections.
2. Start the provider session on demand. Negotiate the protocol and capabilities. The provider owns sign-in, billing, tools, session history and cancellation. Keep provider sessions separate from native Codex child threads. Never switch accounts, providers or billing methods to recover from failure.
3. Decodex owns scope, delivery and follow-up. Associate the provider session and result with the originating request. Reuse the Inbox and its recovery rules. Reconcile an uncertain send before retry. Return evidence once to the authorized conversation. Let the owner assess it against the current request. A late reply cannot resume a paused Goal or authorize another action.

**Acceptance check.** Ask Grok to check a museum reopening on X while the Assistant answers an unrelated question in the same conversation. Check the subscription and usage before and after the run. Require a native search event and a verifiable post. Restart the Agent and recover the same exchange without resending the request. Check cancellation, isolation from unrelated projects and delivery after reconnect. Keep an unsupported capability unavailable. A successful handshake alone proves only the connection.

For a separate check, ask for a critique of a public event plan. Change one time in a follow-up. Check that the same Grok session retains the original constraints. A new independent request must not inherit them. Verify that selecting another Grok model leaves Codex unchanged, that refusal sends no prompt and that a failed account or model check cannot select a different billing route.

### Account preservation

Keep SQLite. Separate the account lifecycle from resettable workspace state in the same store. The current credential records depend on account identities and credential write operations. A single shared Codex sign-in represents only one account. Preserve every account, credential, refresh association, selection policy and the current sign-in. Keep credentials in the service. A quota change does not grant access to another project's content.

The development cutover can discard old Decodex conversations, Work, drafts, execution state and caches. It requires no general historical reader. Never clear the whole database to achieve this. Leave project files and unrelated native sessions intact. Verify the account set and usable sign-ins after restart before retiring the source store. If verification fails, retain the original and report the failed check. Use synthetic credentials for destructive tests.

The development reset checks for active turns in a transaction. It retains account records, command receipts, account policy, settings and project registrations. Installing or testing the desktop does not require this reset.

For a schema 65 development database, follow the [offline database procedure](../operations/local-database.md#installation-and-upgrade) to prepare a verified schema 66 copy. Keep the original file until you verify the new installation.

### Release criteria for macOS

Use the last desktop before the port as the visual reference. Match [interface geometry and motion](../architecture/design-language.md) in light and dark appearances at the same bounds, display scale and content. Use native Liquid Glass on supported systems. Check the material against moving content, its mask, tint, corners, vibrancy, window focus and hit testing. Preserve the existing fallback and system accessibility settings.

Compare frames during sidebar, panel, activity island, composer and step transitions. Reverse each transition before it settles. Check hover dwell, keyboard focus, reduced motion, scrolling during output, selectable error text and live-to-history handoff. Verify a long conversation, a user decision, a multi-step tool run, the menu bar and account switching. A successful build or a still image alone cannot establish parity.

## What to build on

### Use the smallest scope that can deliver the result

**Architecture decision.** A conversation can finish a complex job. Its length, number of steps and use of helpers do not justify a second task. Introduce a persistent commitment only when something must survive that execution, such as an independent handoff, a future condition, a dependency on an accepted result or a review against changed requirements. Keep one reference to the original instruction and the authority to continue it. The user can return through any authorized chat.

| User intent | Owner and lifetime |
| --- | --- |
| Ask a question or request a report | Send the original input to Codex. Let the thread own its plan, Goal, budget, pause, helpers and approvals. Avoid a classifier turn, a default manager, local step dispatch and plugin-specific operating instructions. |
| Keep a useful answer | [Save reply](../workflows/work-review-and-reuse.md#keep-a-response) keeps a local source reference in the original account, project and conversation. Saving creates no task or model turn. A quote stays in the draft until the user sends it. |
| Continue after a future event or across conversations | Decodex records the trigger, permission, recipient and delivery receipt. Reuse the existing conversation when possible. A timer needs a schedule, not a graph. Keep independent agents only for distinct authority, context or continuing duties. |
| Deliver one result to another job | Bind the required input to the actual result and current request. An old reply cannot satisfy a changed requirement. Keep delivery, acceptance and later observations distinct. Use [LayerFS](layerfs-workspaces.md) for managed file revisions. |
| Return after an interruption | Show only decisions and useful results first. Derive the activity view from native execution and the dependency view from real handoffs. Do not ask users to maintain a second plan. |

Keep account routing, grants, deduplication and evidence for uncertain outcomes local. A pause on a continuing commitment protects future sends. Use Codex to control a live Goal. A notification, a saved reference and a completed turn each have different effects. Independent review skills remain optional.

**Acceptance check.** Ask for a comparison of two museums, retain the answer, then ask to revisit it when the opening hours change. The first two actions require no local assignment. One authorized update can reuse the evidence. After restart, an unchanged source must not cause another send. If a user corrects the date, keep the original comparison and use the correction only within its scope. Confirm that saving, reading and dismissing do not consume another turn.

### Current persistence

- Each Work has a stable identity, one accountable Agent and a current set of requirements. A Result identifies its source and the requirements it used. Completion requires the owner's assessment. The owner can reuse an older Result for the same Work after checking it against the current requirements.
- The service reads the Work list on demand. It checks visibility before it ranks outcomes. It applies the project and status filters and checks search matches before the page limit. Only a local user can search the visible task previews. Open one Work to read its evidence. This keeps the ordinary chat snapshot small and makes later decisions searchable.
- The local user can initialize the Assistant, change settings, schedule duties and maintain Work records without a running model. Dispatch and native evidence checks require the Agent host. A pause prevents new assignments and completion. Resuming leaves a separate blocker intact.
- The personal Assistant can read a limited Work overview under its own access. A team role alone cannot expose a colleague's private history. When it renews its context, it receives the current mandate, teams and scheduled duties. The original decisions retain their authority.
- Decodex reads local Codex Board posts for the relevant conversation tree. Codex owns the posts. A discussion can inform a decision. It cannot by itself complete Work or authorize an action.

## Where to find the next action

**Start in chat.** Describe the result in an ordinary chat or to the Assistant. The user should not have to select a work mode, choose an owner or enter the same request twice. Use a task when an outcome needs a handoff, a dependency, later follow-up or acceptance. Keep explicit task setup available on demand. Before a separate execution, show who will receive the request and what will start. Reading a task or saving an answer alone must not start a model turn.

**Return to a result.** Put the question that needs an answer or the delivered result first. Keep limitations with the result. Distinguish an unsaved suggestion from a recorded observation and keep both separate from the original assessment. Show the original request, source identifiers and administrative controls on demand. Repeated forms and activity records make it hard to see what changed. A person should be able to resume the same conversation from the result.

Use the [Mac workspace](../architecture/desktop-workspace.md#information-hierarchy) to answer three different questions.

- **What needs me?** Open **Notifications** or press Command-B for **Overview**. Select a question to answer it in the composer when it is available. Keep the unsent chat draft. For plans, changes and deliveries, open the relevant review. Use **View** → **All tasks** to see the full list. Keep administrative actions in the task menu.
- **Who is involved?** Open the **Agents** Dock (Command-J) to see the animated Agents and their relationships. Inspect an Agent or return to its conversation. Saving Work does not change this shortcut.
- **What depends on this?** Choose **Task map** from the **Overview** menu or **Map** from the task list title menu. The map shows required dependencies even when one Agent owns the entire chain. References stay in the details.

The right sidebar and the task map read a scoped page on demand. The Dock uses the existing conversation relationships. Opening any of these views needs no model call.

**Decide where to focus.** Give the user one personal Assistant for an overview of authorized work. Distinguish decisions that need the user from waits for other people or data. Identify the account and project before the user acts. Preserve each account's access rules, including for summaries. Let the user open a direct chat without involving the Assistant.

**Follow the work.** Show which outcome needs which Result or decision. Explain what is waiting and what can proceed in parallel. This view must work with one Agent. Keep the Agent tree for inspecting who did what. An existing Agent can serve as Project Lead when coordination helps. Avoid a permanent role for every step.

**Review before assignment.** Ask for a plan in the conversation. Choose **Review plan** to check the scope, owners and dependencies. The proposal creates no assignments. **Save only** keeps it available for later review. **Start plan** sends eligible assignments and leaves blocked outcomes waiting. Assignment does not imply execution.

**Keep execution native.** Use Codex for ordinary conversations, context, permissions, recovery, temporary Subagents and supported messaging or Board tools. Use Decodex for durable Work, access to shared evidence, dependencies and user decisions. Keep simple conversations lightweight. The user need not create a project, draw a graph or select a team to ask a question.

## Protect the user's attention

**Decision.** A person can leave several jobs running and return to one short list of actions. Optimize for correct decisions and accepted results per interruption. When one answer can unblock the task, let the user answer and continue it from the current chat. This keeps the user from having to find the task again and repeat the instruction. Show the recipient and quota use before the user commits. Confirm the queue entry separately from the result. A direct chat still goes straight to Codex. Keep the personal Assistant available across subjects and authorized projects. Do not require a single permanent thread, a coordinator turn for every request or an Agent for each step.

The [Mac sidebar and bell](../architecture/desktop-workspace.md#decisions-and-deliveries) share the same sources. The Agent Inbox records scheduled work. Codex owns its requests and responses. Work records decisions, input checks and assessments. A person can clear a reminder now and still find the action later.

| What happened | Where it belongs | What the user can do |
| --- | --- | --- |
| A permission request or a blocking question stops work | Put the action first in Work and in the relevant conversation overview. Keep essential approvals reachable even in quiet mode. | Open the originating conversation and use its existing request control. |
| An Agent asks a nonblocking question, a plan awaits review, an input changes or a review becomes due | Show the decision and the affected conversation or goal. Group repeated reports for the same action. | Inspect the original evidence and answer, review or defer in the owning view. |
| A Work has an accepted outcome | Make the delivery available for inspection without requiring acknowledgement to continue. | Open the result and check its evidence and limits. |
| An Agent starts, waits, retries or reports routine progress | Keep the detail in activity, the conversation or the Dock. | Inspect it on demand. No decision is implied. |

**Ownership.** Use Codex for turn execution, compaction, approvals, user input, collaboration and resolution. Preserve the original instruction and its scope when a decision must outlive a thread. Use Work requirements, input checks, result references and user decisions for durable obligations. A completed turn or a worker report alone cannot mark Work complete. Validate the artifact against current requirements before accepting it. Reopen the source when a claim needs evidence.

**Delivery.** Derive the list from current authorized records. Apply access and scope before grouping or counting. Keep feedback next to the conversation that caused it. Route account and workspace issues to the bell so switching chats does not make an unrelated conversation look broken. Show a local recovery action when the issue blocks an attempted send. Give the local user a cross-project view in the Assistant and Work. A display scope grants no additional Agent access. Use the same action identity and destination in the sidebar and bell. Only one reminder should survive repeated delivery. Dismissal affects the reminder alone. A replacement request has its own identity. Remove resolved actions everywhere, including after reconnect. Do not replay history as new arrivals. Recheck the source before acting.

**Interruptions.** Apply the policy in code. Hold routine notice changes while the user writes. Combine them when the user pauses and discard any that became obsolete. Quiet mode suppresses optional notices. Keep the list available on demand. Do not steal focus, open the sidebar, send a message or call a model simply to refresh the list. On this Mac, existing domain records are the recoverable queue. Keep only the local presentation receipts needed to prevent repeats. Future external channels require separate authorization and delivery receipts.

**Acceptance.** Run a direct chat alongside a multi-project workload. Repeat a request, interrupt typing with a completion, switch projects, reconnect and restart. Confirm that a pending decision survives dismissal, that the actual answer removes it, and that a new request can appear. Use the [local check](../operations/commands-and-validation.md#check-decisions-and-notifications). Count unnecessary switches, repeat prompts and missed decisions alongside correct deliveries. Include research and personal planning cases. Do not trade a missed approval or an unchecked result for fewer interruptions.

The [MiniMax report, sections 4.1–4.4](https://arxiv.org/pdf/2612.13801#page=22) provides design evidence for separating coordination from execution. Its attention estimates use simulated activity. Validate the benefit with actual Decodex use.

## Decide when to wake, accept and reuse

**Decision.** Keep three decisions separate. A timer can make a check due. A verified source can support a delivery. A later observation can improve another task. None of these events grants authority for the next action. Keep the normal Codex chat path unchanged.

1. **Before a background turn**, let a person request updates only when evidence for a specific Work changes. Compare local records before sending an input. Establish the baseline when the user schedules the check. Keep it across restarts and combine changes while a check waits. Respect a pause or cancellation. A reminder at a promised time and a check of an external source must still run. A quiet local database says nothing about a new filing on an external website.
2. **Before delivery**, compare the actual evidence with the current goal, criteria and answers. Let the service check the exact native item or file, its version and any observable failures. Give the owner the evidence to assess coverage and limitations. An intact file can contain the wrong report. Return an incomplete result for repair in the existing assignment. Use native Codex collaboration for an independent review when the risk warrants it. Keep the user's direct acceptance path. Do not start a second review session for every result.
3. **Before the next case**, offer relevant feedback at the point of use. Carry the source, applicable scope and criterion with a retained change. Apply a narrower decision to future suggestions and withdraw a retired method. Give the user a chance to edit or discard a proposed goal before saving it. Preserve the original result and review. A local finding does not change global memory, authorize dispatch or share a private history.

Check this sequence with an attendance forecast. Unchanged evidence must cost no background turn. Several new counts can prompt one check. A report that omits the relevant period needs repair. If a later count shows a bias, let the user try the corrected method on a new event and compare both predictions against a fresh observation. Count unnecessary turns, incorrect acceptances and repeated errors, as well as missed updates.

**Native boundary.** The [Bunny diagram](https://x.com/Shijie_MiniMax/status/2136271293553197533) separates event admission from reporting. In Decodex the existing Inbox, Work and local receipts own those decisions. The [pinned Codex protocol](https://github.com/openai/codex/blob/1c48bf80c58773e3fd012667fa450b66cd5092c0/codex-rs/app-server-protocol/src/protocol/common.rs) and the upstream revision checked for this decision (`f8cc658d4616a071489aa0d2d67a04b57cb20412`) both provide native turns, history and review. The installed development component exposes `thread/items/read` in its experimental schema. Use the existing qualified client. A native review is a turn. The application must still decide whether the selected Work can close.

For the operating rules, see [recurring checks](assistant-lifecycle.md#continuing-duties-and-background-behavior), [delivery acceptance](project-agent-work.md#current-implementation-and-persistence) and [applying a method to another case](../workflows/work-review-and-reuse.md#test-a-change-on-a-new-case).

## Revisit a decision when evidence changes

Use [Review and reuse Work](../workflows/work-review-and-reuse.md) for forecasts, recurring tasks and decisions that can change. The user can keep a completed native answer, plan a dated review and classify a later report as a preference, correction or observed outcome. The date makes a review due. It does not launch a model or perform an external action.

1. **Preserve the starting point.** Keep the goal, success criteria, dated sources, assumptions and uncertainty with the original Result. Record what could change the conclusion and which observation, event or date would make a check useful. A suggested check requires user authority before the Assistant schedules it.
2. **Separate delivery from later effects.** A report can meet its delivery criteria today while a prediction remains unverified. Compare later observations with the original criteria. Distinguish a user preference, a factual correction and an observed outcome. If the evidence is missing or incomparable, leave the effect unknown.
3. **Show the impact.** Keep the original judgment visible. A correction or missed comparison makes direct consumers check the affected required Result again. A reference stays informative. Other outcomes and accepted deliveries stay intact. A review alone cannot reopen completed Work, change a goal or repeat an external action.

## Check whether a better method transfers

Open the feedback on a delivery and use **Test a change…** to compare two methods. Name a fresh case, specify what the test covers, and record both predictions or procedures against the same criterion. Keep the failure that prompted the change with the original delivery.

When the evidence is available, record the comparison. Leave the decision open if the evidence is missing or incomparable. Otherwise keep, limit or retire the change, or defer the decision. **Try another case** carries the criterion and applicable scope forward. Enter both predictions again. No decision edits Agent instructions or grants access to another project.

## Acceptance scenarios for the redesign

These examples use fictional data.

| Scenario | What a returning user should see | How to test the next iteration |
| --- | --- | --- |
| Research | Nine articles trace to one survey. Keep the survey and flag the claim of independent confirmation. Identify conclusions that rely on it. | Group a new set of citations by original data source. Compare the old and new counts with an independent audit. |
| Investment research | A delivered report projected at least 20% growth in subscription revenue. A comparable filing reports 12%. If only total revenue is available, the forecast remains unverified. | Record both forecasts before the next filing. Compare errors on the same metric and period. Keep the original forecast even if the method changes. |
| Event planning | Attendance rises from 60 to 80. Check venue capacity and catering before approving the revised budget. Keep unaffected work and existing booking receipts. | Confirm that the changed inputs reach both estimates. Verify that the review produces no duplicate booking. |
| Software | Users open fewer approval details, but selection accuracy is unknown. Keep the original success criterion of selecting the right request. | Compare both versions on fresh cases with similar names. Measure correct choices as well as detail views. |

**Handoff check.** Start a fresh authorized conversation without the prior transcript. It should recover the original decision, cite its evidence, explain the new observation and identify the next useful check. If a source is unavailable, it should say what remains unknown. Repeat with an account that lacks access and check that no restricted content appears.
