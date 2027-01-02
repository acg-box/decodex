---
type: Reference
title: "Runtime architecture"
description: "Service ownership, fixed Codex components, shared acquisition and app updates."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T09:15:23.206Z
sources:
  - id: openwiki-source-57d10841f5fb36da579b15f7
    resource: repo://apps/decodex-client/src/attention.rs
  - id: openwiki-source-7569f1e88ffea82b376e4fbf
    resource: repo://apps/decodex-client/src/composer/welcome.rs
  - id: openwiki-source-6cd357ac4689faa2d8166501
    resource: repo://apps/decodex-client/src/islands/status.rs
  - id: openwiki-source-759b817b68ad8f0d1eb964b7
    resource: repo://apps/decodex-client/src/islands/status/delivery.rs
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
  - id: openwiki-source-49b48f654b16080350348cbe
    resource: repo://apps/decodex-client/src/work/reply.rs
  - id: openwiki-source-0e4104009e5ca77ef418e424
    resource: repo://apps/decodex-components/resources/ragflow-infinity.Dockerfile
  - id: openwiki-source-3da233401a69fd828c4fb012
    resource: repo://apps/decodex-components/src/install.rs
  - id: openwiki-source-997ac523507bcd988ef441d0
    resource: repo://apps/decodex-components/src/lib.rs
  - id: openwiki-source-dd3d9c6f06aeda0d6934e766
    resource: repo://apps/decodex-components/src/ragflow_service.rs
  - id: openwiki-source-7dcbb082d2502f1ec4386c39
    resource: repo://automations/upstream/prompts/maintainer.md
  - id: openwiki-source-8b67a68a7ef89772aa8180d1
    resource: repo://automations/upstream/README.md
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-c8b1a2a9f2113ec43d4066da
    resource: repo://Makefile.toml
  - id: openwiki-source-f8d62dec0441d34fc62844d6
    resource: repo://packages/decodex-codex/src/app_server_client.rs
  - id: openwiki-source-7fd09b8381c77167be15c501
    resource: repo://packages/decodex-codex/src/app_server_client/archive.rs
  - id: openwiki-source-ce544b0e849ab01b45307c54
    resource: repo://packages/decodex-codex/src/app_server_client/context_preferences.rs
  - id: openwiki-source-b2033dd1f5cc36c1039a69e6
    resource: repo://packages/decodex-codex/src/app_server_client/dispatch_refusal.rs
  - id: openwiki-source-1caab64b7bb5f4503343ffc3
    resource: repo://packages/decodex-codex/src/app_server_client/history_item.rs
  - id: openwiki-source-4df6311677bb089649fd918e
    resource: repo://packages/decodex-codex/src/app_server_client/history.rs
  - id: openwiki-source-02891e5cb8fe59bcce91b6c5
    resource: repo://packages/decodex-codex/src/app_server_client/provider_recovery.rs
  - id: openwiki-source-61cfdb6890a10e982b751b98
    resource: repo://packages/decodex-codex/src/app_server_client/server_requests.rs
  - id: openwiki-source-3fea7ff00b34561ada2ea98e
    resource: repo://packages/decodex-codex/src/app_server_client/temporary_events.rs
  - id: openwiki-source-eb659c60e43fcba494df6425
    resource: repo://packages/decodex-codex/src/app_server_client/temporary_structured.rs
  - id: openwiki-source-b5bcd4929a8d240e90c88624
    resource: repo://packages/decodex-codex/src/app_server_client/thread_fork.rs
  - id: openwiki-source-29aaa006b40bcbda3aa1186f
    resource: repo://packages/decodex-core/src/config.rs
  - id: openwiki-source-d64beec64be689c074da9912
    resource: repo://packages/decodex-core/src/work/map.rs
  - id: openwiki-source-754d0a08f4f12589ecd28830
    resource: repo://packages/decodex-core/src/work/overview.rs
  - id: openwiki-source-0118f230d25da31c73cda52c
    resource: repo://packages/decodex-core/src/work/plan.rs
  - id: openwiki-source-14c689e3eea99a411cf50ccb
    resource: repo://packages/decodex-database/schema.sql
  - id: openwiki-source-914b5ea78c3133e2eabb3890
    resource: repo://packages/decodex-database/src/agent_fork.rs
  - id: openwiki-source-f083d7f80f0eb23b0a329078
    resource: repo://packages/decodex-database/src/agent_process/attachments.rs
  - id: openwiki-source-bc6aad3f328fae3c88405138
    resource: repo://packages/decodex-database/src/agent_questions.rs
  - id: openwiki-source-c93d8c85a4323a8b73481f6f
    resource: repo://packages/decodex-database/src/agent_titles.rs
  - id: openwiki-source-9719f8a03697b4871fbfb430
    resource: repo://packages/decodex-database/src/agent.rs
  - id: openwiki-source-292c8546dcac70b1b1eff377
    resource: repo://packages/decodex-database/src/agent/collaboration.rs
  - id: openwiki-source-f481660441a21bcc4441f1b8
    resource: repo://packages/decodex-database/src/assistant.rs
  - id: openwiki-source-f37f1f5b1154395028d14a6b
    resource: repo://packages/decodex-database/src/assistant/grok.rs
  - id: openwiki-source-ec527a8554955e883d78f3f0
    resource: repo://packages/decodex-database/src/schema.rs
  - id: openwiki-source-a8d013b21b0d39974826cc9f
    resource: repo://packages/decodex-database/src/usage_evidence.rs
  - id: openwiki-source-244559324f893bf10a1de9e1
    resource: repo://packages/decodex-database/src/works.rs
  - id: openwiki-source-8a0bc9c1569ac197b9fecb53
    resource: repo://packages/decodex-database/src/works/feedback.rs
  - id: openwiki-source-ee9ace0804c8e7e465fad2cc
    resource: repo://packages/decodex-database/src/works/inputs.rs
  - id: openwiki-source-061a00e3fbb260b9270b31b9
    resource: repo://packages/decodex-database/src/works/overview.rs
  - id: openwiki-source-f2176c75bacf099dc4be3702
    resource: repo://packages/decodex-database/src/works/plans.rs
  - id: openwiki-source-bdb1bc6a60130d64f5d13dfb
    resource: repo://packages/decodex-database/src/works/tests/reply.rs
  - id: openwiki-source-b10b8765094060353f63e7f2
    resource: repo://packages/decodex-protocol/src/agent_media.rs
  - id: openwiki-source-ab8255af3bbe0d537d441ad0
    resource: repo://packages/decodex-protocol/src/agent_model_settings.rs
  - id: openwiki-source-c24db80946db14c424cf3bb5
    resource: repo://packages/decodex-protocol/src/agent.rs
  - id: openwiki-source-c1b666f83406859faaeb3ba7
    resource: repo://packages/decodex-protocol/src/client.rs
  - id: openwiki-source-a90280daff1d04ccd5025fd5
    resource: repo://packages/decodex-protocol/src/desktop_drafts.rs
  - id: openwiki-source-bcf19d10fe9512b006a1ba7a
    resource: repo://packages/decodex-protocol/src/lib.rs
  - id: openwiki-source-5bf626b6c0ea6d600f479b57
    resource: repo://packages/decodex-protocol/src/wire.rs
  - id: openwiki-source-0f3bc8958508ac6cfe2f9ea2
    resource: repo://packages/decodex-runtime/src/account_launch.rs
  - id: openwiki-source-b4664859262f16a5be959832
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_code_mode_tests.rs
  - id: openwiki-source-52ba125d438b8fd5dbd05320
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_fork_tests.rs
  - id: openwiki-source-ced0bad92c03f4137e826be9
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_permission_tests.rs
  - id: openwiki-source-09b33b18ef28bab3f4d38ba1
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_recap_service_tests.rs
  - id: openwiki-source-bdb58d620692bc1a31659c2a
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_unreported_usage_tests.rs
  - id: openwiki-source-3961236414810425de5a7e71
    resource: repo://packages/decodex-runtime/src/account_launch/process_native_control_tests.rs
  - id: openwiki-source-a0ce3a835c15c1381f204d11
    resource: repo://packages/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-e523cd94da9cdd802a8736fa
    resource: repo://packages/decodex-runtime/src/account_observation.rs
  - id: openwiki-source-212ef059a2e8d97d827aab5c
    resource: repo://packages/decodex-runtime/src/account_profile.rs
  - id: openwiki-source-a70432b2af3bceedf0a277c7
    resource: repo://packages/decodex-runtime/src/account_service/deferred_switch.rs
  - id: openwiki-source-a6176ac214f5e97dfdf1f415
    resource: repo://packages/decodex-runtime/src/agent_context_settings.rs
  - id: openwiki-source-bb5257de7915f0d5811a3668
    resource: repo://packages/decodex-runtime/src/agent_host.rs
  - id: openwiki-source-7630716de9053aae8a2a29b7
    resource: repo://packages/decodex-runtime/src/agent_initial_settings.rs
  - id: openwiki-source-9fd717956894a1e64269ad34
    resource: repo://packages/decodex-runtime/src/agent_item_context.rs
  - id: openwiki-source-9b243acd594248d973573b79
    resource: repo://packages/decodex-runtime/src/agent_memory.rs
  - id: openwiki-source-a970f0f399df52a07be4b3ce
    resource: repo://packages/decodex-runtime/src/agent_message_history.rs
  - id: openwiki-source-67321e4bfc644ae02dd297b1
    resource: repo://packages/decodex-runtime/src/agent_recap/host.rs
  - id: openwiki-source-866cd5c6ecefc6b6255e8b06
    resource: repo://packages/decodex-runtime/src/agent_resources.rs
  - id: openwiki-source-40705b8cefebf7b5912bbb64
    resource: repo://packages/decodex-runtime/src/agent_titles/host.rs
  - id: openwiki-source-9c1e71cd960343076d3103eb
    resource: repo://packages/decodex-runtime/src/agent_visibility.rs
  - id: openwiki-source-b6c7e1ff59c73b0e854405e3
    resource: repo://packages/decodex-runtime/src/agent.rs
  - id: openwiki-source-1980c27cade944e9e6241eea
    resource: repo://packages/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-0459cac06ba03e8f53d6dfac
    resource: repo://packages/decodex-runtime/src/agent/global_guardian.rs
  - id: openwiki-source-29f4cda1fb00d446787d29b4
    resource: repo://packages/decodex-runtime/src/agent/grok.rs
  - id: openwiki-source-bdfe890816e2b13b8abd9ba5
    resource: repo://packages/decodex-runtime/src/agent/grok/acp.rs
  - id: openwiki-source-04b97d5dba0e5fdfd028ddee
    resource: repo://packages/decodex-runtime/src/agent/guardian_details.rs
  - id: openwiki-source-1c3e78f5cdba8ad344e3d4da
    resource: repo://packages/decodex-runtime/src/agent/managed_tools.rs
  - id: openwiki-source-63ff4388fc5243c0dc54561c
    resource: repo://packages/decodex-runtime/src/agent/native_settings.rs
  - id: openwiki-source-0bb19c6e2188edbd42bcf944
    resource: repo://packages/decodex-runtime/src/agent/native_subagents.rs
  - id: openwiki-source-0845be907e4a64c3c0be5491
    resource: repo://packages/decodex-runtime/src/agent/observations.rs
  - id: openwiki-source-471255e6f942ce5f6f5dd369
    resource: repo://packages/decodex-runtime/src/agent/project.rs
  - id: openwiki-source-f2b17a23722d01afcad27a24
    resource: repo://packages/decodex-runtime/src/agent/prompt_edit.rs
  - id: openwiki-source-2f40077fa28c185c2b3fb95b
    resource: repo://packages/decodex-runtime/src/agent/tests.rs
  - id: openwiki-source-de93048e9c81c4c2db07f473
    resource: repo://packages/decodex-runtime/src/agent/tests/external_context.rs
  - id: openwiki-source-9d8e3a4b92c7187a0e16eed8
    resource: repo://packages/decodex-runtime/src/agent/timeline/media.rs
  - id: openwiki-source-da695a60fde221eed7f598c1
    resource: repo://packages/decodex-runtime/src/agent/work_delivery.rs
  - id: openwiki-source-f3a862f75e057947c429664e
    resource: repo://packages/decodex-runtime/src/agent/work.rs
  - id: openwiki-source-b5466c875abe974c334a30ad
    resource: repo://packages/decodex-runtime/src/agent/work/layerfs.rs
  - id: openwiki-source-338a8cbb74474ac05ddf3337
    resource: repo://packages/decodex-runtime/src/agent/work/layerfs/writer.rs
  - id: openwiki-source-6d1405e4aa66929754eae1b1
    resource: repo://packages/decodex-runtime/src/agent/workspace.rs
  - id: openwiki-source-a0a78bc2a5e99b424fc7b59f
    resource: repo://packages/decodex-runtime/src/application_collaboration.rs
  - id: openwiki-source-0b3b2cc522405a962522ba64
    resource: repo://packages/decodex-runtime/src/application_workspace.rs
  - id: openwiki-source-19ebe537abb8a57fe49cf7f7
    resource: repo://packages/decodex-runtime/src/application.rs
  - id: openwiki-source-cb8b151652924907f2965b62
    resource: repo://packages/decodex-runtime/src/native_agents.rs
  - id: openwiki-source-af59331de188e4c4b526e374
    resource: repo://packages/decodex-runtime/src/ragflow.rs
  - id: openwiki-source-fb40cb974208d69dfb1297e1
    resource: repo://packages/decodex-runtime/src/work_portfolio.rs
  - id: openwiki-source-c35deea0d1501a122d7dd7a0
    resource: repo://packages/decodex-runtime/tests/native_qualification/dotenv_startup.py
  - id: openwiki-source-c327078424ec62e8ce675c00
    resource: repo://packages/decodex-runtime/tests/native_qualification/large_catalog.py
  - id: openwiki-source-b8b7d2511761be36a200bebd
    resource: repo://packages/decodex-runtime/tests/native_qualification/model_errors.py
  - id: openwiki-source-c5f77d2ce3c5457ea22bdc80
    resource: repo://packages/decodex-runtime/tests/native_qualification/pending_mail.py
  - id: openwiki-source-3b57179b92b257bc3fff51a1
    resource: repo://scripts/macos/stage_decodex_app.sh
  - id: openwiki-source-76081c1a47ca8cf32593de34
    resource: repo://scripts/macos/test_decodex_app_stage.sh
  - id: openwiki-source-7faaeeb00336bbb1dab06dfd
    resource: repo://scripts/vnext/prepare_work_store.py
generated: { by: "codex", at: "2027-01-02T08:42:49.159Z" }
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

`Decodex.app` contains the `decodex-client` executable, signed `Contents/Helpers/decodex`, the research bridge, the signed LayerFS CLI and daemon, and `libDecodexMenuBar.dylib`. The Rust NSH client owns the workspace and menu bar. The native library supplies audio and update integration.

An explicit profile connects only to its configured endpoint. With a bundled helper the desktop can initialize a local profile. Local configuration preserves existing database authority and creates the first execution authorization only for a new store. The client probes the endpoint before starting another process. Only an unavailable local endpoint permits it to check the Codex component and launch the helper with `serve`. A protocol mismatch is reported to the user. The service owns running turns and pending requests.

The GUI installer links the user CLI to the bundled helper. The standalone service installer supplies a regular executable instead. These are alternative installation modes.

## Native runtime and coordination

Codex App Server owns Codex threads and execution. The personal Assistant can [ask Grok for a contribution](../decisions/assistant-lifecycle.md#ask-grok-for-a-contribution). ACP connects to Grok Build for an approved review, web search or X search. Results return to the same chat through the Agent Inbox. Decodex adds durable work relationships and protocol projections. Agent shares a retained account-bound process across its related work. Ordinary conversation sessions keep their own runtime/account bindings. Native child approvals resolve through verified ancestry. Account routing, subscription usage, Reset Card redemption, and weekly activation stay service-owned. Ordinary chat omits Decodex developer instructions. The personal Assistant and Work assignments have their own coordination context.

Decodex resolves child requests through the verified native parent chain. The integration does not maintain a second child-admission lifecycle.

Native worker completion messages (`FINAL_ANSWER`) that have not reached an ordinary inference request survive bounded compaction and cold continuation. The summary precedes pending mail and later caller input. Compactor output does not acknowledge delivery. Codex owns the sampling checkpoint and retention policy. The repository completion-mail fixture covers repeated manual compaction in both history modes and both compaction routes with loopback providers. Read the current qualification for executed cases and limits.

Retired repository/GitHub effect orchestration does not return through a wiki update. Historical records remain readable; a historical operation shape is not live execution authority.

## Project, Agent and Work boundary

The accepted [Assistant lifecycle design](../decisions/assistant-lifecycle.md) keeps this ownership split. Delegated persistent Agents, multiple durable wakeups, optional RAGFlow Memory and fresh native-context renewal extend the existing service. The selected Assistant exposes typed management tools, and its settings, team membership, independent wakes and native creation/import receipts use the existing immutable Inbox journal. The local workspace service saves validated settings, teams, wake schedules and review details even when the native execution host is unavailable. Delegated Agent creation and native turns require the execution host. Renewal keeps the stable Agent, Inbox and Work, then unsubscribes the old native context without Agent archive cleanup. RAGFlow HTTP work uses one bounded background import job on the existing host tick.

Project and Work are durable business records. A persistent Agent owns one current native conversation and can own several Works. Assistant and Project Lead select responsibilities of existing Agents. `work_read` and `work_manage` expose scoped evidence and atomic decisions. They do not create an execution engine. Native helpers use native spawn, messages, waits and continuation. Independent Agents exchange scoped Collaboration Requests through the existing inbox.

The service checks the selected file in the native conversation folder, pins it in [LayerFS](../decisions/layerfs-workspaces.md) and verifies its digest again from the recorded Commit for assessment. Each independent file writer uses a separate LayerFS mount and a temporary native thread on the existing account connection. Ordinary chats keep their own directories. On restart, the service checks the recorded process and mount before it saves interrupted edits.

The desktop requests `GetWorkMap` for the right sidebar, task map and plan review. When the bell needs task labels, it uses an open global page or requests the first page. The service reads a page and its active links in one SQLite transaction. It applies the user's choice of all Work, a project, an owner or a saved plan before pagination. A page contains up to 100 headers and 200 links. Both endpoints must be on that page. The `more_links` flag tells the client when the view omits a link. The client checks the scope, page and link identities before display.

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

The app and service use the same embedded package requirement. Check the installed executable and its generated schema before relying on an API. See [upstream maintenance](../operations/codex-upstream-autopilot.md) for the channel policy.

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

The [package lock](../../codex-runtime.lock.json) binds the official release tag, release commit, included main revision, archive URL, archive and executable SHA-256 values, and schema fingerprint. The store verifies the archive before extraction. A failed download removes the partial archive and returns after one request. The user can try again. Reinstallation verifies the replacement before publication. A failed replacement preserves the previous directory and leaves other versions available.

`cargo +stable make prepare-codex` fetches or verifies the pinned package. Decodex runs the executable inside `CodexCLI.app` with its original OpenAI signature, application identifier and keychain group. Decodex never builds or re-signs Codex. Signing the Decodex application is a separate step.

The verifier checks the OpenAI signing identity and the expected identifier for the CLI, Code Mode host, executor, `rg` and the voice host when its resources are present. The package must declare `bin/codex-exec-server` and include that file. Before publication, the store checks the reported version, generates the experimental protocol schema and compares the executable and schema hashes with the lock. The installed receipt binds subsequent checks to the same package.

The [portable qualification record](../../automations/upstream/qualification.json) binds the current artifact, helper hashes, source checks and native consumer results to their limits. The [retained contract catalog](../../automations/upstream/retained-contracts.json) supplies stable consumer requirements and original qualification limits. The [current router](../../automations/upstream/retained-evidence.json) links the selected runtime evidence. The native automation directory owns detailed receipts and the live review cursor. A source-test launcher that enables private fixture hooks is separate from the production CLI; neither source-test success nor this record establishes installed-app acceptance.

Keep the source review cursor, selected release and installed component separate. A review can finish before a matching package exists. The installed version changes when a build that selects another verified package starts.

A changed default provider can leave a saved thread usable with its original provider. Ordinary forks preserve the source provider and selected prefix. Decodex acts on a structured native refusal for the exact thread and connection. For a missing provider it compares the original identity and current native configuration again. The user can choose a verified alternative in a separate fork. Policy conflicts require a new chat or administrator action. No recovery action automatically sends the unsent input. Current qualification lists the affected native consumers and component cache checks for that artifact. Earlier executions retain their original source and artifact limits. A reusable exact-CLI fixture checks retained reasoning after incomplete or usage-less responses before automatic compaction. Its historical proof and the current executed checks keep separate limits. HumanCommand remains user-deferred in [issue 2585](https://github.com/acg-box/decodex/issues/2585), unsupported and unadvertised. Runtime selection does not install the app or resume the automation.

The separate `retained_project_agent_work.installed_acceptance` entry records an earlier installed development app, its executable identities and observed behavior. It includes the independent-Agent composer and input-routing repairs. It retains its own limits and does not extend the earlier synthetic native qualification. See [acceptance boundaries](../testing/upstream-acceptance-boundaries.md#project-agent-work-and-global-guardian).

Reusable fixtures in `packages/decodex-runtime/tests/native_qualification/` check terminal `modelNotFound` classification through live, stored and cold history, and explicit model catalogs larger than 1 MiB. Read the current qualification for the fixtures executed against its exact CLI. Historical probe results keep their original artifact limits. These synthetic provider cases do not add an account type or a provider setup control.

Native `policyCapacityUnavailable` remains a distinct persisted error. It does not select Decodex overload retries. The local HTTP fixture permits native request retries; those are separate from a Decodex continuation. Native permission checkpoints retain acknowledged approval and reviewer settings through fork and cold resume despite stale turn context. Startup also skips a directory at `.env`. The reusable fixtures and source-inclusion records retain these bounded behavior requirements. Historical probe execution applies to its recorded artifact; current migration checks and historical results are listed separately in qualification.json.

Formal staging requires an explicit release lock. It accepts the exact approved daily package or a Stable package that retains the daily baseline. The app bundle includes its requirement and Sparkle. The verified CLI and schemas stay in the user component store. See [Commands and validation](../operations/commands-and-validation.md).

## Protocol and safety

The development build requires SQLite schema 66, desktop draft format 12 and [local protocol 4.41](../../packages/decodex-protocol/src/lib.rs). Execution settings carry a single `service_tier`. A per-turn change requires explicit override intent. The application opens only the current schema. For an offline schema 65 store, the [database procedure](../operations/local-database.md) prepares and verifies a separate copy. The source and sign-in records stay intact.

Clients use same-UID local transport and exact protocol and artifact compatibility. The protocol carries [version-specific reply links](../../packages/decodex-core/src/work/feedback.rs), pending question references, Work notices, plan summaries, method comparisons and Project, Agent, Work, Guardian, attached-branch and provider-recovery observations. A pending account profile can show saved activity while the daemon completes the first observation. Publication-instance receipts support reconnect and idempotent recovery. Normal product views exclude credentials. Revisions and stable command identities guard mutations. Read back an unknown outcome before deciding whether to retry.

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

The stage test verifies signed bundle shape, LayerFS helper architectures and license, metadata, native ABI compatibility, and a deliberately incompatible fixture. It does not prove microphone permissions, visual quality, or live provider acceptance. See [Commands and validation](../operations/commands-and-validation.md), [Agent coordination](chief-coordination.md), and [Desktop workspace](desktop-workspace.md).
