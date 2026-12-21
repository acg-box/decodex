---
type: Reference
title: "OpenWiki quickstart"
description: "Task entrypoints for current native conversations, account routing, product scope and evidence."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.10.1
    at: 2026-12-21T16:04:59.505Z
sources:
  - id: openwiki-source-d700ef551f46158044378d8f
    resource: repo://apps/decodex-cli/src/lib.rs
  - id: openwiki-source-1c26d6a6c6ca0bf8e6f81960
    resource: repo://apps/decodex-client/examples/workspace.rs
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
  - id: openwiki-source-ca3614b6b603cc3c5850241e
    resource: repo://apps/decodex-client/src/sidebar.rs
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
  - id: openwiki-source-471604eaa6ea219a765af16a
    resource: repo://apps/decodex-client/src/work.rs
  - id: openwiki-source-2c3d8796cca8357bf6d0be34
    resource: repo://apps/decodex-client/src/work/exchanges.rs
  - id: openwiki-source-28aeae6362f62ed0a6720dbe
    resource: repo://apps/decodex-client/src/work/files.rs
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
  - id: openwiki-source-caeefdea0805519b59a469aa
    resource: repo://crates/decodex-protocol/src/desktop_drafts.rs
  - id: openwiki-source-cc0439b23243c3697ba49199
    resource: repo://crates/decodex-protocol/src/lib.rs
  - id: openwiki-source-268229e2b9f21dae93c32513
    resource: repo://crates/decodex-protocol/src/wire.rs
  - id: openwiki-source-4a57fba4bea69171318c6323
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_fork_tests.rs
  - id: openwiki-source-b2869e6da778a74cb6afc667
    resource: repo://crates/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-f4724776aade804ebf838e2e
    resource: repo://crates/decodex-runtime/src/account_service.rs
  - id: openwiki-source-6834db450bf046fc2280bad7
    resource: repo://crates/decodex-runtime/src/account_service/deferred_switch.rs
  - id: openwiki-source-ff8abff5a675874c627f1969
    resource: repo://crates/decodex-runtime/src/account_service/tests/plan_scope.rs
  - id: openwiki-source-a67672a943dfe221574b2501
    resource: repo://crates/decodex-runtime/src/shared_auth_coordinator.rs
  - id: openwiki-source-dc8958560b1230967470835f
    resource: repo://database/src/schema.rs
  - id: openwiki-source-c0eb738b42368debe7ef7545
    resource: repo://database/src/works/commands.rs
  - id: openwiki-source-3b57179b92b257bc3fff51a1
    resource: repo://scripts/macos/stage_decodex_app.sh
generated: { by: "codex", at: "2026-12-21T16:04:59.505Z" }
---

# OpenWiki quickstart

Start with the [product direction](decisions/product-direction.md) and [desktop layout](architecture/desktop-workspace.md). The active macOS app is the Rust NSH client in `apps/decodex-client`. The workspace and menu bar share one process. The separate local service owns product data, credentials and Codex connections. Older pages that name GPUI describe the previous client. Check the current code before using those paths or relying on a specific control.

## Project, Agent and Work

A Project groups related work. A persistent Agent can own Work with its own requirements and Results. Native Codex executes the conversation. Use the personal Assistant to coordinate across work that needs your attention. Use the directory to select a project or an independent chat.

## Memory, collaboration and usage views

Use **Settings > Components** for managed components. The bundled app probes the local service first and checks Codex before launching a missing service. Use **Settings > Agents** for native context preferences and **Settings > General** for the app version and update action.

Toggle the Dock with Command-J to inspect dependencies. Command-B shows Collaboration, including requests and exchanges. Open the owning conversation to reply. Use turn metrics to inspect a reply. Account activity in the menu bar has a different scope.

## Open files from a reply

Inspect the target before opening a link. A Work reference can include a file path and digest. Only use the actions available for that reference.

## Side chats

The source tab is **Main** or **Assistant**. Use Option-Command-S for a temporary side chat. Open conversation settings in the header. Use **Conversation connections** to inspect the apps, plugins and MCP servers for this chat.

## Find and reconnect

Command-K opens search and commands. Command-F searches the conversation. **Search earlier activity** can extend the current page. On a connection error, read the selectable message before retrying. A new provider default applies to new conversations. An existing conversation retains its configured provider.

## Side chat from an earlier message

Each completed reply keeps its copy control. Use **Ask in side chat** on an eligible reply to start from that point.

## Start by task

| Task | Read first |
| --- | --- |
| Design how people revisit decisions, check outcomes and improve methods across projects and accounts | [Product direction and feedback across iterations](decisions/product-direction.md) (redesign goals and scenarios) |
| Configure the Assistant, teams, external Memory or context renewal | [Assistant lifecycle](decisions/assistant-lifecycle.md) |
| Change Project/Agent/Work contracts, recovery, global Guardian or canonical names | [Project, Agent and Work contract](decisions/project-agent-work.md) |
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

## Current boundaries

- The NSH client and CLI use the local protocol. The bundle includes `decodex` for `decodex serve`.
- The current local formats are protocol 4.32, SQLite schema 62 and desktop draft format 12. New stores start with the current schema. Operators convert retained data outside the application.
- All verified plans use the same account controls. OAuth and imported PAT credentials retain native identity, quota and entitlement checks. Decodex excludes organization administration. See [Accounts](operations/accounts-and-routing.md).
- The service verifies the shared sign-in before it confirms a switch. A deferred switch waits for Codex clients to exit and can be cancelled by request ID. Decodex selects accounts for new conversations separately. Same-account refresh adopts a valid non-older native winner instead of restoring a losing token.
- Unknown submission outcomes require exact receipts or native history. They do not authorize replay. Unavailable conversations keep readable history.
- Codex upstream maintenance uses the Codex app's standalone daily cron. Each occurrence starts a new chat and assigned managed worktree; completed run chats can be archived independently of the schedule. The former Decodex wake remains cancelled. Manual catch-up and resumption require explicit ownership and user authorization. Declarations do not prove registration or execution. See [upstream maintenance](operations/codex-upstream-autopilot.md) for configuration, execution evidence and the shared checkpoint. The two content schedules remain retired.

## Build and evidence

Run `cargo +stable test --locked -p decodex-client --all-targets` for the desktop. Run `scripts/macos/test_decodex_app_stage.sh` for the package. The `workspace` example prints a temporary `DECODEX_CLIENT_PROFILE` for an isolated UI check. Pass that value only to the test client. In Diagnostics, the example reports only the local protocol, version and server identity as ready. Other checks are not probed. Close the test app and stop the example with Control-C when finished. macOS packaging uses the selected Xcode installation or an explicit `DEVELOPER_DIR`. A unit test, native fixture, signed desktop check, merge and installation prove different things. Keep version-specific limits visible.

Maintain documentation through OpenWiki. Consolidate by current system behavior and reader tasks. Do not recreate a page for each retired document. Previous plans and revision-specific receipts remain in Git history. They are not a current work queue.
