---
type: Reference
title: "OpenWiki quickstart"
description: "Task entrypoints for current native conversations, account routing, product scope and evidence."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-23T04:04:37.532Z
sources:
  - id: openwiki-source-d700ef551f46158044378d8f
    resource: repo://apps/decodex-cli/src/lib.rs
  - id: openwiki-source-230c7c1843682509316cd745
    resource: repo://apps/decodex-cli/tests/account_route_process.rs
  - id: openwiki-source-fecafeb22abda7dad3877372
    resource: repo://apps/decodex-gpui/src/account_feedback.rs
  - id: openwiki-source-7ae74e50dfed52e1206b6e48
    resource: repo://apps/decodex-gpui/src/agent_archive_catalog.rs
  - id: openwiki-source-bf03f317e64cfefd11f6ea83
    resource: repo://apps/decodex-gpui/src/agent_attached_branches.rs
  - id: openwiki-source-3708e6cf9324a8ff1f6c39ae
    resource: repo://apps/decodex-gpui/src/agent_collaboration_tests.rs
  - id: openwiki-source-2a6989c7fa25b9681df71f95
    resource: repo://apps/decodex-gpui/src/agent_collaboration.rs
  - id: openwiki-source-36b7f34eeb55f2eec55e903d
    resource: repo://apps/decodex-gpui/src/agent_command_palette.rs
  - id: openwiki-source-48758ba7d154c82885281d2c
    resource: repo://apps/decodex-gpui/src/agent_composer.rs
  - id: openwiki-source-c76550e85b25876b339f9255
    resource: repo://apps/decodex-gpui/src/agent_context_settings.rs
  - id: openwiki-source-d56ea7499f2ed784b1b6c970
    resource: repo://apps/decodex-gpui/src/agent_conversation_tab_tests.rs
  - id: openwiki-source-1bf529ea3f1649ac9a28334a
    resource: repo://apps/decodex-gpui/src/agent_conversation_tabs.rs
  - id: openwiki-source-7aecb0d94903aac848b2cdfd
    resource: repo://apps/decodex-gpui/src/agent_item_context.rs
  - id: openwiki-source-77ad5024b567271a0f618fd7
    resource: repo://apps/decodex-gpui/src/agent_list_branch.rs
  - id: openwiki-source-02f8a02cdfa0616877cdad62
    resource: repo://apps/decodex-gpui/src/agent_list_status.rs
  - id: openwiki-source-d010bdbb1b3aa74e508f8e66
    resource: repo://apps/decodex-gpui/src/agent_local_files.rs
  - id: openwiki-source-4773cce62251f9a3d0caa6b0
    resource: repo://apps/decodex-gpui/src/agent_mcp_forms.rs
  - id: openwiki-source-541c96314da57ad5afa1835e
    resource: repo://apps/decodex-gpui/src/agent_navigation_sidebar.rs
  - id: openwiki-source-c6ac7d6b2fdeb458faab2c3a
    resource: repo://apps/decodex-gpui/src/agent_permissions.rs
  - id: openwiki-source-6a1c55b61be8ac251a493046
    resource: repo://apps/decodex-gpui/src/agent_portfolio.rs
  - id: openwiki-source-0eea3c2bab20e4a9d8e3d80a
    resource: repo://apps/decodex-gpui/src/agent_prompt_confirm_wire_tests.rs
  - id: openwiki-source-b2084dffd07b4229957a0f94
    resource: repo://apps/decodex-gpui/src/agent_prompt_edit.rs
  - id: openwiki-source-5a8dc90f0ef71bb0e29946cb
    resource: repo://apps/decodex-gpui/src/agent_reference_reader.rs
  - id: openwiki-source-0256efe1f712b5d90c7205a8
    resource: repo://apps/decodex-gpui/src/agent_resources.rs
  - id: openwiki-source-01379a7fb49ab2d638863891
    resource: repo://apps/decodex-gpui/src/agent_skills.rs
  - id: openwiki-source-a909d8bec005d446da08462a
    resource: repo://apps/decodex-gpui/src/agent_speed.rs
  - id: openwiki-source-91d3ee17fb2af169ec5aa7b0
    resource: repo://apps/decodex-gpui/src/agent_subagent_speed.rs
  - id: openwiki-source-5da2f5dd568514f1f464d177
    resource: repo://apps/decodex-gpui/src/agent_surface.rs
  - id: openwiki-source-92ca1d78f1b4ce0789118f6f
    resource: repo://apps/decodex-gpui/src/agent_task_references.rs
  - id: openwiki-source-15ee466228bdb01892c9678b
    resource: repo://apps/decodex-gpui/src/agent_text_selection.rs
  - id: openwiki-source-2fb9e466c6aafdf4f4950bc1
    resource: repo://apps/decodex-gpui/src/agent_timeline_find.rs
  - id: openwiki-source-73d67d21d29d49e7272436e0
    resource: repo://apps/decodex-gpui/src/agent_timeline_render.rs
  - id: openwiki-source-51a4755f3c4ddd78511e5c8e
    resource: repo://apps/decodex-gpui/src/agent_tree.rs
  - id: openwiki-source-40c9c6a55485557343853517
    resource: repo://apps/decodex-gpui/src/agent_usage_estimates.rs
  - id: openwiki-source-3fa6d6c49e3542409542045b
    resource: repo://apps/decodex-gpui/src/agent_work_browser.rs
  - id: openwiki-source-5d032c6be684964aa2c401fa
    resource: repo://apps/decodex-gpui/src/agent_workspace.rs
  - id: openwiki-source-f339a4d1910db63ca305c2df
    resource: repo://apps/decodex-gpui/src/assistant_settings.rs
  - id: openwiki-source-228adc7da503957d5d762a2a
    resource: repo://apps/decodex-gpui/src/assistant_speed_settings.rs
  - id: openwiki-source-ae991159453be2ee0c611ac1
    resource: repo://apps/decodex-gpui/src/bundled_daemon.rs
  - id: openwiki-source-5e57622ca983ceeaf75882cb
    resource: repo://apps/decodex-gpui/src/local_file_viewer.rs
  - id: openwiki-source-37f9a508a2aebf9382d3b23f
    resource: repo://apps/decodex-gpui/src/main.rs
  - id: openwiki-source-a2f254020dd8eaabd6366c91
    resource: repo://apps/decodex-gpui/src/session_settings.rs
  - id: openwiki-source-0813b2e35e2133631c0aa4db
    resource: repo://apps/decodex-gpui/src/settings_components.rs
  - id: openwiki-source-37be5bb3dc64279420e57b31
    resource: repo://apps/decodex-gpui/src/settings_native.rs
  - id: openwiki-source-a16804a567889414868e5d67
    resource: repo://apps/decodex-gpui/src/settings_surface.rs
  - id: openwiki-source-cfb92e5db8b3a39d51f6a057
    resource: repo://apps/decodex-gpui/src/settings_updates.rs
  - id: openwiki-source-1291f5243fa6c9cb52149bda
    resource: repo://apps/decodex-gpui/src/shell.rs
  - id: openwiki-source-2f256c95c226c1326d164ad3
    resource: repo://apps/decodex-gpui/src/ui_feedback.rs
  - id: openwiki-source-ccd97a4d4ef8dfe9b724e7ce
    resource: repo://apps/decodex-gpui/src/ui_live_activity.rs
  - id: openwiki-source-570564020f98df7a4d6d0b61
    resource: repo://apps/decodex-gpui/src/ui_theme.rs
  - id: openwiki-source-14193a66abfb7d3230f476bf
    resource: repo://automations/portfolio.toml
  - id: openwiki-source-ac3a52e89a6632ea457c56b7
    resource: repo://automations/upstream/duty.json
  - id: openwiki-source-8b67a68a7ef89772aa8180d1
    resource: repo://automations/upstream/README.md
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-69e9fd7efd8c3cd616184e27
    resource: repo://crates/decodex-components/src/ragflow_service.rs
  - id: openwiki-source-24182b11ff4140201a4ec1d9
    resource: repo://crates/decodex-core/src/config.rs
  - id: openwiki-source-caeefdea0805519b59a469aa
    resource: repo://crates/decodex-protocol/src/desktop_drafts.rs
  - id: openwiki-source-cc0439b23243c3697ba49199
    resource: repo://crates/decodex-protocol/src/lib.rs
  - id: openwiki-source-268229e2b9f21dae93c32513
    resource: repo://crates/decodex-protocol/src/wire.rs
  - id: openwiki-source-4a57fba4bea69171318c6323
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_fork_tests.rs
  - id: openwiki-source-f4724776aade804ebf838e2e
    resource: repo://crates/decodex-runtime/src/account_service.rs
  - id: openwiki-source-6834db450bf046fc2280bad7
    resource: repo://crates/decodex-runtime/src/account_service/deferred_switch.rs
  - id: openwiki-source-ff8abff5a675874c627f1969
    resource: repo://crates/decodex-runtime/src/account_service/tests/plan_scope.rs
  - id: openwiki-source-098c6a9588eb0a1e1188f475
    resource: repo://crates/decodex-runtime/src/agent_live_settings.rs
  - id: openwiki-source-7111b71a47931c3e55d3ff6f
    resource: repo://crates/decodex-runtime/src/agent_titles/host.rs
  - id: openwiki-source-dbc533dc306a3f520c4241e0
    resource: repo://crates/decodex-runtime/src/agent.rs
  - id: openwiki-source-52701e4e84498f74a9fae647
    resource: repo://crates/decodex-runtime/src/agent/assistant_instructions.md
  - id: openwiki-source-13f64682e8d77fd2c031de39
    resource: repo://crates/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-acd129fd3a88516b785fc929
    resource: repo://crates/decodex-runtime/src/agent/instructions.md
  - id: openwiki-source-2a0e86d8a9789b05a13deccc
    resource: repo://crates/decodex-runtime/src/agent/prompt_edit.rs
  - id: openwiki-source-88f0c8f25b91c6fdaa9933ae
    resource: repo://crates/decodex-runtime/src/agent/timeline/summary.rs
  - id: openwiki-source-eefcc1937d138170352d73d0
    resource: repo://crates/decodex-runtime/src/agent/workspace.rs
  - id: openwiki-source-a67672a943dfe221574b2501
    resource: repo://crates/decodex-runtime/src/shared_auth_coordinator.rs
  - id: openwiki-source-003f00974f49a9f106bbcbea
    resource: repo://database/schema.sql
  - id: openwiki-source-82bb214209944301d2efacfb
    resource: repo://database/src/agent_titles.rs
  - id: openwiki-source-6197a876b2effbe992b1e2ec
    resource: repo://database/src/agent.rs
  - id: openwiki-source-3f60f3a3aae45b3e3b355d3e
    resource: repo://database/src/assistant.rs
  - id: openwiki-source-dc8958560b1230967470835f
    resource: repo://database/src/schema.rs
  - id: openwiki-source-3b57179b92b257bc3fff51a1
    resource: repo://scripts/macos/stage_decodex_app.sh
generated: { by: "codex", at: "2026-12-21T13:15:44.108Z" }
---

# OpenWiki quickstart

Decodex is a local workspace above Codex app-server. The primary Agent can discuss work, act directly, or coordinate other agents. Codex owns native conversation execution. Decodex owns local work relationships, account policy, recovery and presentation. “Chief” in older filenames and records is the former Agent name.

On startup, Decodex checks **Codex App Server**, **Elephant–Goldfish (EGM)** and **Archify**. If the **Required components** page opens, select **Install required components** to prepare the missing items from their upstream sources. When all three are ready, Decodex prepares the local profile on a fresh installation and opens the workspace. Use **Settings > Accounts** to connect a Codex account. See [component setup](integrations/elephant-goldfish.md).

## Project, Agent and Work

The [canonical contract](decisions/project-agent-work.md) is implemented: Project provides continuing context, each user-created Agent has one current native conversation, and Work records an outcome with one accountable Agent, current requirements and evidence. Assistant is built in and always available. Project Lead is a responsibility of an existing Agent. The same Agent can handle several Works.

Use **Assistant** for the single continuing personal conversation, **Chats** for independent Agents and **Projects** for independent Agents grouped by project. A user-selected folder takes precedence. A new project chat otherwise uses its project folder. An unscoped chat gets its own directory under the current Codex chat root. Existing and adopted threads keep their native working directory. If that directory was removed, open the conversation and select its replacement.

The implemented [Assistant lifecycle](decisions/assistant-lifecycle.md) provides a continuing personal Agent for delegated work, teams, duties and optional Memory. It has no built-in project patrol. Open Assistant in the sidebar; first use initializes an idle Agent without sending a message. Give continuing instructions in chat. For optional Memory, use Settings > Components > RAGFlow. Install prepares the managed service and Infinity with a private account and requires a running Docker-compatible engine and Compose. The App does not install that runtime or model weights. Set up models uses four fields: a shared OpenAI-compatible Base URL and optional API key, an extraction model ID and an embedding model ID. Save verifies both models and initializes Memory without sending chat content. The saved summary keeps Edit available. New Memory connections enable automatic learning from completed Assistant conversations; existing connections keep the saved choice. Before ordinary input, the personal Assistant recalls bounded personal-memory evidence automatically. Independent Chat and Project Agents receive neither the personal-memory tools nor this context. Reset Memory requires confirmation, starts with an empty managed Memory and preserves the learning choice, chat history and model settings. Older conversations do not refill the reset Memory. See the lifecycle page for reset limits and recovery. Update and Uninstall remain component actions.

Agents use native Subagents for bounded execution and scoped Collaboration Requests for independent peers. Native Codex owns execution, context, permissions and continuation. Decodex owns durable business relationships, evidence, coordination and presentation. The default Work tools do not create another executor, and no part of this contract requires Ultra.

Work and Guardian fit the existing desktop. Expand Work to inspect Materials, Collaboration, Results and assessment. The composer shield selects native conversation permissions; Settings > Agents defines defaults for new conversations. Guardian keeps optional bounded Review Details and does not override conversation permissions. Review records with no exact action association stay explicitly unassociated.

The current SQLite schema preserves native input receipts, independent process ownership and exact assignment evidence. Conversations can start without an Assistant. Native Project reconciliation, assignment recovery and Guardian detail recovery keep native execution in Codex. See the [acceptance boundaries](testing/upstream-acceptance-boundaries.md) for historical source-built, installed-app and online voice qualifications. Those records do not qualify a later artifact.

**Settings > Agents** groups background compaction, retention of marked client tool outputs, per-server cached MCP catalogs and automatic next-message suggestions. Native defaults use the selected connected Agent’s project and the same native configuration as Agent preferences. See [retained switches](workflows/models-and-settings.md#find-the-retained-switches) for their scope and other existing settings.

In the composer, choose **+ > Manage Assistant speed…** to open **Settings > Agents > Assistant**. Select **Set up access** to start there, then choose the scope and speed limit. In a saved conversation's model menu, **Speed** shows the next message's tier and **Source**. Use **Choose speed myself** to use your own speed in that conversation. See [Assistant speed access](decisions/assistant-lifecycle.md#delegate-conversation-speed).

Use **+ > Subagent speed…** in the composer or **Collaboration > Subagent speed…** to put an editable speed instruction for one new Subagent in your draft. See [Subagent speed](workflows/models-and-settings.md#guardian-and-helper-settings).

If Codex shows **Change settings for this conversation?**, review its proposed reasoning effort or Subagent limit before applying it. See [session settings changes](workflows/models-and-settings.md#confirm-a-session-settings-change).

Select the **Conversation settings** gear in the header to open settings for the current conversation. In the composer, use **+ > Use Skill…** or **+ > Reference Conversation…** to add a [skill](integrations/tools-plugins-and-apps.md#select-native-skills) or [conversation reference](workflows/conversations-and-recovery.md#reference-another-conversation) to your draft.

## Memory, collaboration and usage views

- **Agent preferences > Memory summary** reads and copies the loaded native summary on request. Native Codex selects the version; empty and unavailable states stay explicit. See [models and settings](workflows/models-and-settings.md#read-a-native-memory-summary).
- The existing **Collaboration** panel retains exact local question replies, delivery outcomes and independent contribution/repair cycles. A reply or completed receiving turn does not imply resolution. See [coordination](architecture/chief-coordination.md).
- **Actual usage** in Agent preferences and Work details shows known native token deltas and duration with source coverage. Shared or missing Work attribution stays explicit; this is not billing or complete Work elapsed time.

These views preserve unknown coverage and resolution limits. Their retained qualification is in [the acceptance boundary](testing/upstream-acceptance-boundaries.md#selected-read-only-views). Runtime selection, source-review state, installed artifacts and schedules remain separate.

The conversation browser and Work list have independent saved **status filters**, combined with the existing Project and search filters. Choose **All statuses** to clear a status choice without changing a draft or Work state. See [list filtering](workflows/conversations-and-recovery.md#filter-existing-lists-by-status).

## Open files from a reply

Click a local file link or image label. Decodex reads Markdown and plain text. On macOS, Preview opens images and PDFs. A supported player opens audio and video. In Work, select **Open file** or **Play file**. To locate a file, right-click its link and select **Show in Finder**. See [Open a local file](architecture/conversation-presentation.md#open-a-local-file).

## Side chats

The source tab is **Assistant** for the personal Assistant and **Main** for other conversations. Side chat tabs use their conversation topics, with numbered labels until a title becomes available. Topics are summarized automatically after the first eligible completed user exchange and reviewed after seven more exchanges. The sidebar keeps the source title, and Agent identity stays separate. See [automatic titles](workflows/conversations-and-recovery.md#automatic-conversation-titles).

Use **+** in the conversation header or press Option-Command-S to open a temporary Side chat. Each tab keeps its draft and reading position while it is open. **Discard temporary Side chat** closes the temporary chat. **Hide tab** closes a saved tab and keeps its chat available through **Side chats > Reopen**.

Select response text and choose **Ask in side chat**, or click the question action beside a completed response. The Side chat opens with that passage in its unsent draft. Add your question, send it, and continue the discussion there. The source draft stays saved. See [the conversation workflow](workflows/conversations-and-recovery.md#ask-about-a-passage-in-a-side-chat).

## Find and reconnect

To find who received a task, check the line below each title in the expanded sidebar. Press **Command-K** and search for words from the [assignment preview](workflows/conversations-and-recovery.md#find-an-agent-by-assignment). Use the separate status to check progress. A limited history can show **Task input** above the final reply even when intermediate activity is unavailable.

Use **Cmd-F** or the conversation header's search control to find loaded conversation text, including folded activity. Choose **Search earlier activity** to extend the timeline or **More matches** to read another page of native message results. Shortened output remains incomplete. The current match keeps its text revision during refresh and resize. See [Find and saved-send recovery](workflows/conversations-and-recovery.md#find-conversation-text) for keyboard ownership and the live never-dispatched reconnect slot. Ordinary offline drafts and uncertain deliveries are not automatically sent.

Choose **Show in conversation** in a tool detail to locate a loaded message or read its unloaded native history in the main transcript. The history window has native earlier/later pages and a fixed **Return to conversation** action. **Related conversations** in Resources uses registered resource identities, archive filtering and native paging. It opens existing local conversations or copies an unmanaged native reference. It does not scan historical uploads. See [history and resource lookup](workflows/conversations-and-recovery.md#read-items-near-a-known-message).

Conversation cost appears beside **Context**. Native dollars have priority; when they are unavailable, `≈ $` can show an API-equivalent text-token estimate from recorded requests and official prices. Hover shows its basis and price age; `+` marks incomplete coverage, and `$—` means no estimate is available. Prices use a bundled snapshot and a daily background cache refresh. See [estimate scope](workflows/models-and-settings.md#conversation-cost-estimates).

## Branch from a list row

Choose **Fork** on an existing locally managed conversation row to review its latest completed native turn. Confirm **Fork** to use the ordinary after-turn branch path. Source drafts stay preserved, and creation sends no input. Unavailable native history and unmanaged rows cannot provide this shortcut. See [the list workflow](workflows/conversations-and-recovery.md#branch-from-the-conversation-list) and [its qualification](testing/upstream-acceptance-boundaries.md#conversation-list-branch-qualification).

Changing the default provider applies to new conversations; existing conversations continue on their saved configured provider through native Codex. If native Codex reports a structured provider mismatch, the existing **Fork** action in the feedback band creates a separate branch on the named current provider without a second confirmation. It preserves the original history and draft and sends no input. See [provider recovery](workflows/conversations-and-recovery.md#continue-after-a-provider-change).

## Side chat from an earlier message

When reviewing an earlier message, choose **Side chat** to open a temporary branch at that point. Its transcript starts empty and its model has access to the source context. Opening the branch sends no message and copies no native Goal. See [conversation recovery](workflows/conversations-and-recovery.md#edit-or-branch-at-an-earlier-input).

Use the header's **Side chats** menu to open, reopen or archive a saved Side chat. To bring it back after archiving, choose **View Archived**, then **Restore**. You can also reach **Archived** from the sidebar. See [archive or restore a saved Side chat](workflows/conversations-and-recovery.md#archive-or-restore-a-saved-side-chat).

The app version and **Check for updates** are in **Settings > General > Updates**. Optional component updates remain in **Settings > Components**.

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
| Install the required components or use the EGM and Archify skills | [Component setup](integrations/elephant-goldfish.md) |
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

- `decodex serve` is the service and SQLite product-state owner. GPUI and CLI use typed local clients. The bundled helper is `decodex`, not `decodexd`.
- The current local formats are protocol 4.32, SQLite schema 62 and desktop draft format 12. New stores start with the current schema. Operators convert retained data outside the application.
- The Agent graph presents work relationships; the right Collaboration panel keeps recorded exchanges and pending response requests visible across chats. Expanding an exchange preserves the active chat and draft. Historical Factory diagrams do not define the current desktop.
- All verified plans use the same account controls. OAuth and imported PAT credentials retain native identity, quota and entitlement checks. Decodex excludes organization administration. See [Accounts](operations/accounts-and-routing.md).
- The service verifies the shared sign-in before it confirms a switch. A deferred switch waits for Codex clients to exit and can be cancelled by request ID. Decodex selects accounts for new conversations separately. Same-account refresh adopts a valid non-older native winner instead of restoring a losing token.
- Unknown submission outcomes require exact receipts or native history. They do not authorize replay. Unavailable conversations keep readable history.
- Codex owns skill selection and execution. The required setup uses its native plugin lifecycle for EGM and installs the verified official Archify skill. Decodex retains tool observations, native forms and readable history.
- Codex upstream maintenance uses the Codex app's standalone daily cron. Each occurrence starts a new chat and assigned managed worktree; completed run chats can be archived independently of the schedule. The former Decodex wake remains cancelled. Manual catch-up and resumption require explicit ownership and user authorization. Declarations do not prove registration or execution. See [upstream maintenance](operations/codex-upstream-autopilot.md) for configuration, execution evidence and the shared checkpoint. The two content schedules remain retired.

## Build and evidence

Use stable Rust and the repository-owned commands. macOS packaging uses the selected Xcode installation or an explicit `DEVELOPER_DIR`. A unit test, native fixture, signed desktop check, merge and installation prove different things. Keep version-specific limits visible.

Maintain documentation through OpenWiki. Consolidate by current system behavior and reader tasks; do not recreate a page for each retired document. Previous plans and revision-specific receipts remain in Git history. They are not a current work queue.
