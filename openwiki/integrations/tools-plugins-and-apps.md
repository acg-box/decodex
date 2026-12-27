---
type: Reference
title: "Native tools and connection ownership"
description: "Codex-owned plugin setup, enabled skill selection, host skill roots and retired HTML execution."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-27T13:18:32.810Z
sources:
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-44aa55887b54590ecc5f8adc
    resource: repo://apps/decodex-client/src/composer/attachments.rs
  - id: openwiki-source-85be06543fe6608d138fce3b
    resource: repo://apps/decodex-client/src/settings/components.rs
  - id: openwiki-source-03e925c1a6b421e8d2cd9e27
    resource: repo://apps/decodex-client/src/settings/connections.rs
  - id: openwiki-source-f1814041f71d2891eea4256e
    resource: repo://apps/decodex-client/src/settings/memory.rs
  - id: openwiki-source-802da11858733f8575cc8ecf
    resource: repo://apps/decodex-client/src/startup.rs
  - id: openwiki-source-b612240c578d83d4a35efbc3
    resource: repo://apps/decodex-client/src/tabs/edits.rs
  - id: openwiki-source-f580b10e16f1d25ebfea3bf8
    resource: repo://automations/upstream/qualification.json
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-434b5ae919e8291800ff43f2
    resource: repo://crates/decodex-codex/src/app_server_client/hooks.rs
  - id: openwiki-source-464d033c9eccea7feb8e422f
    resource: repo://crates/decodex-codex/src/app_server_client/integrations.rs
  - id: openwiki-source-38991dd5f5687970bfc48ba1
    resource: repo://crates/decodex-codex/src/app_server_client/sample.rs
  - id: openwiki-source-0d4c68456f2e50c6fc7ad5eb
    resource: repo://crates/decodex-components/src/install.rs
  - id: openwiki-source-e379b8a714d71f87371ae328
    resource: repo://crates/decodex-components/src/plugins.rs
  - id: openwiki-source-69e9fd7efd8c3cd616184e27
    resource: repo://crates/decodex-components/src/ragflow_service.rs
  - id: openwiki-source-1449c66bbc547b58d97576d5
    resource: repo://crates/decodex-components/src/ragflow_update.rs
  - id: openwiki-source-9ecfe8c96199e765ca2b4e1b
    resource: repo://crates/decodex-components/src/ragflow.rs
  - id: openwiki-source-a98e2f75ec8244ebd208b268
    resource: repo://crates/decodex-pro-bridge/assets/answer-images.js
  - id: openwiki-source-fcd2ec0292ff78568021bd1e
    resource: repo://crates/decodex-pro-bridge/src/answer_images.rs
  - id: openwiki-source-e3c81936641ddff1a8714ac6
    resource: repo://crates/decodex-pro-bridge/src/lib.rs
  - id: openwiki-source-d39eaf90c0ed17306f97f9f4
    resource: repo://crates/decodex-pro-bridge/src/mcp.rs
  - id: openwiki-source-0b77c85c535ca024c896e7a2
    resource: repo://crates/decodex-pro-bridge/src/workflow.rs
  - id: openwiki-source-2d9170e641b44b929a7656f4
    resource: repo://crates/decodex-pro-bridge/tests/answer_images.rs
  - id: openwiki-source-eccf08613126ff810078b520
    resource: repo://crates/decodex-protocol/src/agent.rs
  - id: openwiki-source-053611cb863c8c6865cef2ca
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_hook_settings_tests.rs
  - id: openwiki-source-1146df4fb3e10ed1c98ee6e1
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_mcp_output_tests.rs
  - id: openwiki-source-4474c7ac8350396b75f4752c
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_skills_tests.rs
  - id: openwiki-source-a0063c7b07a1bc990ee9af6c
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process.rs
  - id: openwiki-source-b2869e6da778a74cb6afc667
    resource: repo://crates/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-c75093d19a3bc72db5836102
    resource: repo://crates/decodex-runtime/src/agent_host.rs
  - id: openwiki-source-e9d609e612bb7e44111ec4b1
    resource: repo://crates/decodex-runtime/src/agent_integrations.rs
  - id: openwiki-source-5c092afccd8c16040c6d9db2
    resource: repo://crates/decodex-runtime/src/agent_skill_roots.rs
  - id: openwiki-source-8b32cad13ab2428dd54bd986
    resource: repo://crates/decodex-runtime/src/agent_skills.rs
  - id: openwiki-source-dbc533dc306a3f520c4241e0
    resource: repo://crates/decodex-runtime/src/agent.rs
  - id: openwiki-source-13f64682e8d77fd2c031de39
    resource: repo://crates/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-94cfe9c7e1f35b609966fca3
    resource: repo://crates/decodex-runtime/src/agent/managed_tools.rs
  - id: openwiki-source-1bebc823fa8b6426acb4d5e2
    resource: repo://crates/decodex-runtime/src/agent/native_settings.rs
  - id: openwiki-source-1a6e9328d4cd6c8e5904f167
    resource: repo://crates/decodex-runtime/src/agent/tests.rs
  - id: openwiki-source-3edc2f094826ee56ddec6b73
    resource: repo://crates/decodex-runtime/src/ragflow.rs
generated: { by: "codex", at: "2026-12-27T13:18:32.810Z" }
---

# Native tools and connection ownership

## Native discovery and execution

The service reads MCP status, installed plugins and Apps independently. It binds results to the selected native thread, directory and settings guard. Unavailable, unsupported, empty and over-capacity results have different meanings. Ordinary inventory reads do not force a refresh or authorize installation.

MCP status uses the server name and its optional native environment ID as the registration identity. **Connections** lists authentication separately and includes the environment when available. The same server name can occur in more than one environment.

Codex owns native tool discovery, filtering, plugin activation and execution. Decodex must not create a second MCP connection or a local tool-policy engine to imitate native behavior. Exact server and plugin names are identities, not display aliases.

### External MCP sign-in on macOS

Codex owns OAuth for external MCP servers. Starting a connection can request a saved sign-in before you use a tool. The [native default](https://github.com/openai/codex/blob/2c3aa99b28a441c46d5ccff3deb0e794d7cef93b/codex-rs/config/src/types.rs#L175-L191) prefers the keychain. Decodex runs the original OpenAI-signed CLI. macOS checks [access to each keychain item](https://developer.apple.com/documentation/security/access-control-lists) separately. An existing item can still require your permission.

An item saved with the earlier signing identity can allow only that team. macOS can accept the new CLI signature and still ask about the [change of signing team](https://github.com/apple-oss-distributions/Security/blob/db15acbe6a7f257a859ad9a3bb86097bfe0679d9/securityd/src/acls.cpp#L169-L185). Codex [chooses the item by server name and URL](https://github.com/openai/codex/blob/2c3aa99b28a441c46d5ccff3deb0e794d7cef93b/codex-rs/rmcp-client/src/oauth.rs#L462-L472). Different connections can show the same **Codex MCP Credentials** label.

If you did not expect the request, choose **Deny** and check the connection. If you started the connection and trust the requesting app, **Allow** grants access once. **Always Allow** lets the app read that item on later requests. See [Apple’s access choices](https://support.apple.com/guide/mac-help/kychn002/mac) and the [system update to the item](https://github.com/apple-oss-distributions/Security/blob/db15acbe6a7f257a859ad9a3bb86097bfe0679d9/securityd/src/acls.cpp#L223-L239).

A denial can prevent that server from using its saved sign-in. It leaves your Decodex accounts in place. Work tools use a separate local MCP connection. Keep the native OAuth defaults and use isolated test homes.

**Conversation connections** requests status for the selected thread. The [qualification record](../../automations/upstream/qualification.json) distinguishes that request from a standalone status probe without a thread. The latter triggered a macOS authorization window. It does not establish that app startup or every conversation will request access.

For [next-message suggestions](../workflows/conversations-and-recovery.md#next-message-suggestions), request `disableMcp` on the native sample. The [reviewed implementation](https://github.com/openai/codex/blob/2c3aa99b28a441c46d5ccff3deb0e794d7cef93b/codex-rs/app-server/src/thread_sample.rs#L250-L258) honors it only for Responses Lite with inherited `AdditionalTools`. Discard suggestions with tool calls. This option does not guarantee that no server starts.

### Check a chart in a tool result

Decodex enables `mcp_direct_call_mixed_output` when it starts the Codex app server. If a direct MCP call returns structured data and an image, Codex can send both to a model that accepts images. It keeps distinct text, such as a chart caption. On success, it skips plain text that only repeats the same JSON. Additional media can expose more data to the model and use more of its context. Codex still selects the tool path.

Ask the Agent to check a claim in a Pro Bridge report against the chart in the reply. By default, `pro_result` returns the saved answer, receipt and available chart images together. Set `includeImages` to `false` to read only the report and receipt. This option affects the current read. It does not delete saved images.

Before closing its tab, Pro Bridge checks the conversation and the completed Pro message. It can save visible images and canvases from that reply as PNG files in private storage. It saves up to four images, with at most 4,194,304 pixels per image and 2 MiB of Base64 data in total. The answer and receipt remain readable if the browser blocks access to an image or the tool response has insufficient space. Check `imageSummary` for omissions or unavailable data.

Reading a saved result does not reopen Chrome or follow links. Older reports can have no saved images. If a report contains only a link to a chart, use a separate image tool to inspect the source.

## Plugin configuration belongs to Codex

The desktop shows tool status and source ownership. Configure general plugins and connections in Codex for the selected account. Generic local task-plugin selection, sync and authentication-management controls are retired. Native settings observations remain available. The retired local selection journals, query types and mutation commands are removed.

In **Settings > Components**, install the optional [EGM plugin](elephant-goldfish.md) through the Codex CLI. Settings offers Update and Reinstall for an enabled installation.

## Native settings boundaries

The built-in [Assistant lifecycle](../decisions/assistant-lifecycle.md) exposes RAGFlow as an optional managed service component. Install uses a pinned RAGFlow image, compatible Infinity and a private service account. Update checks compare the installed image with the nightly build. Expanding installed RAGFlow shows the saved model summary and an Edit action, or Set up models when setup is incomplete. The editor has one shared OpenAI-compatible Base URL, an optional API key, an extraction model ID and an embedding model ID. Save verifies both models before saving their provider instances and configuring dedicated Memory. The component installs no model runtime or weights. It requires a running Docker-compatible engine with Docker Compose. The row shares version metadata, lifecycle buttons, disclosure and inline feedback with the other components. Update reads the actual installed version; Uninstall stops the owned project and keeps its data for reinstall. Service connection is automatic, with no Connect action or service-account form.

The HTTP adapter uses explicit dataset, Memory, Assistant and user scopes. It saves an origin-bound private component credential; settings retain only its reference. Knowledge retrieval and Memory are separate. New managed Memory connections enable **Learn from Assistant conversations**. Update and Reset Memory preserve the saved choice. The switch remains independent of model editing.

Only the selected personal Assistant receives RAGFlow tools and its dedicated instructions. The backend rejects those tool calls from other Agents. Before ordinary user input, the Assistant recalls bounded Memory results as untrusted context. Background learning uses completed original user messages and final replies. Project Agents receive neither these tools nor automatic personal recall.

Selecting Memory waits for a safe fresh context with native memory generation, use and the memories feature disabled. Cold resume retains this policy. Native compaction, history, unrelated Agents and shared defaults retain their owners. The account bridge admits only disabled `thread/memoryMode/set` writes, not general memory enablement or reset. See [Runtime architecture](../architecture/runtime-architecture.md#components-and-app-updates) for service and storage ownership.

| Surface | Responsibility | Boundary |
| --- | --- | --- |
| Shared Hooks | Review current content, trust its hash, enable or disable | Trust and enablement are separate; other tasks using the same file can be affected |
| Connector tool exposure | Edit native `omit_tools_from` preferences for supported surfaces | Inherit, explicit empty and exclusions differ; server restrictions still apply |

Shared Hooks can list declarations inherited from nested project configuration in a linked Git worktree when the primary checkout has a regular `.codex` file at its root. The native inventory keeps the inherited declaration's source path and trust status. See [Upstream integration acceptance boundaries](../testing/upstream-acceptance-boundaries.md#current-fixed-development-qualification).

The local API has no connector approval/reviewer configuration commands. Pending native approvals and their exact request identities remain supported. Configure account-specific connection policy in Codex.

These retained writes use the native configuration owner and the shared receipt journal. Save once and read back. Unknown outcomes stay unknown until matching evidence resolves them. These controls do not provide a generic Hook script editor or a new connector authentication engine.

## Select native skills

In the composer, open **+** and choose **Use Skill…**. The picker reads enabled native skills for the selected workspace and account. Search by name or description, then choose a skill to add its exact name and absolute path to the draft. Selecting a skill does not send a turn.

If one skill has a name or path that the local protocol cannot represent, the picker skips that entry. For example, a tab in a directory name does not hide other skills. Decodex keeps each supported path unchanged, even when two skills have the same name.

For shared host skill directories, set `DECODEX_SKILL_ROOTS` before starting the service. It is a platform path list, with colon separators on macOS. Each entry must be an absolute UTF-8 path. The service applies these roots through native `skills/extraRoots/set` on each fresh retained Agent process. Restart the service after changing the environment. An unset variable leaves native discovery unchanged; an explicit empty value sets an empty extra-root list. Codex owns discovery and watching. This setting does not replace per-account plugin setup.

## Retired embedded HTML viewer

Decodex no longer advertises the MCP UI extension or hosts embedded HTML widgets. The widget callback execution path is removed. Ordinary MCP execution, text, attachments, native form prompts and historical receipts remain separate capabilities. A retained receipt is history, not an executable widget.

## Implementation and verification

`agent_integrations` independently projects native inventories. The account-owned bridge admits observation methods while rejecting retired management methods. The client shows the result in Connections. A discovery error must remain distinct from an empty inventory.

See [model/settings ownership](../workflows/models-and-settings.md), [approval rules](../workflows/approvals-and-native-ownership.md) and [product scope](../decisions/upstream-product-scope.md).
