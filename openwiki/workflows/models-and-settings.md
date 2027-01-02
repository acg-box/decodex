---
type: Reference
title: "Model selection and settings ownership"
description: "Native model, Goal and search settings, source-bound writes and memory observation."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T09:46:59.246Z
sources:
  - id: openwiki-source-8037e2358a2c4f9b2c722a11
    resource: repo://AGENTS.md
  - id: openwiki-source-660e888c9c52a31c6c8dcd72
    resource: repo://apps/decodex-client/src/accounts.rs
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-02d3ae9f81df3d07c13f659c
    resource: repo://apps/decodex-client/src/composer/creation_defaults.rs
  - id: openwiki-source-85bda217d74cf8d41aad24cc
    resource: repo://apps/decodex-client/src/composer/options.rs
  - id: openwiki-source-11409cae9c696b7231e2d37e
    resource: repo://apps/decodex-client/src/composer/options/speed.rs
  - id: openwiki-source-34dff7679c12da4095fcd773
    resource: repo://apps/decodex-client/src/composer/options/speed/rates.rs
  - id: openwiki-source-712aec84cbf36be653d4f0ee
    resource: repo://apps/decodex-client/src/composer/suggestions.rs
  - id: openwiki-source-b1483c83d4b69a58308453be
    resource: repo://apps/decodex-client/src/composer/usage.rs
  - id: openwiki-source-e396f23040ea5ac8ca84986e
    resource: repo://apps/decodex-client/src/composer/voice/preferences.rs
  - id: openwiki-source-6cd357ac4689faa2d8166501
    resource: repo://apps/decodex-client/src/islands/status.rs
  - id: openwiki-source-a36a5dec1722b98088801a8a
    resource: repo://apps/decodex-client/src/requests/forms.rs
  - id: openwiki-source-0065b7ba52ef388a466ae5a2
    resource: repo://apps/decodex-client/src/settings.rs
  - id: openwiki-source-db677a1a49d79aa582cd4f1f
    resource: repo://apps/decodex-client/src/settings/agents.rs
  - id: openwiki-source-a1a8ee0986fb229c02750b56
    resource: repo://apps/decodex-client/src/settings/appearance.rs
  - id: openwiki-source-85be06543fe6608d138fce3b
    resource: repo://apps/decodex-client/src/settings/components.rs
  - id: openwiki-source-5943824c572191e1173db2d0
    resource: repo://apps/decodex-client/src/settings/diagnostics.rs
  - id: openwiki-source-1331fe651a07e4582a41e69c
    resource: repo://apps/decodex-client/src/settings/general.rs
  - id: openwiki-source-f1814041f71d2891eea4256e
    resource: repo://apps/decodex-client/src/settings/memory.rs
  - id: openwiki-source-3fefe234b7f5f5178979b504
    resource: repo://apps/decodex-client/src/settings/models.rs
  - id: openwiki-source-7c9a04d7fd7bd2ea43bed14c
    resource: repo://apps/decodex-client/src/settings/reasoning.rs
  - id: openwiki-source-d37bbd710dfcf123ed91af8d
    resource: repo://apps/decodex-client/src/settings/recaps.rs
  - id: openwiki-source-96cbf7f877d70458d5aaa446
    resource: repo://apps/decodex-client/src/settings/research.rs
  - id: openwiki-source-2048a7c98ac2a88b4366b88b
    resource: repo://apps/decodex-client/src/settings/shortcuts.rs
  - id: openwiki-source-10516289c521e749d100e8c4
    resource: repo://apps/decodex-client/src/settings/updates.rs
  - id: openwiki-source-802da11858733f8575cc8ecf
    resource: repo://apps/decodex-client/src/startup.rs
  - id: openwiki-source-a11ce5a0ea72d45f43e8ab7f
    resource: repo://apps/decodex-client/src/tabs/memory.rs
  - id: openwiki-source-633426c21cddfc21a460d82c
    resource: repo://apps/decodex-client/src/tabs/options.rs
  - id: openwiki-source-b032e47ce96e8ebdaa9da888
    resource: repo://apps/decodex-client/src/timeline/metrics.rs
  - id: openwiki-source-2c3d8796cca8357bf6d0be34
    resource: repo://apps/decodex-client/src/work/exchanges.rs
  - id: openwiki-source-86484951f673922b6bf72d8a
    resource: repo://apps/decodex-client/src/work/overview/inspector.rs
  - id: openwiki-source-3c793186ffb048f2ac143ef8
    resource: repo://apps/decodex-client/src/work/usage.rs
  - id: openwiki-source-d569fad38b6d7da93f10dc87
    resource: repo://apps/decodex-client/src/workspace.rs
  - id: openwiki-source-dd3d9c6f06aeda0d6934e766
    resource: repo://apps/decodex-components/src/ragflow_service.rs
  - id: openwiki-source-7dcbb082d2502f1ec4386c39
    resource: repo://automations/upstream/prompts/maintainer.md
  - id: openwiki-source-8b67a68a7ef89772aa8180d1
    resource: repo://automations/upstream/README.md
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-ce544b0e849ab01b45307c54
    resource: repo://packages/decodex-codex/src/app_server_client/context_preferences.rs
  - id: openwiki-source-8bd4795ab2a9a60d85c8d4e2
    resource: repo://packages/decodex-codex/src/app_server_client/goals.rs
  - id: openwiki-source-02891e5cb8fe59bcce91b6c5
    resource: repo://packages/decodex-codex/src/app_server_client/provider_recovery.rs
  - id: openwiki-source-50340b12298a2d68e835490a
    resource: repo://packages/decodex-codex/src/app_server_client/search_preferences.rs
  - id: openwiki-source-61cfdb6890a10e982b751b98
    resource: repo://packages/decodex-codex/src/app_server_client/server_requests.rs
  - id: openwiki-source-b5bcd4929a8d240e90c88624
    resource: repo://packages/decodex-codex/src/app_server_client/thread_fork.rs
  - id: openwiki-source-ab4a99d8a6394b8ff5ecebae
    resource: repo://packages/decodex-codex/src/app_server_client/thread_model_selection.rs
  - id: openwiki-source-6d0adcb5a8e9c47aa0755b5a
    resource: repo://packages/decodex-codex/src/conversation.rs
  - id: openwiki-source-47730245223cca23a023f914
    resource: repo://packages/decodex-core/src/assistant.rs
  - id: openwiki-source-14c689e3eea99a411cf50ccb
    resource: repo://packages/decodex-database/schema.sql
  - id: openwiki-source-311302706dd3a6eca6d513a0
    resource: repo://packages/decodex-database/src/agent_cost_observations.rs
  - id: openwiki-source-f481660441a21bcc4441f1b8
    resource: repo://packages/decodex-database/src/assistant.rs
  - id: openwiki-source-a90280daff1d04ccd5025fd5
    resource: repo://packages/decodex-protocol/src/desktop_drafts.rs
  - id: openwiki-source-fcaf16fe3cd805fbbe7247ae
    resource: repo://packages/decodex-protocol/src/model_catalog.rs
  - id: openwiki-source-f13f12365e46286a9e5c1363
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_child_model_tests.rs
  - id: openwiki-source-52ba125d438b8fd5dbd05320
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_fork_tests.rs
  - id: openwiki-source-dabe8a049976ccbcacf7a508
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_image_storage_tests.rs
  - id: openwiki-source-6e8e667256ce102632fb0931
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_live_model_tests.rs
  - id: openwiki-source-c2b5993e1b677ad7da9e33f4
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_mcp_output_tests.rs
  - id: openwiki-source-091d1200454187567e826832
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_project_work_tests.rs
  - id: openwiki-source-3961236414810425de5a7e71
    resource: repo://packages/decodex-runtime/src/account_launch/process_native_control_tests.rs
  - id: openwiki-source-a0ce3a835c15c1381f204d11
    resource: repo://packages/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-071d849ca8dd0d63b373cfd9
    resource: repo://packages/decodex-runtime/src/agent_api_pricing.rs
  - id: openwiki-source-373036e4418ed496f58f297e
    resource: repo://packages/decodex-runtime/src/agent_api_pricing/estimate.rs
  - id: openwiki-source-44315856c019a5439d4b7dca
    resource: repo://packages/decodex-runtime/src/agent_api_pricing/official-prices.json
  - id: openwiki-source-b603fb7b089efb3f6e1dda6c
    resource: repo://packages/decodex-runtime/src/agent_api_pricing/official-rates.json
  - id: openwiki-source-d4bcfe4f37f757fdc6761e7e
    resource: repo://packages/decodex-runtime/src/agent_api_pricing/speed.rs
  - id: openwiki-source-3ff397c13138a34bc6da3b3c
    resource: repo://packages/decodex-runtime/src/agent_capabilities.rs
  - id: openwiki-source-bb5257de7915f0d5811a3668
    resource: repo://packages/decodex-runtime/src/agent_host.rs
  - id: openwiki-source-7630716de9053aae8a2a29b7
    resource: repo://packages/decodex-runtime/src/agent_initial_settings.rs
  - id: openwiki-source-e8894cfbeb0cc8a842f17fa5
    resource: repo://packages/decodex-runtime/src/agent_live_settings.rs
  - id: openwiki-source-9b243acd594248d973573b79
    resource: repo://packages/decodex-runtime/src/agent_memory.rs
  - id: openwiki-source-94593192567fd048e5c7be59
    resource: repo://packages/decodex-runtime/src/agent_model_recovery.rs
  - id: openwiki-source-0d586eb99dcdda47c7c8f4bc
    resource: repo://packages/decodex-runtime/src/agent_model_settings.rs
  - id: openwiki-source-99b981af7fe94ee35f672152
    resource: repo://packages/decodex-runtime/src/agent_native_goal.rs
  - id: openwiki-source-28588acfd35271f8c19f51eb
    resource: repo://packages/decodex-runtime/src/agent_permissions.rs
  - id: openwiki-source-b2aff0b14e3ad34177874a56
    resource: repo://packages/decodex-runtime/src/agent_sample_host.rs
  - id: openwiki-source-5b404d92c894a70bca120901
    resource: repo://packages/decodex-runtime/src/agent_sample_loading_tests.rs
  - id: openwiki-source-e98755bd6feb0f5143b29272
    resource: repo://packages/decodex-runtime/src/agent_search_settings.rs
  - id: openwiki-source-158d4365d19d96b54e745f1d
    resource: repo://packages/decodex-runtime/src/agent_voice_presentation.rs
  - id: openwiki-source-b6c7e1ff59c73b0e854405e3
    resource: repo://packages/decodex-runtime/src/agent.rs
  - id: openwiki-source-1980c27cade944e9e6241eea
    resource: repo://packages/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-29f4cda1fb00d446787d29b4
    resource: repo://packages/decodex-runtime/src/agent/grok.rs
  - id: openwiki-source-bdfe890816e2b13b8abd9ba5
    resource: repo://packages/decodex-runtime/src/agent/grok/acp.rs
  - id: openwiki-source-8f3daab07d3956b4e6161a8c
    resource: repo://packages/decodex-runtime/src/agent/grok/models.rs
  - id: openwiki-source-a79e93538806e47a13a8223a
    resource: repo://packages/decodex-runtime/src/agent/grok/tests.rs
  - id: openwiki-source-92e8cf8eace18b82cd2a9f4f
    resource: repo://packages/decodex-runtime/src/agent/image_generation.rs
  - id: openwiki-source-1c3e78f5cdba8ad344e3d4da
    resource: repo://packages/decodex-runtime/src/agent/managed_tools.rs
  - id: openwiki-source-27d68226c8a805dd08e87d34
    resource: repo://packages/decodex-runtime/src/agent/tests/native_agent_wake.rs
  - id: openwiki-source-e11acbcf82a1b8651941e4e3
    resource: repo://packages/decodex-runtime/src/agent/tests/native_session_settings.rs
  - id: openwiki-source-28e68552fc66a6be42fce693
    resource: repo://packages/decodex-runtime/src/agent/turn_execution.rs
  - id: openwiki-source-19ebe537abb8a57fe49cf7f7
    resource: repo://packages/decodex-runtime/src/application.rs
  - id: openwiki-source-215e2b7e6126154674386b68
    resource: repo://packages/decodex-runtime/src/conversation/model_catalog.rs
  - id: openwiki-source-af59331de188e4c4b526e374
    resource: repo://packages/decodex-runtime/src/ragflow.rs
  - id: openwiki-source-c327078424ec62e8ce675c00
    resource: repo://packages/decodex-runtime/tests/native_qualification/large_catalog.py
  - id: openwiki-source-fe780f25520bca49b8c47a09
    resource: repo://packages/decodex-runtime/tests/native_qualification/thread_settings.py
  - id: openwiki-source-8fe6f1557e5d45d88b34bd0a
    resource: repo://scripts/macos/generate_workspace_symbols.swift
generated: { by: "codex", at: "2027-01-02T08:42:49.159Z" }
---

# Model selection and settings ownership

## One native settings owner

Codex owns the effective model catalog, task configuration, provider admission and execution settings. Decodex reads and presents these values through a retained connection. Catalog, directory, account, process and task identity belong to the observation. Absent native reasoning and service-tier values can mean unknown or inherited; metadata reads must not silently turn them into explicit overrides. A conversation with no reported model uses the startup model policy described below. Current local execution settings carry one exact `service_tier`, with no duplicate `fast` flag. A new-conversation draft includes explicit creation intent; every submitted ordinary turn includes its overrides object.

## Grok contributions on macOS

Use **Settings > Accounts** for Grok Build sign-in and weekly usage.
**Settings > Models** reads model choices separately. Opening the model
list does not create a session or require a usage report.

- **Codex** controls the current chat, default speed and reasoning slider.
- **Grok** controls new [Assistant contributions](../decisions/assistant-lifecycle.md#ask-grok-for-a-contribution).
  A follow-up uses the original Grok session and settings. The composer
  still controls Codex. Changing a Grok setting leaves the Codex thread open.
- Select a Grok model first. Switching models loads its defaults. Reasoning
  and speed appear only when the model has more than one choice.
  Select the values marked **Default** to follow Grok Build.

Grok Build advertises its catalog in `_meta.modelState` during ACP
initialization. Show first-party `grok-` models with the `grok-build-plan`
type. Exclude automatic routing and third-party models. Before sending, use
`session/set_config_option` for changes to `model`, `reasoning_effort` and
`fast`. Read each response and verify all selected values. If the requested
combination is unavailable, stop before the prompt.

## Retained choices

| Control | Scope |
| --- | --- |
| Saved task model | Future turns of the selected task; does not rewrite global defaults |
| Live model/reasoning | Later steps of the exact active turn when the installed native capability supports it |
| Session settings confirmation | Reasoning effort and Subagent concurrency offered by Codex for the current native session |
| Subagent speed | One native Multi-Agent V2 spawn when the call specifies a supported tier |
| Exact model ID, effort and service tier | Explicit execution intent, with native validation and inherited settings preserved |
| Ordinary model fallback | A retained automatic policy for an idle task after current recovery evidence; it does not replay input |
| Permissions | Composer shield: Ask for approval, Approve for me, Full access or Read-only for the selected conversation |
| New-conversation defaults | Settings > Agents for permissions and Settings > Models > Codex for speed |
| Speed | Model menu for all available speeds. |
| Review Details | Global optional bounded private reviewer output and lifecycle observations |

## Find the retained switches

From top to bottom, the Settings sidebar lists **General**, **Accounts**, **Models**, **Agents**, **Appearance**, **Shortcuts**, **Components** and **Diagnostics**. The content column is up to 620 points wide and uses compact Settings typography. General groups the app version and Check for updates under Updates; there is no separate Updates page. Sparkle retains the application update flow. Related preferences share a quiet bordered panel under a distinct section heading. Names, values and supporting explanations have separate text roles. Accounts uses one card per account, with identity and actions above the quota meters. See [Accounts and routing](../operations/accounts-and-routing.md#account-rows-and-details). Add account and model verification use the shared primary button. Component rows retain complete reported versions, including original prefixes, punctuation, build information and commit suffixes. Help text explains a choice, scope, cost, data effect, compatibility limit or recovery action. Self-explanatory controls avoid duplicate captions. Component, MCP and Diagnostics details use inset content with distinct headings, normal control text and secondary guidance. Local notices, warnings and errors share one compact inset row with an icon and quiet tone fill. Text, icons and recovery buttons align vertically at the center. Recovery buttons stay with the affected message. If Codex setup fails, a short message directs you to the setup details. Expand Codex to inspect the original error and the available component action.

Open **Shortcuts** to change application bindings or look up macOS editing commands. The macOS list is read-only. In the composer, Return or Command-Return sends the message. Shift-Return, Option-Return and Control-Return insert a line break. Option-Tab inserts a tab. Tab accepts an available suggestion. Finish an active input method composition before sending.

During a recheck, Diagnostics keeps the previous report visible and disables copying until the check finishes. When the service is online and checks are healthy, the Diagnostics status panel shows a single **Service connection** row with **Online**. In other states, it also shows the check status and any recovery information. When a report is available, **Codex capabilities**, **Local services**, **Optional features** and **Agent process** show their results directly, in that order. **Versions and identity** follows these sections and shows app information before the first report. Each section heading sits above its panel and aligns with the panel’s left edge. When a process sample is available, **Agent process** lists **Process ID**, **Resident memory** and **Physical footprint** in separate rows with right-aligned values. If an older service returns only placeholders for Codex checks, those rows show **Unavailable** with one shared explanation. Restart Decodex with the updated service, then select **Run checks** again.

Startup checks Codex App Server. If the runtime is missing, use the setup action to install it. **Settings > Components** shows the installed Codex release number, including the Alpha suffix when present. An isolated client shows the required version instead. **Reinstall** restores the same package. Update Decodex to change the Codex version.

In the default profile, opening **Components** checks local components in the background. Each result appears beside the component name. A version confirms an installation. A running RAGFlow process does not confirm that an import is searchable. Pro Research reports a missing setup step or an unconfirmed connection when applicable. A slow initial check animates the refresh icon in the page header. The list keeps the last result during a refresh so that you can read or expand a row while the check runs. The collapsed header also reports the version and check progress to macOS accessibility tools.

Use the page refresh icon to check available components together. Expand a row to refresh only that component. Refresh skips active operations and preserves edits and pending confirmations in RAGFlow. Errors appear below the affected header.

Install EGM, Archify or RAGFlow in **Components** when needed. These optional components do not block ordinary chat.

In **Settings > Agents > Conversations**, choose **Default permissions** for a new draft. An explicit shield choice for a draft takes priority over later changes to the default. In **Settings > Models > Codex**, **Current chat** uses the same selection as the composer. **Default speed** provides Standard, Fast and Ultrafast choices. The active model determines which choices are available for a turn.

Appearance uses one page scroll area for all theme previews. Preview cards wrap to fit the available width and can truncate long names. Each theme has a light and dark palette. Selecting a theme keeps the selected **Color scheme**. **System** follows your Mac’s appearance.

In **Appearance > Materials**, choose **Thin**, **Classic Glass** or **Liquid Glass** independently for the window, input bar and [overlays](../architecture/design-language.md#hover-content-and-surfaces). Menu bar cards offer **Thin** and **Liquid Glass**.

Choose the **style** below each material when variants are available. In narrow windows, use the menu in place of the segmented control. Thin uses a solid theme background on the main window. With Classic Glass, choose **Frosted** for full blur or **Soft** to let more of the background through. The text and controls keep their opacity. Liquid Glass offers **Regular** and **Clear** on the window, overlays and menu bar. The input bar uses regular Liquid Glass.

With **Window material** set to **Liquid Glass**, use **Window tint** to adjust the strength of the current theme color. Choose **0%** for native glass alone. Changes appear as you drag. The app saves the percentage when you release the slider. See [window glass and tint](../architecture/design-language.md#hover-content-and-surfaces) for the difference between Regular and Clear.

Use Escape, Command-W or a click outside the Settings overlay to close it and return to the workspace. Escape dismisses the active control first. If a Reset Card shows a confirmation countdown, Escape cancels the selection and leaves Settings open. It cannot cancel an operation already sent to the service.

The Permissions menu shows each mode and its scope. Check the selected mode before sending the first text or starting Live.

| Control | Location |
| --- | --- |
| Background compaction | Settings > Agents > Context defaults |
| Retain marked tool outputs | Settings > Agents > Context defaults |
| Cached MCP catalog, one switch per configured server | Settings > Agents > Context defaults |
| Next-message suggestions | Settings > Agents > Assistance |
| Quiet mode, the bell count and optional Agent questions | Settings > General > Notifications (see [Decisions and deliveries](../architecture/desktop-workspace.md#decisions-and-deliveries)) |
| Automatic task recaps | Settings > General > Background |
| Choose or test the microphone | Settings > General > Audio |
| App version and application updates | Settings > General > Updates |
| Permissions and speed for new Agents | Settings > Agents |
| Assistant speed access | Settings > Agents > Assistant |
| Speed instruction for one new Subagent | Composer + > Subagent speed… or Overview > Agent messages > Subagent speed… |
| Conversation model, Web search, memory, read status and Goal | Conversation settings |
| Codex App Server and optional components | Settings > Components |

**Test microphone** shows the selected input’s level on your Mac. See [Subscription voice](../integrations/subscription-voice.md#ui-and-verification) for device selection, permission and test controls.

Open Settings > Agents after selecting a connected Agent. The native section reads through that Agent's account and project. It uses the same controls and native configuration as Agent preferences > Context defaults. Saved user values and effective project values remain separate; project or managed policy can override a saved choice. Saving does not restart loaded conversations. Decodex keeps no second copy of these native preferences.

For background compaction and retention of marked tool outputs, an omitted effective value uses the matching native feature's `defaultEnabled` value. An explicit effective setting takes priority. The catalog's `enabled` value can reflect another working directory, so it is not the requested project's override. An absent saved user preference stays absent until an explicit edit.

The cached-catalog switch writes only `startup_readiness` for an existing user-configured MCP server: on selects `catalog`, and off selects `connection`. Native Codex owns the cache and tool connection. A missing or invalid cache keeps normal discovery; a tool call still needs the live connection. Configure project-only and plugin servers in Codex.

Open **Tool catalog cache** to see individual servers. Expanding this section does not modify the configuration. A server still needs a live connection to run a tool.

Menu-bar visibility and automatic task recaps are App-local preferences. The service owns quota activation settings. No service snapshot imports a second copy of menu-bar or recap state.

[Next-message suggestions](conversations-and-recovery.md#next-message-suggestions) are on by default. Turn off the switch to stop future automatic requests. A suggestion can fill the draft. You choose when to send it.

Opening saved history only checks for a cached sample. When a request is necessary, the service verifies the exact source before `thread/sample`. It can load an eligible dormant source with `thread/resume` without adding input or changing settings. It skips an unloaded active native goal because resume can continue that goal. The native sampling interface requires a loaded persistent root. A result for a previous source cannot supply a draft for the new one.

See [interface geometry and motion](../architecture/design-language.md) for shared suggestion wrapping, unknown-model display and activity-surface rules.

The [retained settings evidence](../../automations/upstream/retained-evidence.json) separates the 23 targeted checks, 12 incidental unit checks and exact-artifact configuration roundtrip from installed-app acceptance. The remaining manual proposals are outside this settings audit.

## Generated image delivery

Specify the destination when you need a saved file. State whether the Agent may replace an existing file. Check the reported path before you rely on it. Decodex delegates image delivery to Codex and adds no skill instructions for this operation.

Codex controls the original file. Its default location is under Codex home. Decodex leaves existing Codex settings in place. If you configured `tools.image_generation.storage` as `workspace`, Codex uses `generated_images` in the executor's working folder. That folder can differ from the project root. If a read-only folder blocks the write, the image can remain in chat without a file in either location. See [image details](conversations-and-recovery.md#read-state-and-exact-item-details).

## Confirm a session settings change

When `config_tools` is enabled in Codex, the model can ask to change reasoning effort or the limit for concurrent Subagents in this conversation. Review the request before accepting it. The service limits a recognized form to the current session. Decline or cancel a request with no supported fields.

The [earlier signed runtime test](https://github.com/acg-box/decodex/blob/a623cb0abfdad0df2157d37588f098d3194535eb/automations/upstream/qualification.json#agent_tool_integration) proposes High reasoning effort and four concurrent Subagents. It changes the form to Low and five, verifies both effective values in the same session, and checks that the configuration file is unchanged.

## Writes and recovery

A review binds the displayed source and current settings to an explicit action. Save once, record the outcome and read back. An acknowledgment can mean queued configuration rather than effective execution state. Another native publication can invalidate a review even if displayed values match.

Shared native configuration writes retain file/version identity and arbitration. Historical model journals remain readable; old unresolved records are not converted into successful modern operations or replayed through a second writer. Queued user execution choices must not be overwritten by an unrelated settings edit.

Cold resume inherits the saved native thread settings without reapplying creation settings. A model-only update preserves the native tier, provider and collaboration settings. The reusable qualification probe checks that the saved service tier and summary setting survive changed global defaults in both legacy and paginated thread modes. The probe also checks acknowledged approval, reviewer and read-only permission recovery despite stale turn context during fork and cold resume in both history modes. Each recovery case makes one inference request and does not replay the saved turn. This evidence applies to the selected qualified artifact; it does not establish installed-app acceptance. See [saved settings and diagnostic storage](../testing/upstream-acceptance-boundaries.md#saved-settings-and-diagnostic-storage) for the commands and limits.

Ordinary forks and Side chats read the current native source settings before creation. They pass the reported model, reasoning effort and service tier, including an explicit default tier, so an older creation default cannot replace the selected model. The existing fork bridge permits only these bounded settings overrides. An explicit current-provider recovery fork omits the source model and effort overrides and uses the target provider defaults. Native Codex validates the resulting configuration.

An exact native provider mismatch is shown with the source and current provider identities. The user can [create a branch on the current provider](conversations-and-recovery.md#continue-after-a-provider-change) through the existing fork review. A fresh native configuration check guards that write; it neither changes global settings nor resumes or sends input automatically.

Plugin installation and selection are configured in Codex. Maintenance of the current model controls does not authorize a new editor for every upstream setting.

Settings uses 11.5-point labels and control text, 10.5-point help, 12-point section headings and 14-point page titles.

In **Accounts**, the arrows change the shared Codex sign-in. Decodex account routing and the order of enabled accounts are separate. **Show emails** and **Add account** appear in the account toolbar. Select the account name to see activity and [Reset Cards](../operations/reset-cards.md).

Context defaults shows a quiet connection explanation before a conversation has a native binding. It does not issue a doomed read or show a Retry warning in that state. Once connected, a read failure uses one setting row with its explanation and adjacent Retry action.

The composer measures the model and reasoning text at the current font scale. It can collapse the control to preserve space for primary actions in a narrow column.

## Model catalog and startup

The client reads the catalog when the selected source changes. It discards replies from an earlier source. Codex owns the online catalog and its cache. Decodex uses the same five-minute freshness period for a populated menu.

On a connection that supports `model/list/changed`, Codex can signal a change before five minutes pass. The notification identifies the provider. It contains no choices. The next workspace snapshot carries the connection's new catalog revision. The composer reads the current catalog again from the first page with hidden models excluded. For example, a new reasoning option can appear while you draft a report. The refresh does not send the draft or change your model selection.

If the catalog expires while the menu is open and the window has focus, the client reads it again. Otherwise, the next menu opening or return to the window checks for expiry. A fresh catalog needs no extra read. This also works with Codex versions that lack the notification. If the list is unavailable, the focused window retries after 5, 15, 30 and 60 seconds, then every five minutes. A successful read resets the retry interval.

The composer keeps the known model during a refresh. When the same draft changes accounts, the disabled button keeps its caption while Codex loads the new choices. This prevents a layout shift without reusing the previous account's capabilities. **Retry** refreshes the open menu in place. Before the first observation it shows **Loading models…**. If the first list is empty or the new thread's settings have not arrived, it retries once after 300 milliseconds. A provider refusal takes precedence. **Models unavailable** opens a menu with **Retry** and a reminder to check the working folder and account. **Choose model** opens available choices when there is no selection.

See the [composer](../../apps/decodex-client/src/composer/options.rs), [usage refresh](../operations/accounts-and-routing.md#usage-refresh) and [upgrade checks](../testing/upstream-acceptance-boundaries.md#usage-and-model-refresh).

An idle Assistant without a native thread uses the existing initial model-catalog query. Its local Agent record does not imply a running Codex connection. Without an explicit account, the initial query can use the retained Agent connection. Check its generation, account revision and working directory before accepting the result. The first assignment waits up to ten seconds for a concurrent catalog read to release the lock.

The desktop remembers the most recently selected or submitted model, reasoning level and speed as one group in host-local session preferences. Reading metadata or opening an old conversation does not change this group. A new conversation uses its own draft choices first, then the remembered group, then native defaults. Without a remembered model, it uses the current native catalog default. The catalog default comes from native `isDefault` metadata. The desktop does not guess a release from model names. Native configuration supplies a fallback when the provider reports no catalog default. These preferences do not rewrite native global configuration or a supported retained conversation's saved settings. Existing windows and drafts keep their own choices.

### Choose reasoning levels

Open the model button to see the full scrollable catalog. Use Up Arrow and Down Arrow to browse without changing the model. Press Return to select the focused model. The list has one Tab stop. When the reasoning slider is available, press Tab to reach it and use Left Arrow or Right Arrow to change the level.

Each slider uses the same tick marks and shows the level in the heading. This keeps long names readable even when a model offers seven levels. Drag the thumb to preview a level. The thumb and fill follow the pointer continuously. Release to select the nearest level. A click or an arrow key moves to a whole level.

Hover over a stop to preview it in the **Reasoning** row. For example, **Medium → Persistent** means Medium is still active. The highlighted stop shows what a click will select. This keeps the list and the input bar visible. Moving between stops updates the preview immediately after the first short delay. Leaving the track or changing the level clears it.

The slider follows the levels and order that the selected model returns. The model button's accessible name includes the effective reasoning level when shown. Persistent is a regular stop when the provider offers it. Do not infer it from a model name, account plan or app version.

Open **Settings > Models > Codex > Reasoning slider**. The button shows the number of selected levels. The menu lists all advertised levels and selects all of them by default. Check or clear several levels without reopening the menu. This preference applies to this Mac. Select the last hidden level again to include all current and future levels. The slider follows the order and availability reported by the current model. If none of your preferred levels match, the slider shows the model's supported levels without changing your preferences.

Opening a conversation preserves its actual level. If you hid that level, the slider temporarily includes it in its native position. Choosing a visible alternative removes that extra stop. This does not change the saved filter or the levels used by Option-R. A model change keeps a supported level. If the requested stop is unavailable, the picker shows the fallback. Prefer the new model's default. If the user selected a visible stop and hid the new default, use the first visible stop the new model supports. If there is no match, keep the model default.

Switching back before sending restores a requested level or speed when the model supports it again. Selecting another level or speed replaces that request. Only the effective choices go to Codex.

A Live call can exist before the first text message. Do not assume that a voice record supplies the effective text model. Review the model and permissions before sending.

When the selected native thread changes, Decodex reloads its settings. Existing conversations use their own native settings. Opening one does not update the recent-model preference.

## Unavailable models and speed

When a complete native catalog omits the selected model or gives it a retirement deadline that has passed, Decodex uses that catalog's explicit current default. This applies to new Agent settings, new Agents in an existing shared process, and loaded idle Agent recovery. Shared process configuration stays unchanged. An upgrade suggestion, an unsuccessful catalog read, an empty catalog or an account quota response alone does not establish model removal. A supported selected model stays selected.

Recovery uses the existing source-bound settings journal and publication readback. It preserves compatible effort and service-tier choices, does not change provider or permission ownership, and does not replay input. Active turns keep their current execution. A native session that cannot be loaded remains outside this retirement check.

Open the model menu to choose a speed for the next message. The menu lists Standard and the alternatives that Codex offers for this model. It hides the control when there is no alternative. Opening the menu leaves the draft unchanged.

The composer shows one lightning bolt for Fast and two overlapping bolts for Ultrafast in the theme accent color. Align the leading edges of the visible bolts in the same icon slot. This keeps the gap after the reasoning level constant when you switch speeds. Keep the model name and the start of the reasoning label in place when a shortcut changes either setting. Only the trailing edge of the button moves to fit the content. This keeps the permissions button close to short labels.

In the composer, press **Option-R** to cycle through the visible reasoning levels or **Option-F** to cycle through available speeds. Each shortcut returns to the first choice after the last one. Reassign **Cycle reasoning level** or **Cycle speed** in **Settings > Shortcuts**. These shortcuts let you make a change without opening the menu.

Read **Speed** and **Usage** together above the speed choices. Both compare the selected tier with Standard on the same model. Speed refers to token generation. Usage compares the normal included allowance rates. Temporary offers and plan discounts do not change this comparison because the account can change before dispatch. Keep multipliers off the choices and composer button to prevent confusion. When the credit rate differs, hover over Usage to check it. The default speed setting uses the same data.

Use an explicit speed ratio from the selected tier description in `model/list`. The [Codex protocol](https://github.com/openai/codex/blob/966b4b198f0ab6743ef3b98460abec5cd198d910/codex-rs/app-server-protocol/src/protocol/v2/model.rs#L110-L114) supplies a description but no numeric speed field. For a documented [Ultrafast limit](https://learn.chatgpt.com/docs/agent-configuration/speed), keep the words **up to**. Read the [usage multipliers](https://learn.chatgpt.com/docs/pricing#speed-multipliers) separately. Keep the native qualifier when a description gives a limit. An unrecognized numeric description suppresses the fallback speed because it might contradict the published limit. Omit a value if the available data cannot establish it.

On a successful model catalog read, the service adds display values only to tiers that Codex returned. It uses the last valid cache or the [bundled table](../../packages/decodex-runtime/src/agent_api_pricing/official-rates.json). When the data is six hours old, the shared price cache requests both official pages in the background. The next catalog read can use the result. This keeps display rates current without a client release or a CI relay. API token prices keep their separate daily interval.

Accept numeric changes only in the reviewed rows and conditions. If either page fails or the terms change, retain the last valid values and retry on demand after one hour. The [upstream maintainer](../operations/codex-upstream-autopilot.md#qualify-the-daily-alpha) checks the same parser and reviews changes to models, base credit rates and speed limits.

An unsupported speed uses the selected model's advertised default service tier, or Standard when no usable tier default is reported. A supported saved speed stays selected. The next message writes the replacement as both the thread preference and the per-turn speed. The desktop keeps that replacement after acceptance so an older observation cannot restore the removed speed. A missing catalog does not justify replacement.

The `retained_model_retirement_defaults` record in the [stable contract catalog](../../automations/upstream/retained-contracts.json) preserves the behavior, regression groups and original qualification limits. The fixtures cover native-default selection, future or absent deadlines, missing defaults, source changes, draft preservation and no replay. Their original local qualification does not establish a real retired provider model or installed application. Current focused tests also cover catalog removal, remembered groups, old-window isolation and default-speed persistence.

## Guardian and helper settings

The composer shield and Settings > Agents use the same permission presets. Settings defines creation defaults; the shield reads and changes the selected conversation through native permission selection. Native children inherit their parent settings. Independent conversations retain their own choices. Active turns and pending human approvals keep native ownership. Global Guardian only controls optional Review Details. Live model/reasoning controls remain source-bound native edits. Speed stays in the model menu.

Full Access is a native permission choice, not a Guardian mode. Turning optional Review Details off stops new observation; it does not approve pending actions or remove native enforcement. See [approvals](approvals-and-native-ownership.md).

Native model metadata and configuration select V1 or V2 helper behavior. The selected artifact can choose V2 even when its feature flag is false. The synthetic native matrix uses V2 `gpt-5.6-sol` and V1 `gpt-5.6-luna`, both at Medium; neither requires Ultra. V2 idle-owner continuation and V1 native wait remain native execution. A selected effort level alone is not proof of better orchestration or model judgment.

An eligible native V2 `spawn_agent` call can select a service tier for the Subagent it creates. Omitting the tier lets the Subagent inherit its parent's tier. Native Codex validates the choice. The loopback fixture observes the explicit tier on one Subagent's request and the parent's tier on the root and a sibling without an explicit tier.

From a conversation with an available composer, open **+ > Subagent speed…** in the composer or press Command-B and choose **Agent messages > Subagent speed…** in **Overview** when Agent messages is available. Choose **Add Standard instruction**, **Add Fast instruction** or **Add Ultrafast instruction**. Fast and Ultrafast are offered when the selected model supports them. The action adds editable text to your current draft for one new Subagent. The instruction requests the tier only when `spawn_agent` supports it. Otherwise it asks Codex to omit `service_tier` so the child inherits the parent’s speed. The model menu alone cannot establish whether the tool accepts a separate tier. Review the instruction, add the Subagent's task, and send when ready. Adding the instruction sends no message and does not change a running Subagent.

To let the personal Assistant select a speed for eligible later conversation turns, [set up Assistant speed access](../decisions/assistant-lifecycle.md#delegate-conversation-speed).

## Native Goal editing

The Goal panel reads and edits the Goal attached to the exact owned native thread. A new Goal requires an objective and an explicit start or pause choice. An edit can keep, set or reset its token budget and can explicitly change status. Native policy enforces the allowed budget and status transition. Decodex does not create a second persistent Goal engine.

The reviewed source, thread and Goal identity must still match before a write. Long objectives use a native objective attachment instead of silently truncating the submitted objective. Display truncation is marked separately. An uncertain save requires a fresh native read; it is not permission to repeat the mutation.

**Side chat** keeps the source provider even when the configured default changes. It starts without a copied native Goal and leaves the source Goal unchanged. Creating or opening the branch sends no input. Continue it with a separate explicit message, or use its normal Goal controls after selecting that branch. The original branch qualification checks ordinary forks in both history modes, attached creation in paginated history and explicit native rejection of legacy attachment. It checks restart separately and does not certify the installed desktop. The retained saved-provider and both-history-mode fork regressions keep their original artifact limits. Native cold resume and input keep the saved configured provider after the default changes. New conversations use the new default. The separate explicit current-provider recovery action still requires an actual structured native refusal. HumanCommand support is user-deferred in [issue 2585](https://github.com/acg-box/decodex/issues/2585), remains unsupported, and is not daily implementation debt. See [conversation branches](conversations-and-recovery.md#edit-or-branch-at-an-earlier-input).

## Search defaults and memory observation

The search control shows the saved user preference separately from the effective project default. Supported native modes include disabled, cached, indexed and live, subject to current native requirements. Saving writes only `web_search` against the reviewed native file version, with no user-config reload. It does not restart, resume or fork an existing conversation to force the new default into its loaded settings.

Memory availability comes from the native feature observation. A capability flag is not a separate Decodex memory database or a retention policy. The implemented [Assistant lifecycle](../decisions/assistant-lifecycle.md) adds optional RAGFlow retrieval and Memory through Settings > Components. Select **Install** to prepare RAGFlow nightly and compatible Infinity in a private Docker Compose project. Component operations check the running Docker-compatible engine and Docker Compose before installation effects. Unavailable prerequisites produce a shared inline notice; the App does not install or launch a container runtime or provide an installation guide. Decodex configures the service account automatically. After successful installation, the model form opens automatically if no model settings are saved. Expand **RAGFlow** to read the saved model summary, then select **Edit** to change it. The four-field editor has one shared OpenAI-compatible **Base URL**, an **API key (optional)**, an **Extraction model** ID and an **Embedding model** ID. Both models use the shared connection. **Save** verifies both choices before updating their provider instances and initializes dedicated Memory automatically. No model runtime or model weights are installed. The component shares its version row and lifecycle controls with the other components. It reports the installed nightly version and offers **Update** and **Uninstall**. Service connection and its internal credential are automatic, with no Connect action. The model API key stays private and is left blank in a later edit; a blank field retains the saved extraction connection key only while the shared Base URL is unchanged. Loopback host names are translated for the container while the displayed URL stays unchanged. A Memory with messages retains its embedding model and endpoint to preserve the saved index.

The RAGFlow status light distinguishes installed service from configured Assistant Memory even when collapsed. The row has no repeated status caption. Container recovery guidance stays inside its expanded details, and there is no separate release-channel row. The saved **Models** summary aligns the Base URL, model IDs and API key status without exposing the key. **Edit** remains available after Save. The editor places the shared connection fields above the two model IDs. Labels sit above 24-point inputs in normal control text. Empty required fields disable submission. Complete input receives the existing URL and model validation when you submit, so an invalid address gets a useful error. Input changes refresh the form and clear the old editor error. API, model-role, Codex memory and automatic-learning guidance remain visible. Cancel and the primary Save action align to the right edge. Saved-key guidance appears only for saved settings. Collapse retains unsaved input. Cancel discards it, clears errors and returns to the saved summary while RAGFlow stays expanded.

New Memory connections enable **Automatic learning**. Existing connections keep the saved choice. The switch is available when Memory is ready, including while the model form is open. Completed Assistant conversations supply the original user input and final Assistant replies; tool output, reasoning, commentary and exchanges with recognized credentials are excluded. Automatic recall supplies bounded, scoped evidence before ordinary Assistant input. Project Agents receive neither these tools nor automatic personal-memory context. Update preserves the learning choice, the model configuration and saved data. Reset keeps the learning choice and starts a new export boundary, so older conversations do not refill the new Memory. Uninstall stops the owned service and clears its connection, while retaining data for reinstallation. Explicit knowledge dataset scopes remain available in typed Assistant configuration; empty datasets disable retrieval. The Memory explanation states that Codex memory is disabled for Assistant. Activation waits for a safe fresh context with native generation, use and the memories feature disabled, plus disabled native memory mode. Cold resume preserves this policy. Native compaction, history, unrelated Agents and shared defaults retain their settings. The saved connection uses only a private component credential reference bound to the RAGFlow origin. A connection failure remains visible without native-memory fallback.

## Read a native memory summary

Open **Conversation settings > Memory summary (read-only)** for the selected Agent conversation. Decodex requests the exact loaded thread. It does not start a dormant thread to read memory.

The view preserves the returned summary text. **Copy** copies it only after a click, without changing the composer draft or treating summary text as instructions. Closing the panel clears the view. A replaced Agent/thread/runtime binding discards the old summary. The service bounds the read to 1 MiB and transfers digest-bound 8 KiB UTF-8 pages tied to the exact account, process, native connection and history revision.

Only the native read method is admitted through the retained bridge. This view does not write memory, generate a summary, change feature configuration or add distillation, retention or cleanup policy. The exact-artifact fixture checks native versions and empty states, including an unstarted thread, with zero model requests. The UI regression checks original copy text, draft preservation and source invalidation. See [Selected read-only views](../testing/upstream-acceptance-boundaries.md#selected-read-only-views) for the exact artifact and unmeasured installed-app limits.

**Conversation settings** shows native token counts from the selected conversation when available. Work details aggregate only the turns linked to the selected outcome. Missing evidence stays unknown.

## Conversation cost estimates

The composer shows conversation cost beside **Context**. A native dollar amount has priority and uses `$`. If the native provider returns an estimated dollar amount, it uses `≈ $`. If neither is available, the service can calculate an API-equivalent text-token amount from recorded usage and official OpenAI prices. This amount also uses `≈ $`. Hover identifies the estimate basis, the number of observed responses and the price-check date. A trailing `+` identifies incomplete coverage. The composer hides the cost if no amount is available. A reported zero shows `$0.00`.

The API calculation uses each recorded request's model selection, service tier, input tokens, cached input tokens, cache-write tokens and output tokens. The estimator retains the speed recorded at turn admission, so a later settings change does not reprice that turn. It uses the long-context rate when the request crosses the published threshold. Repeated cumulative counters do not add a second charge. Missing history, unknown model prices and gaps in the counters mark coverage incomplete. Cache writes use the published 30-minute rate and mark the unspecified retention cost as incomplete. Tool charges and subscription fees are outside this text-token estimate. It does not measure consumed subscription allowance.

Completed ordinary replies and Live records share a footer. It shows duration or status, token counts and spend when available. Ordinary reply Spend uses the same API calculation grouped by exact native turn. The runtime reads only cost metadata for the current native context or a recorded prior context belonging to that conversation. Each native timeline entry retains its source thread when contexts are combined. Optional spend enrichment leaves native content and existing token counters intact. Without a recorded model, speed, rates or receipts, the footer omits Spend. Reply details show the amount and explain missing inputs or partial coverage when applicable.

Live Spend estimates the local call interval at the published desktop Voice minute rate. It remains separate from backend task model work. The installed call projection has no independent input/output token receipts, so the footer omits those fields. See [call previews and metrics](../integrations/subscription-voice.md#call-previews) for the rate and elapsed-time basis. These response estimates use the existing money formatting and do not create a second billing service.

The price catalog is a versioned data file included with the application. The service reads a local cache beside its database and uses that data immediately. A background request checks the official Markdown price table when the cache is more than one day old. A failed request or invalid table retains the last valid prices and permits another attempt after one hour. Price refresh does not block chat startup or require another model request. The catalog date remains available in the estimate explanation.

A source-bound background read refreshes the amount after an idle conversation update. An unchanged idle conversation does not poll billing. A changed conversation or runtime source discards the old observation. Native dollar reporting remains connected, so it takes priority when the provider supports it. [Issue #2578](https://github.com/acg-box/decodex/issues/2578) tracks native conversation cost for personal Pro plans.

## Native launch defaults

Follow Codex defaults for experimental features unless an existing workflow needs a tested exception. The [daily lock](../../codex-runtime.lock.json) identifies the official package. Check the generated schema, native defaults and [qualification results](../../automations/upstream/qualification.json) for that package. When the package version or catalog changes, compare `model/list` with the previous package and Stable on the same account, provider and directory. Use the efforts and service tiers that each model reports. A newer source commit alone does not establish support.

Leave `config_tools`, `subagent_default_context_limits` and `multi_agent_v2.preserve_fork_prefix` to Codex. The first setting lets the model propose session changes. It does not control the desktop model picker. Codex also owns spawn parameters, helper version and transport selection.

The Decodex launcher enables four native features for specific behavior.

| Feature | Behavior to verify |
| --- | --- |
| `step_model_switching` | A model change applies to the next step of an active turn. |
| `mcp_direct_call_mixed_output` | A direct MCP result can carry JSON, an image and a separate caption. |
| `wake_on_agent_messages` | A child that finishes after its parent becomes idle can wake the parent once. |
| `agent_message_board` | A reply after restart retains the original topic. Use the native disk-backed Board. The process-local Board cannot retain that history. |

Keep the user’s multi-agent selection. These checks do not establish cache savings, lower latency or better answers. See [acceptance boundaries](../testing/upstream-acceptance-boundaries.md#native-additions-and-limits).

## Explicit model catalogs

The repository-owned `large_catalog.py` probe verifies that a configured catalog larger than 1 MiB reaches native `model/list`. The [current qualification](../../automations/upstream/qualification.json) identifies the selected artifact and names only the probes actually executed in that batch. Earlier catalog executions keep their original artifact limits in the [stable contract catalog](../../automations/upstream/retained-contracts.json). This is a compatibility contract for native configuration; it does not add a provider or account setup control. The existing account-plan boundary remains unchanged.

## Known native limits

Verify explicit service-tier changes across cold resume with the installed binary. A configured default and a runtime override are different paths. Keep unsupported or unavailable states visible and do not replay settings to hide a mismatch. Native catalog metadata is not evidence of a real enterprise entitlement.

See [plugin and App settings](../integrations/tools-plugins-and-apps.md), [product decisions](../decisions/upstream-product-scope.md) and [acceptance boundaries](../testing/upstream-acceptance-boundaries.md). Representative owners are `agent_model_settings`, native `thread_model_settings`, `live_settings` and the current model journals.
