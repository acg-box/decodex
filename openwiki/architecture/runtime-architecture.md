---
type: Reference
title: "Runtime architecture"
description: "Service ownership, fixed Codex components, shared acquisition and app updates."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-26T20:23:01.496Z
sources:
  - id: openwiki-source-d700ef551f46158044378d8f
    resource: repo://apps/decodex-cli/src/lib.rs
  - id: openwiki-source-57d10841f5fb36da579b15f7
    resource: repo://apps/decodex-client/src/attention.rs
  - id: openwiki-source-7569f1e88ffea82b376e4fbf
    resource: repo://apps/decodex-client/src/composer/welcome.rs
  - id: openwiki-source-6cd357ac4689faa2d8166501
    resource: repo://apps/decodex-client/src/islands/status.rs
  - id: openwiki-source-759b817b68ad8f0d1eb964b7
    resource: repo://apps/decodex-client/src/islands/status/delivery.rs
  - id: openwiki-source-82eabf80f5f4afad5a926220
    resource: repo://apps/decodex-client/src/main.rs
  - id: openwiki-source-c30500a5d892c38cf45a897b
    resource: repo://apps/decodex-client/src/menu/activity.rs
  - id: openwiki-source-db677a1a49d79aa582cd4f1f
    resource: repo://apps/decodex-client/src/settings/agents.rs
  - id: openwiki-source-85be06543fe6608d138fce3b
    resource: repo://apps/decodex-client/src/settings/components.rs
  - id: openwiki-source-5943824c572191e1173db2d0
    resource: repo://apps/decodex-client/src/settings/diagnostics.rs
  - id: openwiki-source-1331fe651a07e4582a41e69c
    resource: repo://apps/decodex-client/src/settings/general.rs
  - id: openwiki-source-f1814041f71d2891eea4256e
    resource: repo://apps/decodex-client/src/settings/memory.rs
  - id: openwiki-source-d37bbd710dfcf123ed91af8d
    resource: repo://apps/decodex-client/src/settings/recaps.rs
  - id: openwiki-source-802da11858733f8575cc8ecf
    resource: repo://apps/decodex-client/src/startup.rs
  - id: openwiki-source-b032e47ce96e8ebdaa9da888
    resource: repo://apps/decodex-client/src/timeline/metrics.rs
  - id: openwiki-source-5c6a67850ae4e9439aabbf3f
    resource: repo://apps/decodex-client/src/work/overview.rs
  - id: openwiki-source-2707db6496b2eb13039d5a41
    resource: repo://apps/decodex-client/src/work/overview/plans.rs
  - id: openwiki-source-8a460625c5629bcdcf173026
    resource: repo://apps/decodex-client/src/work/overview/tasks.rs
  - id: openwiki-source-7dcbb082d2502f1ec4386c39
    resource: repo://automations/upstream/prompts/maintainer.md
  - id: openwiki-source-8b67a68a7ef89772aa8180d1
    resource: repo://automations/upstream/README.md
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-b1948e1beb6e361503aa2db1
    resource: repo://crates/decodex-codex/src/app_server_client.rs
  - id: openwiki-source-d0b9aaf952250307abc4342e
    resource: repo://crates/decodex-codex/src/app_server_client/archive.rs
  - id: openwiki-source-2b08587e9b26e203156110c8
    resource: repo://crates/decodex-codex/src/app_server_client/context_preferences.rs
  - id: openwiki-source-94c4593cb5944bf1f2ecf050
    resource: repo://crates/decodex-codex/src/app_server_client/dispatch_refusal.rs
  - id: openwiki-source-ecdf4586908bb6226955607a
    resource: repo://crates/decodex-codex/src/app_server_client/history_item.rs
  - id: openwiki-source-287986f96665747974c1de26
    resource: repo://crates/decodex-codex/src/app_server_client/history.rs
  - id: openwiki-source-05eed4188305f36a07538b31
    resource: repo://crates/decodex-codex/src/app_server_client/provider_recovery.rs
  - id: openwiki-source-f13eb50e9ef32ef30a001558
    resource: repo://crates/decodex-codex/src/app_server_client/server_requests.rs
  - id: openwiki-source-70cef05a60580eb56e0ed4e5
    resource: repo://crates/decodex-codex/src/app_server_client/temporary_events.rs
  - id: openwiki-source-dc292a3cdb3064363ab29907
    resource: repo://crates/decodex-codex/src/app_server_client/temporary_structured.rs
  - id: openwiki-source-787f8ad27b8519fbed2bd039
    resource: repo://crates/decodex-codex/src/app_server_client/thread_fork.rs
  - id: openwiki-source-5574fb6f352ba6cb3403ede9
    resource: repo://crates/decodex-components/resources/ragflow-infinity.Dockerfile
  - id: openwiki-source-0d4c68456f2e50c6fc7ad5eb
    resource: repo://crates/decodex-components/src/install.rs
  - id: openwiki-source-2d990e4e2bc233a95b4894b9
    resource: repo://crates/decodex-components/src/pin.rs
  - id: openwiki-source-69e9fd7efd8c3cd616184e27
    resource: repo://crates/decodex-components/src/ragflow_service.rs
  - id: openwiki-source-24182b11ff4140201a4ec1d9
    resource: repo://crates/decodex-core/src/config.rs
  - id: openwiki-source-34bcccb1e50edcd6c9ca45c3
    resource: repo://crates/decodex-core/src/work/map.rs
  - id: openwiki-source-f7f97e67288b00b697ac053c
    resource: repo://crates/decodex-core/src/work/overview.rs
  - id: openwiki-source-786dee0d10421aa2c8c5dc22
    resource: repo://crates/decodex-core/src/work/plan.rs
  - id: openwiki-source-f98334aab9fb328f440a1018
    resource: repo://crates/decodex-protocol/src/agent_media.rs
  - id: openwiki-source-7b1ea099e84e7191515be6f9
    resource: repo://crates/decodex-protocol/src/agent_model_settings.rs
  - id: openwiki-source-eccf08613126ff810078b520
    resource: repo://crates/decodex-protocol/src/agent.rs
  - id: openwiki-source-6230c010baca677fa60c32c1
    resource: repo://crates/decodex-protocol/src/client.rs
  - id: openwiki-source-caeefdea0805519b59a469aa
    resource: repo://crates/decodex-protocol/src/desktop_drafts.rs
  - id: openwiki-source-cc0439b23243c3697ba49199
    resource: repo://crates/decodex-protocol/src/lib.rs
  - id: openwiki-source-268229e2b9f21dae93c32513
    resource: repo://crates/decodex-protocol/src/wire.rs
  - id: openwiki-source-1f19769e3cb97a2389e92f82
    resource: repo://crates/decodex-runtime/src/account_launch.rs
  - id: openwiki-source-1a964823f348372d89aa1920
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_code_mode_tests.rs
  - id: openwiki-source-4a57fba4bea69171318c6323
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_fork_tests.rs
  - id: openwiki-source-f73a01ae43d41991f32d2165
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_layerfs_tests.rs
  - id: openwiki-source-8deed3df92ee012fa13bfea8
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_permission_tests.rs
  - id: openwiki-source-ddbcad5474bc4311e2556223
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_recap_service_tests.rs
  - id: openwiki-source-3d7045bfa872a564d938d3e2
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_unreported_usage_tests.rs
  - id: openwiki-source-f5d073da07bcb17ee416f3b5
    resource: repo://crates/decodex-runtime/src/account_launch/process_native_control_tests.rs
  - id: openwiki-source-b2869e6da778a74cb6afc667
    resource: repo://crates/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-5adf0ec82b5e2c2f06b583cb
    resource: repo://crates/decodex-runtime/src/account_observation.rs
  - id: openwiki-source-57928e4d9e699a0f6a5fd722
    resource: repo://crates/decodex-runtime/src/account_profile.rs
  - id: openwiki-source-6834db450bf046fc2280bad7
    resource: repo://crates/decodex-runtime/src/account_service/deferred_switch.rs
  - id: openwiki-source-f2860995fd89f9170b5406cb
    resource: repo://crates/decodex-runtime/src/agent_context_settings.rs
  - id: openwiki-source-c75093d19a3bc72db5836102
    resource: repo://crates/decodex-runtime/src/agent_host.rs
  - id: openwiki-source-1477615a268800361379ce21
    resource: repo://crates/decodex-runtime/src/agent_initial_settings.rs
  - id: openwiki-source-39b6138ef382ed5417dddcbd
    resource: repo://crates/decodex-runtime/src/agent_item_context.rs
  - id: openwiki-source-dc51b38db429ec5fe466c5f2
    resource: repo://crates/decodex-runtime/src/agent_memory.rs
  - id: openwiki-source-c3df87a54ef9d43795de5124
    resource: repo://crates/decodex-runtime/src/agent_message_history.rs
  - id: openwiki-source-0fd8aafba525326a72dee733
    resource: repo://crates/decodex-runtime/src/agent_recap/host.rs
  - id: openwiki-source-ac4b738d63d48fc19492febe
    resource: repo://crates/decodex-runtime/src/agent_resources.rs
  - id: openwiki-source-7111b71a47931c3e55d3ff6f
    resource: repo://crates/decodex-runtime/src/agent_titles/host.rs
  - id: openwiki-source-f4bc7020783c49a911b7fb29
    resource: repo://crates/decodex-runtime/src/agent_visibility.rs
  - id: openwiki-source-dbc533dc306a3f520c4241e0
    resource: repo://crates/decodex-runtime/src/agent.rs
  - id: openwiki-source-13f64682e8d77fd2c031de39
    resource: repo://crates/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-a4a2658e06fa2cf48ff4589e
    resource: repo://crates/decodex-runtime/src/agent/global_guardian.rs
  - id: openwiki-source-a7886792ad3e47b8e1afb7fa
    resource: repo://crates/decodex-runtime/src/agent/guardian_details.rs
  - id: openwiki-source-94cfe9c7e1f35b609966fca3
    resource: repo://crates/decodex-runtime/src/agent/managed_tools.rs
  - id: openwiki-source-1bebc823fa8b6426acb4d5e2
    resource: repo://crates/decodex-runtime/src/agent/native_settings.rs
  - id: openwiki-source-52d3ef4824079f66e9063566
    resource: repo://crates/decodex-runtime/src/agent/native_subagents.rs
  - id: openwiki-source-c128f93c524a45d623373bc4
    resource: repo://crates/decodex-runtime/src/agent/observations.rs
  - id: openwiki-source-419a87794b421322302c7d9e
    resource: repo://crates/decodex-runtime/src/agent/project.rs
  - id: openwiki-source-2a0e86d8a9789b05a13deccc
    resource: repo://crates/decodex-runtime/src/agent/prompt_edit.rs
  - id: openwiki-source-1a6e9328d4cd6c8e5904f167
    resource: repo://crates/decodex-runtime/src/agent/tests.rs
  - id: openwiki-source-30c7edf894a639091ecbafc6
    resource: repo://crates/decodex-runtime/src/agent/tests/external_context.rs
  - id: openwiki-source-8d3e8e016f038e821f68dd0c
    resource: repo://crates/decodex-runtime/src/agent/timeline/media.rs
  - id: openwiki-source-4f59431f3f6264a65208bdcb
    resource: repo://crates/decodex-runtime/src/agent/work_delivery.rs
  - id: openwiki-source-b1dd4c8ab85f342314daa6f1
    resource: repo://crates/decodex-runtime/src/agent/work.rs
  - id: openwiki-source-b64b52a38baae4a78d1f841f
    resource: repo://crates/decodex-runtime/src/agent/work/delivery.rs
  - id: openwiki-source-eefcc1937d138170352d73d0
    resource: repo://crates/decodex-runtime/src/agent/workspace.rs
  - id: openwiki-source-3c62f617dc1d15daed2c93e4
    resource: repo://crates/decodex-runtime/src/application_collaboration.rs
  - id: openwiki-source-1c07102453cc988039a8b045
    resource: repo://crates/decodex-runtime/src/application_workspace.rs
  - id: openwiki-source-a09c082db4ad1473c4d1e557
    resource: repo://crates/decodex-runtime/src/application.rs
  - id: openwiki-source-c29d70b5569f29b7122f2f6b
    resource: repo://crates/decodex-runtime/src/native_agents.rs
  - id: openwiki-source-3edc2f094826ee56ddec6b73
    resource: repo://crates/decodex-runtime/src/ragflow.rs
  - id: openwiki-source-6085af9603cb7ac0ff3ef1cf
    resource: repo://crates/decodex-runtime/src/work_portfolio.rs
  - id: openwiki-source-b1a8e98eb39febad19f64bda
    resource: repo://crates/decodex-runtime/tests/native_qualification/dotenv_startup.py
  - id: openwiki-source-07c9cc033899826079f8efb5
    resource: repo://crates/decodex-runtime/tests/native_qualification/large_catalog.py
  - id: openwiki-source-88b81a215b1bac061dad80ec
    resource: repo://crates/decodex-runtime/tests/native_qualification/model_errors.py
  - id: openwiki-source-6cd65761e9a87b1e53c53373
    resource: repo://crates/decodex-runtime/tests/native_qualification/pending_mail.py
  - id: openwiki-source-003f00974f49a9f106bbcbea
    resource: repo://database/schema.sql
  - id: openwiki-source-58c0167d31c3e40dc89591ab
    resource: repo://database/src/agent_fork.rs
  - id: openwiki-source-fc5ad70343bb20c4e9d12540
    resource: repo://database/src/agent_process/attachments.rs
  - id: openwiki-source-19db8626100a957faa6818d2
    resource: repo://database/src/agent_questions.rs
  - id: openwiki-source-82bb214209944301d2efacfb
    resource: repo://database/src/agent_titles.rs
  - id: openwiki-source-6197a876b2effbe992b1e2ec
    resource: repo://database/src/agent.rs
  - id: openwiki-source-7c1fe4a0f054521cb1d94e08
    resource: repo://database/src/agent/collaboration.rs
  - id: openwiki-source-3f60f3a3aae45b3e3b355d3e
    resource: repo://database/src/assistant.rs
  - id: openwiki-source-dc8958560b1230967470835f
    resource: repo://database/src/schema.rs
  - id: openwiki-source-8c78df4b382026886ac50894
    resource: repo://database/src/usage_evidence.rs
  - id: openwiki-source-28af4781ad8d9558410630da
    resource: repo://database/src/works.rs
  - id: openwiki-source-a81d734fe9cb41496b391d70
    resource: repo://database/src/works/feedback.rs
  - id: openwiki-source-0e690ee673d43111221d6483
    resource: repo://database/src/works/inputs.rs
  - id: openwiki-source-993fc7fa9d6870e54b748c0b
    resource: repo://database/src/works/overview.rs
  - id: openwiki-source-ef655db470795fec43774e80
    resource: repo://database/src/works/plans.rs
  - id: openwiki-source-437220c9467face2bf9227d4
    resource: repo://database/src/works/tests/reply.rs
  - id: openwiki-source-87eeaebc39a3d2229938f9d2
    resource: repo://scripts/macos/build_codex_source.mts
  - id: openwiki-source-e8c30c6f5849a5077d7b4aa5
    resource: repo://scripts/macos/build_codex_source.test.mts
  - id: openwiki-source-58e225584250806d8658ea09
    resource: repo://scripts/macos/prepare_codex.mts
  - id: openwiki-source-3b57179b92b257bc3fff51a1
    resource: repo://scripts/macos/stage_decodex_app.sh
  - id: openwiki-source-76081c1a47ca8cf32593de34
    resource: repo://scripts/macos/test_decodex_app_stage.sh
  - id: openwiki-source-7faaeeb00336bbb1dab06dfd
    resource: repo://scripts/vnext/prepare_work_store.py
generated: { by: "codex", at: "2026-12-26T20:23:01.496Z" }
---

# Runtime Architecture

## Process and state ownership

The current service entrypoint is **`decodex serve`**, from `apps/decodex-cli`. There is no active `apps/decodexd` workspace member or packaged `decodexd` helper. The same executable supplies short-lived CLI commands.

The service owns the local protocol listener, SQLite product state, credentials, account routing and observations, process generations, provider attempts, conversation bindings, Agent coordination, and explicit external effects. The fixed database is `~/.decodex/server/decodex.sqlite3`. Clients do not open the database or auth files as a fallback.

```mermaid
flowchart LR
    UI[NSH workspace] --> Client[Typed local clients]
    Menu[NSH menu bar] --> Client
    CLI[decodex commands] --> Service[decodex serve]
    Client --> Service
    UI --> Native[Audio and update library]
    Service --> DB[(SQLite)]
    Service --> Codex[Codex app-server]
    UI --> Components[ComponentStore]
    Components --> Docker[Owned Docker Compose project]
    Docker --> RAG[RAGFlow nightly and Infinity]
    Service --> RAG
```

## Application and bundle

`Decodex.app` contains the `decodex-client` executable, signed `Contents/Helpers/decodex`, the research bridge and `libDecodexMenuBar.dylib`. The Rust NSH client owns the workspace and menu bar. The native library supplies audio and update integration.

An explicit profile connects only to its configured endpoint. With a bundled helper the desktop can initialize a local profile. Local configuration preserves existing database authority and creates the first execution authorization only for a new store. The client probes the endpoint before starting another process. Only an unavailable local endpoint permits it to check the Codex component and launch the helper with `serve`. A protocol mismatch is reported to the user. The service owns running turns and pending requests.

The GUI installer links the user CLI to the bundled helper. The standalone service installer supplies a regular executable instead. These are alternative installation modes.

## Native runtime and coordination

Codex app-server owns provider threads and execution. Decodex adds durable work relationships and protocol projections. Agent shares a retained account-bound process across its related work; ordinary conversation sessions keep their own runtime/account bindings. Native child approvals resolve through verified ancestry. Account routing, subscription usage, Reset Card redemption, and weekly activation stay service-owned. Ordinary chat omits Decodex developer instructions. The personal Assistant and Work assignments have their own coordination context.

Decodex resolves child requests through the verified native parent chain. The integration does not maintain a second child-admission lifecycle.

Native worker completion messages (`FINAL_ANSWER`) that have not reached an ordinary inference request survive bounded compaction and cold continuation. The summary precedes pending mail and later caller input. Compactor output does not acknowledge delivery. Codex owns the sampling checkpoint and retention policy. The repository completion-mail fixture covers repeated manual compaction in both history modes and both compaction routes with loopback providers. Read the current qualification for executed cases and limits.

Retired repository/GitHub effect orchestration does not return through a wiki update. Historical records remain readable; a historical operation shape is not live execution authority.

## Project, Agent and Work boundary

The accepted [Assistant lifecycle design](../decisions/assistant-lifecycle.md) keeps this ownership split. Delegated persistent Agents, multiple durable wakeups, optional RAGFlow Memory and fresh native-context renewal extend the existing service. The selected Assistant exposes typed management tools, and its settings, team membership, independent wakes and native creation/import receipts use the existing immutable Inbox journal. The local workspace service saves validated settings, teams, wake schedules and review details even when the native execution host is unavailable. Delegated Agent creation and native turns require the execution host. Renewal keeps the stable Agent, Inbox and Work, then unsubscribes the old native context without Agent archive cleanup. RAGFlow HTTP work uses one bounded background import job on the existing host tick.

Project and Work are durable business records. A persistent Agent owns one current native conversation and can own several Works. Assistant and Project Lead select responsibilities of existing Agents. `work_read` and `work_manage` expose scoped evidence and atomic decisions. They do not create an execution engine. Native helpers use native spawn, messages, waits and continuation. Independent Agents exchange scoped Collaboration Requests through the existing inbox.

The [LayerFS decision](../decisions/layerfs-workspaces.md) requires versioned working files for managed Work. Today the service checks a file Result against its canonical path in the Agent’s conversation directory and its SHA-256 digest. The macOS integration test exercises separate LayerFS mounts through the native bridge. Production dispatch still uses conversation directories.

The desktop requests `GetWorkMap` for the right sidebar, the Work map or plan review. The service reads a page and its active links in one SQLite transaction. It applies the user's choice of all Work, a project, an owner or a saved plan before pagination. A page contains up to 100 headers and 200 links. Both endpoints must be on that page. The `more_links` flag tells the client when the view omits a link. The client checks the scope, page and link identities before display.

The first page outside a plan can include up to 100 proposal headers. Each contains the proposal ID, owner, current project, title and outcome count. On selection, the client requests the full draft through `WorkScope::Plan` and checks it against the selected header. If the proposal changed or disappeared, the user must review the current list. Saving one creates its outcomes and required inputs in a single transaction. Only the user can start assignments. The service checks the reviewed project and, for saved plans, the command revision. The local map reads queue receipts to show assignment. Codex supplies the execution state. The Agents Dock can open independently of this query.

This user query does not change the Assistant's grants or add the map to the ordinary chat snapshot. The Work list returns scoped headers. Read evidence for one selected outcome in bounded pages. Each continuation must match the same digest. A local decision can be recorded when no Codex account is available. Work that requires a native operation still needs its verified owner.

### Local decisions and notifications

The service projects small references into the existing Agent snapshot. A native input request carries the Codex `isBlocking` value when available. Only an explicit false value makes that request optional. The current conversation still owns its request and response. For asynchronous questions, the snapshot carries the first current question ID and its live-arrival flag per conversation. History, Agent messages and the sidebar exclude answered, skipped, expired and superseded questions. The open sidebar reads public question titles on demand.

One Work status read gets the command revision, local date, latest reply link and up to 100 notice references in one transaction. A proposed note changes a reply link. It can refresh a delivery without changing the revision used to start a plan. A destination has one current action. A draft plan has a separate identity. Changed input versions can produce a new action for the same outcome. Current decisions, plans, checks and due reviews precede recent acceptances. If the snapshot is too large, the service first removes unread markers, then optional previews, delivery references, question summaries and remaining Work notices. It preserves native requests.

The client checks a target against current state before navigation. The bell keeps up to 256 dismissal fingerprints in local preferences. Each includes the profile and action identity. It stores no message text in this receipt. The initial observation establishes a baseline for questions and deliveries. A refresh uses the current records and does not initiate another model turn. See [Decisions and deliveries](desktop-workspace.md#decisions-and-deliveries).

### Work evidence and execution

An accepted outcome binds its requirements and result. Link another outcome as a required input or a reference. A reference is informational. A required dependency must have current evidence before assignment or completion. Record a later observation against the accepted version. A correction can make a directly dependent decision require review. Keep the original acceptance and the new observation separate. See [Project, Agent and Work](../decisions/project-agent-work.md).

The first actual user input can initialize an independent Agent without an Assistant. Native thread metadata is materialized before Project reconciliation. Every independent conversation must attach to the exact process that created or resumed its native thread; a shared account process does not make one Agent the parent of another.

An idle Assistant can exist before its first native context. Startup first selects a root with saved execution settings for the shared process connection. Independent chats, including Live-only native threads, do not replace that connection owner or require a duplicate root configuration. If no configured root exists, a pending first input can initialize one. Startup skips an unused Assistant. This avoids a configuration error and lets a later project conversation initialize from its own first input without replaying an admitted native effect. Draft-only snapshots do not require a native archive observation. Retained native contexts still require a valid restore and archive view before the service presents them as active.

The overview contains Work headers. `work_portfolio` serves selected evidence in digest-checked 8 KiB pages with a 32 MiB ceiling. SQL applies Agent and granted Material scope before the per-category record limit. Guardian observes optional native review records without overriding conversation permissions or business assessment. Private records exclude raw reasoning and preserve explicit missing action associations.

The service initializes the current schema directly. The Agent host supplies the Decodex MCP endpoint for manager threads. Codex controls tool discovery. Ordinary input resumes its retained context. The selected Assistant can renew through a fresh native thread at a safe input boundary using exact creation and binding receipts. Unknown external effects require authoritative readback. Previous history supplies evidence, not input authority. See [coordination](chief-coordination.md) and [local database](../operations/local-database.md).

The current schema retains immutable native child-input receipts. Direct-call attribution remains available. For nested V2 dispatch permitted by native configuration, the receipt joins exact child input with one parent activity and permits recovery without replay. Missing or ambiguous native evidence stays Unknown. V1 nested execution retains its existing native attribution path.

Multiple immutable Agent bindings can share one admitted native process while preserving account and generation fences. Assignment receipts distinguish plaintext proof from native task-name proof. Prepared task names let the runtime recover encrypted assignments through exact native parent metadata, root turns and unique activity. They do not prove the private prompt text or authorize another spawn.

For direct input, Decodex reuses the thread metadata that verified the native parent chain. Only an active thread requires a second read for the newest turn header. If the turn is no longer in progress, the service stops. It cannot convert a reply to that turn into a new submission.

Before sending input to a retained conversation, the runtime reconciles its registered native Project after exact hydration. It assigns only an unassigned conversation and checks the returned identities. Conflicts park the affected Agent while independent input can continue. This keeps the execution directory and permissions; it does not establish official desktop sidebar synchronization. See the [native acceptance boundary](../testing/upstream-acceptance-boundaries.md#project-agent-work-and-global-guardian).

After a completed Guardian review, optional history recovery can read up to 32 same-directory private candidates and five turns per candidate. It verifies the native parent before retaining exposed assistant output. This supports cold resume, where the selected native protocol has no raw-event subscription. Missing records and missing action Review associations remain explicit.

Native memory inspection and retained usage use read-only local queries. The memory adapter reads the already-loaded native thread and preserves native version selection. Collaboration history and usage derive from existing exact source records; they add no executor, acceptance policy or monetary estimate. See [read-only evidence](chief-coordination.md#read-only-collaboration-evidence-and-usage).

Side chats use the existing prompt-fork journal and persistent Agent records. Native `thread/fork` attaches a completed-turn prefix to the exact source. Decodex retains that source Agent as the local parent and preserves Project, role and provider identity. It does not copy the native Goal or send input during creation. Unknown creation outcomes retain the original receipt for recovery without replay. Attached children expose only their own turns. Source turn IDs retain the reviewed boundary, and native inference still receives the parent context. The retained public workflow requires paginated source history.

The read-only `GetAttachedBranches` query returns the newest 100 retained Decodex receipts for one exact source. It does not adopt external native branches. Native archive observation checks hidden attached conversations through `attachedToThreadId` and verifies the source binding before reporting membership. Incomplete metadata or catalog reads remain unknown. [Retained attached-fork evidence](../../automations/upstream/retained-contracts.json) records the exact artifact and executed regressions separately from historical acceptance.

## Conversation topic ownership

Each new chat uses its selected project directory or its own explicit Agent directory. For a chat without a directory selection, Decodex reads the effective `desktop.projectlessWorkspaceRoot` from the Codex app-server. It creates one folder for the chat under the local date and uses the Codex Desktop default when the setting is empty. A retry for the same chat resolves the same folder. Existing and adopted threads keep their native working directory. Work artifact verification reads the directory from the contributing native thread.

The Agent host schedules automatic title reviews from accepted successful turn completions. The title owner checks for delivered user input and an idle, currently bound conversation. It does not scan saved chats or run inference from snapshot reads. The first eligible exchange gets a title. Later reviews wait for seven more completed user exchanges.

The owner sends a bounded excerpt of recent public user and final assistant messages through the existing isolated ephemeral structured-request adapter. It uses GPT-5.6-Luna at low effort only when the current OpenAI catalog advertises that choice; otherwise it uses the source model and provider. The adapter requests disabled tools, extensions, hooks and skills, rejects unexpected tool requests, then detaches the temporary thread. Native model catalogs can still contain required tool entries; the request policy does not prove that every tool name is absent. Private event routing belongs to the native connection and is shared with recap requests. It retains temporary thread settings and cleanup observations without changing foreground question, review or timing state. It does not add turns to the source conversation.

Native `thread/name/set` owns the conversation name. The service rechecks the originating account, process, binding, settings and native name before a guarded write, then reads back the result. An observed manual rename stops automatic replacement. Failed or cancelled reviews keep the current title and can retry on a later user completion. Only a successful review advances its durable checkpoint.

Native name revisions have a separate guard. A manual rename invalidates an outstanding title write. An automatic title update does not invalidate task permissions, model settings or an existing Recap.

SQLite keeps title provenance and the review checkpoint as resolved `conversation_title` observations in the indexed Inbox journal. They do not wake an Agent or enter transcript pages. The workspace snapshot reads topics and current bindings in one transaction. The local protocol carries a thread-keyed map. Agent identity and Work titles remain separate. See [the title workflow](../workflows/conversations-and-recovery.md#automatic-conversation-titles).

## Native history and resource lookup

The read-only local `GetItemContext` query uses the existing native history source for an exact Work, thread, turn and item. It reads a bounded same-turn window and native directional continuations. The source is checked before and after the read. A change invalidates the result.

For recovery, Decodex matches native `thread/turns/list` headers to an ordered `thread/items/list` stream. A page can span several turns. Each page holds at most 16 items so that long command output can fit in a response. Headers preserve empty turns and failures. Question and delivery recovery reads forward. Title and Recap reads start with the newest turn and can stop when they have enough messages.

Exact item reads and paged recovery ask Codex to defer image data. The main timeline and older full turns can still contain inline data. When the user selects a deferred image, the service calls `thread/images/read` for that image. It checks the source and connection before and after each read. A host can retain one decoded image of up to 6 MiB for 120 seconds to serve 32 KiB chunks. Each continuation must match the original source, item, position and fingerprint. After eviction the service reads the image again and verifies the fingerprint. It reads local files again on each request.

`GetResourceOwners` checks that the selected exact resource belongs to the current conversation, then calls native `thread/attachmentOwner/list`. Native Codex owns the association store, archive filter and cursors. The current account processes use the same native home, so one admitted catalog read covers that store. Local retained bindings supply account labels. Only an exact current local thread can open directly; other owners remain references; lookup creates no new local conversation or file association.

The client shows turn usage in the conversation. Menu bar activity uses the available daily usage records. Preserve an unknown estimate as unknown. See [estimate presentation](../workflows/models-and-settings.md#conversation-cost-estimates).

## Native launch policy

Decodex starts the pinned Codex app-server over standard input and output. The [native launch defaults](../workflows/models-and-settings.md#native-launch-defaults) preserve the user’s multi-agent selection. Codex stores the shared message board on disk so a conversation can reopen it. The process-local MCP board stays off.

The embedded runtime requirement selects the exact component. Development uses a reviewed upstream commit; production selects a qualified official Release. Check the actual component and its generated protocol schema before claiming that an API is available. See [upstream maintenance](../operations/codex-upstream-autopilot.md).

## Startup preflight cleanup

Version and schema preflights reserve one slot in the daemon's bounded cleanup quarantine before the first child starts. `ProcessGuard::Preflight` retains the shared capacity owner and that slot through both preflights. It does not grant account authority or return a `RunnerPermit`. Account-bound processes keep their existing permit.

If immediate cleanup cannot finish, `ProcessGroupOwner` transfers the child, its output pump and the guard to the reaper. The guard remains owned until cleanup completes. Existing queue limits, preflight deadlines and process-group signaling rules still apply. The two-phase profile regression covers cleanup handoff during either version or schema preflight.

## Context defaults

Settings > Agents reads available native context preferences and per-server startup choices for the selected conversation. A change carries the review token from that observation. The service uses the native file version and checks the result. SQLite has no second copy of this preference.

The same values can be edited in native `config.toml`:

```toml
[features]
async_compaction = true
retain_client_tool_outputs = true
```

`false` explicitly disables a setting. When effective project configuration omits a feature, the adapter reads `defaultEnabled` from native `experimentalFeature/list`. It does not use the catalog's `enabled` value, which can refer to another working directory. Explicit project or managed configuration takes priority over that default and can override a saved user preference. The panel reports the saved and effective values separately. A changed file or source requires a fresh review; an unconfirmed save is not retried automatically.

To set the native async threshold, replace its boolean with the table form:

```toml
[features.async_compaction]
enabled = true
model_async_compact_threshold_percent = 65
```

Changing the On or Off choice preserves an existing threshold table. Defaults apply to new conversations. Loaded conversations keep their configuration; the service does not restart or resume them to apply a preference.

Background compaction prepares a native summary before context fills. Native runtime eligibility and thresholds decide whether work starts. An enabled configuration value does not prove that a running conversation is using background compaction, or that hosted latency or cost improved.

Marked tool-output retention selects recorded Decodex instructions. The producer sends `retain: true` for `work_instruction` while preserving its tool authority. Codex decides whether to keep it under `retain_client_tool_outputs` and its retention budget. Ordinary results, wakes and retries do not all become permanent context. See [Agent coordination](chief-coordination.md#native-contributions-and-independent-collaboration).

The per-server cached-catalog switch saves `mcp_servers.<quoted-server>.startup_readiness` as `catalog` or `connection`. It uses the same file/version write and readback path. Only existing servers in the writable user layer appear; project-only and plugin servers remain managed in Codex. The panel transfers server names and readiness values, without transport credentials. Codex owns cache validation, discovery and live tool execution. The desktop adds no cache, retry policy or global enablement.

## Components and app updates

`decodex-components` owns the component store, package verification and cache recovery. The bundled client checks for Codex before starting a missing local service. If Codex is missing the connection error provides an installation action. Settings > Components provides separate maintenance actions for Codex, EGM and Archify.

Codex owns EGM installation and enablement through its native plugin lifecycle. Decodex verifies the pinned official Archify release archive before installing its primary skill in the native skill directory. Components retains explicit maintenance for the installed Codex runtime and EGM. See [EGM and Archify](../integrations/elephant-goldfish.md). Sparkle owns application updates in **Settings > General**.

Assistant is built in. Its first use publishes an idle Agent and its role in one SQLite transaction. **Settings → Components → RAGFlow** offers Install, Update and Uninstall. An explicit installation can initialize the Assistant locally. A configured service shows the saved endpoint and models with a key status. Editing starts with a blank optional key. A matching endpoint can reuse its saved key.

`decodex-components::ragflow` owns a per-user Docker Compose project. Docker must be running. The project contains RAGFlow nightly, compatible Infinity 0.7.4, MySQL, MinIO, Kvrocks and NATS. Only the RAGFlow API is published, on loopback. Install prepares the private account and reads the actual server version and owned image identity. The private receipt retains the project, endpoint and setup state so a retry uses the same installation.

Extraction and embedding use one shared OpenAI-compatible Base URL and optional API key, with separate model IDs. Save asks RAGFlow to verify both choices before updating either provider instance and the defaults. Extraction uses its own instance; embedding retains the existing instance identity so saved indexes remain valid. It then creates or recovers a dedicated Memory by its stable name. The component does not install a model runtime, download models or create a model data volume. A loopback model URL is translated to `host.docker.internal` for the container; the saved and displayed URL stays as entered. Existing indexed Memory keeps its embedding model and endpoint, because a changed vector space would invalidate the saved index.

On ARM64, the component packages the official Infinity 0.7.4 binary and analyzer resources with an Ubuntu 24.04 runtime. The published ARM64 image has an older glibc than its binary requires. The build context contains only the runtime Dockerfile; account and Compose credentials stay outside it. The x86-64 path uses the compatible official Infinity image directly. This does not install a host compiler or add a Decodex execution engine.

Model credentials and installation state stay in the private component receipt. The separate origin-bound RAGFlow API credential is saved in a private component file; only its reference passes through the existing Assistant Configure command. The service reads that reference for Memory calls. New Memory connections enable automatic learning from completed Assistant dialogue. Updates preserve models, credentials, the saved learning choice and data. Uninstall stops only the owned project, clears its Assistant connection and retains volumes for reinstallation. A service failure can retry through Update; failed model verification keeps the previous saved configuration and is retried through Save. Native context refresh and the external-memory policy retain their existing service and Codex owners.

Automatic learning uses the existing single background worker and native completed-turn reader. It imports original user text and final Assistant replies after the saved configuration boundary. It excludes tool output, reasoning, commentary, and exchanges that contain recognized credentials. Export selection matches the Memory, native thread and turn in saved receipt fields. Reserved exchanges, including writes with an unknown result, are skipped without replay, so later completed exchanges continue after restart. A turn with an explicit remember or forget receipt is not imported again. The worker checks that its Assistant and connection are still current before writing.

Before a normal Assistant turn, the runtime searches only its configured Memory, Assistant and user scope. The query contains at most 2,048 characters from the current text input. A five-second timeout bounds this optional read. Up to five results, each with at most 1,200 content characters and original source identifiers, enter native untrusted `additionalContext`. This step calls no extraction or answer-generation model. Empty results add no memory context; a failure supplies a bounded unavailable status without blocking the turn or enabling native-memory fallback. Native question answers and capacity retries keep their existing input paths.

Only the selected Assistant receives Assistant tool declarations and instructions in new native contexts. Existing ordinary contexts retain their original native declarations, while the back end still refuses their Assistant-tool calls. Project Agents do not receive the personal-memory connection or recalled content.

Official Release inputs require an exact tag, canonical OpenAI asset URL, archive SHA-256, executable SHA-256 and generated schema fingerprint. The installer checks the archive before extraction, then verifies signatures, version and protocol evidence. A failed download removes its partial archive and returns after one request. The user can start another attempt. Explicit reinstallation verifies the replacement before publishing it atomically; a failed replacement preserves the previous directory, and other versions remain available.

Development keeps [the reviewed source requirement](../../codex-runtime.lock.json). `cargo +stable make prepare-codex` explicitly builds or imports its qualified artifact. The source builder uses the common checked download path, stable Rust and the unchanged upstream dependency graph. Its extractor refreshes source modification times while retaining the dependency build cache, so historical archive timestamps cannot select stale local objects. The app does not compile Codex.

Development artifacts use the same package verification and installation path. A local receipt binds archive and executable hashes to the fixed source commit and expected schema. CLI, Code Mode helper and the required standalone executor must contain the fixed development commit. The source builder requires `execServer` to name `bin/codex-exec-server` and signs that executor with its upstream entitlements. The common component verifier requires `execServer` to name `bin/codex-exec-server`, verifies that helper’s signature and rejects packages without it. A new artifact becomes selectable only after its installation verifies. Hashes and schema are integrity evidence; affected native regression tests still establish behavior.

The [portable qualification record](../../automations/upstream/qualification.json) binds the current artifact, helper hashes, source checks and native consumer results to their limits. The [retained contract catalog](../../automations/upstream/retained-contracts.json) supplies stable consumer requirements and original qualification limits. The [current router](../../automations/upstream/retained-evidence.json) links the selected runtime evidence. The native automation directory owns detailed receipts and the live review cursor. A source-test launcher that enables private fixture hooks is separate from the production CLI; neither source-test success nor this record establishes installed-app acceptance.

Read the development lock and current qualification for the selected source, artifact and synthetic consumer limits. Keep the selected runtime, source-review cursor and installed binary as separate identities. A workflow or evidence update does not change those identities.

A changed default provider can leave a saved thread usable with its original provider. Ordinary forks preserve the source provider and selected prefix. Decodex acts on a structured native refusal for the exact thread and connection. For a missing provider it compares the original identity and current native configuration again. The user can choose a verified alternative in a separate fork. Policy conflicts require a new chat or administrator action. No recovery action automatically sends the unsent input. Current qualification lists the affected native consumers and component cache checks for that artifact. Earlier executions retain their original source and artifact limits. A reusable exact-CLI fixture checks retained reasoning after incomplete or usage-less responses before automatic compaction. Its historical proof and the current executed checks keep separate limits. HumanCommand remains user-deferred in [issue 2585](https://github.com/acg-box/decodex/issues/2585), unsupported and unadvertised. Runtime selection does not install the app or resume the automation.

The separate `retained_project_agent_work.installed_acceptance` entry records the local installed development app, its executable identities and observed behavior. It includes the independent-Agent composer and input-routing repairs. It retains its own limits and does not extend the earlier synthetic native qualification. See [acceptance boundaries](../testing/upstream-acceptance-boundaries.md#project-agent-work-and-global-guardian).

Reusable fixtures in `crates/decodex-runtime/tests/native_qualification/` check terminal `modelNotFound` classification through live, stored and cold history, and explicit model catalogs larger than 1 MiB. Read the current qualification for the fixtures executed against its exact CLI. Historical probe results keep their original artifact limits. These synthetic provider cases do not add an account type or a provider setup control.

Native `policyCapacityUnavailable` remains a distinct persisted error. It does not select Decodex overload retries. The local HTTP fixture permits native request retries; those are separate from a Decodex continuation. Native permission checkpoints retain acknowledged approval and reviewer settings through fork and cold resume despite stale turn context. Startup also skips a directory at `.env`. The reusable fixtures and source-inclusion records retain these bounded behavior requirements. Historical probe execution applies to its recorded artifact; current migration checks and historical results are listed separately in qualification.json.

Production staging selects a separate official Release requirement. Release pinning requires the Release to contain the current development baseline, and behavioral qualification must cover retained fixes. An older official Release is not a fallback. Packaging includes the requirement and Sparkle, but no Codex binary or schemas. See [Commands and validation](../operations/commands-and-validation.md).

## Protocol and safety

The development build requires SQLite schema 65, desktop draft format 12 and local protocol 4.38. Execution settings carry a single `service_tier`. A per-turn change requires explicit override intent. The application opens only the current schema. For an offline schema 64 store, the [database procedure](../operations/local-database.md) prepares and verifies a separate copy. The source and sign-in records stay intact.

Clients use same-UID local transport and exact protocol and artifact compatibility. Version 4.38 carries pending question references, Work notices, plan summaries, method comparisons and Project, Agent, Work, Guardian, attached-branch and provider-recovery observations. A pending account profile can show saved activity while the daemon completes the first observation. Publication-instance receipts support reconnect and idempotent recovery. Normal product views exclude credentials. Revisions and stable command identities guard mutations. Read back an unknown outcome before deciding whether to retry.

The current protocol lets the desktop request, inspect and cancel a pending shared Codex sign-in change. The service stores one pending request in the shared Codex directory and resumes it after a service restart. The request identifies the source and target accounts without storing credentials. The service waits for native app and CLI processes to stop, then applies the normal sign-in checks. If an attempt was already in progress when the service stopped, the service checks the current sign-in to resolve the attempt. [Account routing and recovery](../operations/accounts-and-routing.md)

Open Settings > Diagnostics for service checks. Open Settings > Appearance > Advanced rendering to show frame rate and GPU usage. Open the bell to select and copy a connection error. Before the workspace loads, you can also copy it on the opening screen. For an installed artifact, verify its protocol against the running service.

Native shutdown admission errors use code `-32600` and the structured `serverShuttingDown` reason. A missing structured shutdown reason does not establish a shutdown refusal. A classified refusal alone never authorizes replay: callers must establish exact request identity and no prior effects.

The client stores menu bar visibility and the automatic recap preference locally. Automatic recaps require an eligible inactive conversation and a service connection to run. SQLite retains quota activation and its optimistic revision. Launch at login uses the macOS registration service.

## Packaging and verification

Select full Xcode with `xcode-select`; scripts honor an explicit `DEVELOPER_DIR` override. They do not require a fixed Beta path. Rust compilation uses stable. Run:

```sh
cargo +stable test -p decodex-runtime -p decodex-database -p decodex-codex --lib
cargo +stable test -p decodex-client --all-targets
scripts/macos/test_decodex_app_stage.sh
```

The stage test verifies signed bundle shape, metadata, native ABI compatibility, and a deliberately incompatible fixture. It does not prove microphone permissions, visual quality, or live provider acceptance. See [Commands and validation](../operations/commands-and-validation.md), [Agent coordination](chief-coordination.md), and [Desktop workspace](desktop-workspace.md).
