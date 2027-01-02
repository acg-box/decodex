---
type: Reference
title: "OpenWiki quickstart"
description: "Task entrypoints for current native conversations, account routing, product scope and evidence."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T09:15:23.206Z
sources:
  - id: openwiki-source-8037e2358a2c4f9b2c722a11
    resource: repo://AGENTS.md
  - id: openwiki-source-d700ef551f46158044378d8f
    resource: repo://apps/decodex-cli/src/lib.rs
  - id: openwiki-source-1c26d6a6c6ca0bf8e6f81960
    resource: repo://apps/decodex-client/examples/workspace.rs
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-44aa55887b54590ecc5f8adc
    resource: repo://apps/decodex-client/src/composer/attachments.rs
  - id: openwiki-source-7569f1e88ffea82b376e4fbf
    resource: repo://apps/decodex-client/src/composer/welcome.rs
  - id: openwiki-source-6cd357ac4689faa2d8166501
    resource: repo://apps/decodex-client/src/islands/status.rs
  - id: openwiki-source-82eabf80f5f4afad5a926220
    resource: repo://apps/decodex-client/src/main.rs
  - id: openwiki-source-11b45efed81072ca9b970974
    resource: repo://apps/decodex-client/src/menu.rs
  - id: openwiki-source-c30500a5d892c38cf45a897b
    resource: repo://apps/decodex-client/src/menu/activity.rs
  - id: openwiki-source-db677a1a49d79aa582cd4f1f
    resource: repo://apps/decodex-client/src/settings/agents.rs
  - id: openwiki-source-85be06543fe6608d138fce3b
    resource: repo://apps/decodex-client/src/settings/components.rs
  - id: openwiki-source-03e925c1a6b421e8d2cd9e27
    resource: repo://apps/decodex-client/src/settings/connections.rs
  - id: openwiki-source-1331fe651a07e4582a41e69c
    resource: repo://apps/decodex-client/src/settings/general.rs
  - id: openwiki-source-3fefe234b7f5f5178979b504
    resource: repo://apps/decodex-client/src/settings/models.rs
  - id: openwiki-source-2048a7c98ac2a88b4366b88b
    resource: repo://apps/decodex-client/src/settings/shortcuts.rs
  - id: openwiki-source-ca3614b6b603cc3c5850241e
    resource: repo://apps/decodex-client/src/sidebar.rs
  - id: openwiki-source-388832889562de53e30a3c5e
    resource: repo://apps/decodex-client/src/sidebar/search.rs
  - id: openwiki-source-a4b7524ecc57db986532a03a
    resource: repo://apps/decodex-client/src/sidebar/search/messages.rs
  - id: openwiki-source-802da11858733f8575cc8ecf
    resource: repo://apps/decodex-client/src/startup.rs
  - id: openwiki-source-35e85a1805673e76fe8570af
    resource: repo://apps/decodex-client/src/tabs.rs
  - id: openwiki-source-b76d5e856dde6839194b9f78
    resource: repo://apps/decodex-client/src/tabs/find.rs
  - id: openwiki-source-633426c21cddfc21a460d82c
    resource: repo://apps/decodex-client/src/tabs/options.rs
  - id: openwiki-source-8e87f3d266951e874ea0e094
    resource: repo://apps/decodex-client/src/timeline.rs
  - id: openwiki-source-b032e47ce96e8ebdaa9da888
    resource: repo://apps/decodex-client/src/timeline/metrics.rs
  - id: openwiki-source-6cff318b5b56d90e89d4c014
    resource: repo://apps/decodex-client/src/timeline/rich_text.rs
  - id: openwiki-source-471604eaa6ea219a765af16a
    resource: repo://apps/decodex-client/src/work.rs
  - id: openwiki-source-3e596717fd0d64836e12965d
    resource: repo://apps/decodex-client/src/work/delivery.rs
  - id: openwiki-source-7c62754dd8954a85c75c4d47
    resource: repo://apps/decodex-client/src/work/evidence.rs
  - id: openwiki-source-bda336dd60fd8a79b9eba391
    resource: repo://apps/decodex-client/src/work/feedback/methods.rs
  - id: openwiki-source-28aeae6362f62ed0a6720dbe
    resource: repo://apps/decodex-client/src/work/files.rs
  - id: openwiki-source-4901f461c0c4082c91c7cb5b
    resource: repo://apps/decodex-client/src/work/keep.rs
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
  - id: openwiki-source-49b48f654b16080350348cbe
    resource: repo://apps/decodex-client/src/work/reply.rs
  - id: openwiki-source-2887e5d94a58be35ae914b0b
    resource: repo://apps/decodex-client/src/work/saved.rs
  - id: openwiki-source-d569fad38b6d7da93f10dc87
    resource: repo://apps/decodex-client/src/workspace.rs
  - id: openwiki-source-14193a66abfb7d3230f476bf
    resource: repo://automations/portfolio.toml
  - id: openwiki-source-ac3a52e89a6632ea457c56b7
    resource: repo://automations/upstream/duty.json
  - id: openwiki-source-8b67a68a7ef89772aa8180d1
    resource: repo://automations/upstream/README.md
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-ec527a8554955e883d78f3f0
    resource: repo://packages/decodex-database/src/schema.rs
  - id: openwiki-source-244559324f893bf10a1de9e1
    resource: repo://packages/decodex-database/src/works.rs
  - id: openwiki-source-8a0bc9c1569ac197b9fecb53
    resource: repo://packages/decodex-database/src/works/feedback.rs
  - id: openwiki-source-f2176c75bacf099dc4be3702
    resource: repo://packages/decodex-database/src/works/plans.rs
  - id: openwiki-source-4a4db13475f3c1544b63c025
    resource: repo://packages/decodex-database/src/works/tests/method_checks.rs
  - id: openwiki-source-f972ffa27e4fac2eb6855b7b
    resource: repo://packages/decodex-database/src/works/tests/plans.rs
  - id: openwiki-source-a90280daff1d04ccd5025fd5
    resource: repo://packages/decodex-protocol/src/desktop_drafts.rs
  - id: openwiki-source-bcf19d10fe9512b006a1ba7a
    resource: repo://packages/decodex-protocol/src/lib.rs
  - id: openwiki-source-5bf626b6c0ea6d600f479b57
    resource: repo://packages/decodex-protocol/src/wire.rs
  - id: openwiki-source-52ba125d438b8fd5dbd05320
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_fork_tests.rs
  - id: openwiki-source-d8f30c11a71d57933e26e530
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_layerfs_tests.rs
  - id: openwiki-source-ad61c1d5ce13384754cc5c71
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_tests.rs
  - id: openwiki-source-fbc12350eba748bf2f78d224
    resource: repo://packages/decodex-runtime/src/account_service.rs
  - id: openwiki-source-a70432b2af3bceedf0a277c7
    resource: repo://packages/decodex-runtime/src/account_service/deferred_switch.rs
  - id: openwiki-source-0842c807492dcc4cacd19138
    resource: repo://packages/decodex-runtime/src/account_service/tests/plan_scope.rs
  - id: openwiki-source-b6c7e1ff59c73b0e854405e3
    resource: repo://packages/decodex-runtime/src/agent.rs
  - id: openwiki-source-29f4cda1fb00d446787d29b4
    resource: repo://packages/decodex-runtime/src/agent/grok.rs
  - id: openwiki-source-f9314012799bb1b041f5f117
    resource: repo://packages/decodex-runtime/src/agent/grok/cli.rs
  - id: openwiki-source-85392b9524316c004d35e68f
    resource: repo://packages/decodex-runtime/src/agent/tests/work_contract.rs
  - id: openwiki-source-50cd04e75e6f27447f404279
    resource: repo://packages/decodex-runtime/src/agent/work_manage.md
  - id: openwiki-source-f3a862f75e057947c429664e
    resource: repo://packages/decodex-runtime/src/agent/work.rs
  - id: openwiki-source-16b41f5a82b1013da6e75392
    resource: repo://packages/decodex-runtime/src/shared_auth_coordinator.rs
  - id: openwiki-source-3b57179b92b257bc3fff51a1
    resource: repo://scripts/macos/stage_decodex_app.sh
  - id: openwiki-source-7faaeeb00336bbb1dab06dfd
    resource: repo://scripts/vnext/prepare_work_store.py
generated: { by: "codex", at: "2027-01-02T08:42:49.159Z" }
---

# OpenWiki quickstart

Start with the [product direction](decisions/product-direction.md) and [desktop layout](architecture/desktop-workspace.md). The active macOS app is the Rust NSH client in `apps/decodex-client`. The workspace and menu bar share one process. The separate local service owns product data, credentials and Codex connections.

## Start and continue a chat

Press Command-N or choose **New chat**. Ask a question or attach a photo. For example, ask for a two-line museum label based on a picture of an object. To change one sentence, select it in the reply, choose **Quote** and type your request. You can switch chats before you send. Look for **Draft** when you return.

Press Command-K to find a title. If you remember the words in the conversation, choose **Search chat messages**. To use the discussion in a new chat, select **+** and **Reference chat…**. After delivery the recipient can read the [selected conversation](workflows/conversations-and-recovery.md#reference-another-conversation).

## Project, Agent and Work

A Project groups related work. Each Work records an outcome, requirements and evidence. An Agent can own multiple outcomes. Codex runs the conversation. Use the personal Assistant to follow the status you have shared and the decisions that need your attention.

If you need a record of the museum label for later review, see [Review and reuse Work](workflows/work-review-and-reuse.md). [Check the files under the reply](architecture/conversation-presentation.md#review-a-delivery-in-chat). Ask for changes or tell the Agent which version to keep.

For several connected goals, ask for a plan in the conversation. Review a proposal before you save it or start assignments. To see required dependencies, choose **Task map** from **Overview**. For manual setup, search for **New task…** with Command-K. **Save task** keeps the goal without assigning it.

## Memory, collaboration and usage views

Use **Settings > Components** to check the [installed Codex version](workflows/models-and-settings.md) and manage optional components. The bundled app probes the local service first and checks Codex before launching a missing service. Use **Settings > Agents** for native context preferences and **Settings > General** for the app version and update action.

Press Command-B for **Overview** or use the bell to [see pending items or turn on Quiet mode](architecture/desktop-workspace.md#decisions-and-deliveries). Select a task question. You can [save the answer or continue the task](workflows/work-review-and-reuse.md#start-with-a-goal) without losing your unsent chat draft. Clearing a reminder leaves the decision open. Inspect a waiting task to see its prerequisite. For exchanges, choose **Agent messages** from the **Overview** menu.

Use **Chat outline** to return to a question. The highlighted question identifies the reply you can reuse. **Quote reply** adds the answer to your message draft. When an eligible Agent owns the thread, choose **Save as task…** to review the answer and goal before saving. Command-K offers the same action for the selected reply.

Open the [Agents Dock](architecture/desktop-workspace.md#information-hierarchy) (Command-J) to see who is involved. Inspect a connection to read the original activity and, when available, the latest reply. Turn metrics describe a reply. The menu bar shows daily account activity.

## Open files from a reply

Inspect the target before opening a link. A Work reference can include a file path and digest. Only use the actions available for that reference.

## Side chats

The header shows the chat title. Use Option-Command-S for a temporary side chat. The source tab then reads **Main** or **Assistant**. A delegated conversation names the recipient. Open conversation settings in the header. Use **Conversation connections** to inspect the apps, plugins and MCP servers for this chat.

## Find and reconnect

Command-K opens search and commands. Command-F searches the conversation. **Search earlier activity** can extend the current page. If you lose the connection, open the bell to copy the message or retry. Before the first workspace loads, use the recovery action on the opening screen. A new provider default applies to new conversations. An existing conversation retains its configured provider.

## Side chat from an earlier message

Each completed reply keeps its copy control. Use **Ask in side chat** on an eligible reply to start from that point.

## Start by task

| Task | Read first |
| --- | --- |
| Design how people revisit decisions, check outcomes and improve methods across projects and accounts | [Product direction and feedback across iterations](decisions/product-direction.md) (redesign goals and scenarios) |
| Keep an answer, link required evidence and compare a forecast with a later outcome | [Review and reuse Work](workflows/work-review-and-reuse.md) |
| Configure the Assistant, teams, external Memory or context renewal | [Assistant lifecycle](decisions/assistant-lifecycle.md) |
| Ask Grok to review a plan, search the web or X, or continue a result | [Approve a contribution](decisions/assistant-lifecycle.md#ask-grok-for-a-contribution) and [choose a model](workflows/models-and-settings.md#grok-contributions-on-macos) |
| Change Project/Agent/Work contracts, recovery, global Guardian or canonical names | [Project, Agent and Work contract](decisions/project-agent-work.md) |
| Check the required file architecture, independent drafts and the opt-in macOS test | [LayerFS workspaces and native Codex agents](decisions/layerfs-workspaces.md) |
| Understand service, clients and storage | [Runtime architecture](architecture/runtime-architecture.md) |
| Trace native helper execution, peer Collaboration, question escalation or recovery | [Agent coordination](architecture/chief-coordination.md) |
| Reuse activity-island geometry, motion, colors or reading spacing | [Interface geometry and motion](architecture/design-language.md) |
| Change conversation layout, loading or motion | [Conversation presentation](architecture/conversation-presentation.md), [Desktop workspace](architecture/desktop-workspace.md) |
| Change input, branches, drafts, read state, export or recap | [Conversations and recovery](workflows/conversations-and-recovery.md) |
| Change model, effort, Goal, search or native launch defaults | [Models and settings](workflows/models-and-settings.md) |
| Handle an approval or provider question | [Approvals and ownership](workflows/approvals-and-native-ownership.md) |
| Maintain components or use the EGM and Archify skills | [Component setup](integrations/elephant-goldfish.md) |
| Use native skills or understand plugin and connection ownership | [Tools and integrations](integrations/tools-plugins-and-apps.md) |
| Change dictation, live voice or voice preferences | [Subscription voice](integrations/subscription-voice.md) |
| Import OAuth/PAT accounts or diagnose routing and activation | [Accounts and routing](operations/accounts-and-routing.md) |
| Switch accounts after a plan change or removal | [Account switching and confirmation](operations/accounts-and-routing.md#switch-away-from-a-downgraded-or-removed-account) |
| Diagnose storage | [Local database](operations/local-database.md) |
| Decide which upstream capabilities belong here | [Product scope](decisions/upstream-product-scope.md) |
| Review an upstream change | [Upstream maintenance](operations/codex-upstream-autopilot.md) |
| Choose checks and understand their limits | [Commands](operations/commands-and-validation.md), [acceptance boundaries](testing/upstream-acceptance-boundaries.md) |
| Improve tests without weakening contracts | [Test quality](testing/test-quality.md) |
| Choose between `AGENTS.md`, a product decision and a regression check | [Wiki maintenance](operations/wiki-maintenance.md#choose-where-a-change-belongs) |

## Investigate a specific contract

- For runtime ownership, follow [task coordination](specifications/execution-coordinator-authority.md),
  [process generations](specifications/process-generation-authority.md) and
  [provider attempts](specifications/provider-attempt-authority.md).
- For auxiliary tools, check [integration ownership](integrations/plugins-automations-and-auxiliary-tools.md),
  [Radar and Publisher](integrations/radar-publisher-contracts.md) and
  [site contracts](integrations/radar-publisher-site.md).
- For historical evidence, check [runner binding](evidence/xy-1273-account-runner-binding.md),
  [quota timestamps](evidence/xy-1357-natural-quota-timestamp.md) or
  [account callbacks](evidence/xy-1422-codex-0146-account-callback.md).
  These results apply to the recorded revisions.

## Current boundaries

- The NSH client and CLI use the local protocol. The bundle includes `decodex` for `decodex serve`.
- The app uses the [current local protocol](architecture/runtime-architecture.md), SQLite schema 66 and desktop draft format 12. Startup verifies the current layout. See [Local database operations](operations/local-database.md) for the separate offline copy check.
- All verified plans use the same account controls. OAuth and imported PAT credentials retain native identity, quota and entitlement checks. Decodex excludes organization administration. See [Accounts](operations/accounts-and-routing.md).
- The service verifies the shared sign-in before it confirms a switch. A deferred switch waits for Codex clients to exit and can be cancelled by request ID. Decodex selects accounts for new conversations separately. Same-account refresh adopts a valid non-older native winner instead of restoring a losing token.
- Unknown submission outcomes require exact receipts or native history. They do not authorize replay. Unavailable conversations keep readable history.
- Codex upstream maintenance uses the Codex app's standalone daily cron. Each occurrence starts a new chat and assigned managed worktree; completed run chats can be archived independently of the schedule. The former Decodex wake remains cancelled. Manual catch-up and resumption require explicit ownership and user authorization. Declarations do not prove registration or execution. See [upstream maintenance](operations/codex-upstream-autopilot.md) for configuration, execution evidence and the shared checkpoint. The two content schedules remain retired.

## Build and evidence

Run `cargo +stable test --locked -p decodex-client --all-targets` for the desktop. Run `scripts/macos/test_decodex_app_stage.sh` for the package. The `workspace` example prints a temporary `DECODEX_CLIENT_PROFILE` for an isolated UI check. Pass that value only to the test client. In Diagnostics, the example reports only the local protocol, version and server identity as ready. Other checks are not probed. Close the test app and stop the example with Control-C when finished. macOS packaging uses the selected Xcode installation or an explicit `DEVELOPER_DIR`. A unit test, native fixture, signed desktop check, merge and installation prove different things. Keep version-specific limits visible.

Maintain documentation through OpenWiki. Consolidate by current system behavior and reader tasks. Do not recreate a page for each retired document. Previous plans and revision-specific receipts remain in Git history. They are not a current work queue.

## Keep the guide current

When a decision changes, record its rationale on the page that owns it.
After implementation, check the behavior against the source and tests.
Use [the repository instructions](../AGENTS.md#project-knowledge) to update
affected pages through OpenWiki before delivery. Codex checks for missed
updates on Sundays.
