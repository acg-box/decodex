---
type: Reference
title: "Model selection and settings ownership"
description: "Native model, Goal and search settings, source-bound writes and memory observation."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-22T19:46:01.701Z
sources:
  - id: openwiki-source-b243cfb8ae3053f8047fdab0
    resource: repo://apps/decodex-gpui/src/agent_capabilities.rs
  - id: openwiki-source-84fd1e57414f48af7e0f0f5e
    resource: repo://apps/decodex-gpui/src/agent_composer_controls.rs
  - id: openwiki-source-48758ba7d154c82885281d2c
    resource: repo://apps/decodex-gpui/src/agent_composer.rs
  - id: openwiki-source-0a61b25348131fe1bb6e1d12
    resource: repo://apps/decodex-gpui/src/agent_context_settings_wire_tests.rs
  - id: openwiki-source-c76550e85b25876b339f9255
    resource: repo://apps/decodex-gpui/src/agent_context_settings.rs
  - id: openwiki-source-d612b37045ad3a6800cad8c7
    resource: repo://apps/decodex-gpui/src/agent_creation_defaults.rs
  - id: openwiki-source-f1af15e83185d3b1f12d8331
    resource: repo://apps/decodex-gpui/src/agent_creation_setup.rs
  - id: openwiki-source-bc52712de094b4e96e7db7d5
    resource: repo://apps/decodex-gpui/src/agent_execution_intent.rs
  - id: openwiki-source-4773cce62251f9a3d0caa6b0
    resource: repo://apps/decodex-gpui/src/agent_mcp_forms.rs
  - id: openwiki-source-9c68c30b2ff24ddf9a764d74
    resource: repo://apps/decodex-gpui/src/agent_memory.rs
  - id: openwiki-source-09a2c045309673f306153f39
    resource: repo://apps/decodex-gpui/src/agent_model_settings_wire_tests.rs
  - id: openwiki-source-079a15445a0295f222af8069
    resource: repo://apps/decodex-gpui/src/agent_model_settings.rs
  - id: openwiki-source-e59b6fade5576eca54cd30f7
    resource: repo://apps/decodex-gpui/src/agent_native_menu.rs
  - id: openwiki-source-c6ac7d6b2fdeb458faab2c3a
    resource: repo://apps/decodex-gpui/src/agent_permissions.rs
  - id: openwiki-source-0f9840ddf9e841a062aa905a
    resource: repo://apps/decodex-gpui/src/agent_prompt_suggestions.rs
  - id: openwiki-source-5a8dc90f0ef71bb0e29946cb
    resource: repo://apps/decodex-gpui/src/agent_reference_reader.rs
  - id: openwiki-source-15d320ea458ddf705d950ba9
    resource: repo://apps/decodex-gpui/src/agent_response_metrics.rs
  - id: openwiki-source-296a92a9cefecb19f0fc1f95
    resource: repo://apps/decodex-gpui/src/agent_sample_tests.rs
  - id: openwiki-source-e17c54dbfafcd157cd611626
    resource: repo://apps/decodex-gpui/src/agent_speed_tests.rs
  - id: openwiki-source-a909d8bec005d446da08462a
    resource: repo://apps/decodex-gpui/src/agent_speed.rs
  - id: openwiki-source-91d3ee17fb2af169ec5aa7b0
    resource: repo://apps/decodex-gpui/src/agent_subagent_speed.rs
  - id: openwiki-source-5da2f5dd568514f1f464d177
    resource: repo://apps/decodex-gpui/src/agent_surface.rs
  - id: openwiki-source-40c9c6a55485557343853517
    resource: repo://apps/decodex-gpui/src/agent_usage_estimates.rs
  - id: openwiki-source-0d053d4de2f668168f982629
    resource: repo://apps/decodex-gpui/src/agent_usage_evidence.rs
  - id: openwiki-source-3fa6d6c49e3542409542045b
    resource: repo://apps/decodex-gpui/src/agent_work_browser.rs
  - id: openwiki-source-f339a4d1910db63ca305c2df
    resource: repo://apps/decodex-gpui/src/assistant_settings.rs
  - id: openwiki-source-228adc7da503957d5d762a2a
    resource: repo://apps/decodex-gpui/src/assistant_speed_settings.rs
  - id: openwiki-source-e8596cc5aac62aa16bde932b
    resource: repo://apps/decodex-gpui/src/component_runtime.rs
  - id: openwiki-source-7a7e7b3407a8222085c2d27e
    resource: repo://apps/decodex-gpui/src/composer_input.rs
  - id: openwiki-source-682f90c6d08ed3207257f1d5
    resource: repo://apps/decodex-gpui/src/conversations.rs
  - id: openwiki-source-0e4cbbd4351dea10ac5960fc
    resource: repo://apps/decodex-gpui/src/creation_defaults.rs
  - id: openwiki-source-ade4d2e52af67f3b8534ec9f
    resource: repo://apps/decodex-gpui/src/desktop_settings.rs
  - id: openwiki-source-fca3688e96d92c09b7ba015f
    resource: repo://apps/decodex-gpui/src/native_material_panel.rs
  - id: openwiki-source-a2f254020dd8eaabd6366c91
    resource: repo://apps/decodex-gpui/src/session_settings.rs
  - id: openwiki-source-0813b2e35e2133631c0aa4db
    resource: repo://apps/decodex-gpui/src/settings_components.rs
  - id: openwiki-source-30ae6d657b720dfc3d7ff69a
    resource: repo://apps/decodex-gpui/src/settings_microphone.rs
  - id: openwiki-source-37be5bb3dc64279420e57b31
    resource: repo://apps/decodex-gpui/src/settings_native.rs
  - id: openwiki-source-a16804a567889414868e5d67
    resource: repo://apps/decodex-gpui/src/settings_surface.rs
  - id: openwiki-source-175eb5a6c5aac2391d3a3716
    resource: repo://apps/decodex-gpui/src/settings_themes.rs
  - id: openwiki-source-cfb92e5db8b3a39d51f6a057
    resource: repo://apps/decodex-gpui/src/settings_updates.rs
  - id: openwiki-source-2dfc8cb7dbdb75c07469c4c3
    resource: repo://apps/decodex-gpui/src/shell_account_activity.rs
  - id: openwiki-source-5afd606185b0f01d8fc4f429
    resource: repo://apps/decodex-gpui/src/shell_diagnostics.rs
  - id: openwiki-source-fd0cf685c94c2b0b4e780d3d
    resource: repo://apps/decodex-gpui/src/shell_overlay.rs
  - id: openwiki-source-4b6e253ef76717138b4dd66e
    resource: repo://apps/decodex-gpui/src/shell_reset_cards.rs
  - id: openwiki-source-1291f5243fa6c9cb52149bda
    resource: repo://apps/decodex-gpui/src/shell.rs
  - id: openwiki-source-fe671b38d0336d4630edcd46
    resource: repo://apps/decodex-gpui/src/ui_disclosure.rs
  - id: openwiki-source-2316e3cffd10487b54cd63f4
    resource: repo://apps/decodex-gpui/src/ui_material.rs
  - id: openwiki-source-546812ff3637690f4a184b89
    resource: repo://apps/decodex-gpui/src/ui_preferences.rs
  - id: openwiki-source-570564020f98df7a4d6d0b61
    resource: repo://apps/decodex-gpui/src/ui_theme.rs
  - id: openwiki-source-8b67a68a7ef89772aa8180d1
    resource: repo://automations/upstream/README.md
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-2b08587e9b26e203156110c8
    resource: repo://crates/decodex-codex/src/app_server_client/context_preferences.rs
  - id: openwiki-source-f2483b817a8847254a871b51
    resource: repo://crates/decodex-codex/src/app_server_client/goals.rs
  - id: openwiki-source-9819ced71ede01a1ddc5af56
    resource: repo://crates/decodex-codex/src/app_server_client/memory.rs
  - id: openwiki-source-05eed4188305f36a07538b31
    resource: repo://crates/decodex-codex/src/app_server_client/provider_recovery.rs
  - id: openwiki-source-3515e2ff1d1ef96caaa97617
    resource: repo://crates/decodex-codex/src/app_server_client/search_preferences.rs
  - id: openwiki-source-787f8ad27b8519fbed2bd039
    resource: repo://crates/decodex-codex/src/app_server_client/thread_fork.rs
  - id: openwiki-source-5186d5aa506036d23eae1396
    resource: repo://crates/decodex-codex/src/app_server_client/thread_model_selection.rs
  - id: openwiki-source-7a438b090d3a7042aebaf269
    resource: repo://crates/decodex-codex/src/conversation.rs
  - id: openwiki-source-69e9fd7efd8c3cd616184e27
    resource: repo://crates/decodex-components/src/ragflow_service.rs
  - id: openwiki-source-9ecfe8c96199e765ca2b4e1b
    resource: repo://crates/decodex-components/src/ragflow.rs
  - id: openwiki-source-62c1273bf1b2ac5041d1e920
    resource: repo://crates/decodex-core/src/assistant.rs
  - id: openwiki-source-2b219778c5ca3b655ff1bb83
    resource: repo://crates/decodex-core/src/service_tier.rs
  - id: openwiki-source-caeefdea0805519b59a469aa
    resource: repo://crates/decodex-protocol/src/desktop_drafts.rs
  - id: openwiki-source-cc0439b23243c3697ba49199
    resource: repo://crates/decodex-protocol/src/lib.rs
  - id: openwiki-source-0d29990b5fd295fa89a495ad
    resource: repo://crates/decodex-protocol/src/model_catalog.rs
  - id: openwiki-source-5ec5f51533e87dbd0793dba9
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_child_model_tests.rs
  - id: openwiki-source-4a57fba4bea69171318c6323
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_fork_tests.rs
  - id: openwiki-source-0e358270c96d169f6749e8c8
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_image_storage_tests.rs
  - id: openwiki-source-e5be8be8499e6ccee0cf7ad0
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_memory_tests.rs
  - id: openwiki-source-a0063c7b07a1bc990ee9af6c
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process.rs
  - id: openwiki-source-b2869e6da778a74cb6afc667
    resource: repo://crates/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-f4a9f4bcee102e076f5c5398
    resource: repo://crates/decodex-runtime/src/agent_api_pricing.rs
  - id: openwiki-source-beb7bbfa35b3158fddebcabc
    resource: repo://crates/decodex-runtime/src/agent_api_pricing/estimate.rs
  - id: openwiki-source-f8a12b245e7f29285b47055b
    resource: repo://crates/decodex-runtime/src/agent_api_pricing/official-prices.json
  - id: openwiki-source-ba9677fef0b3a23f71d07771
    resource: repo://crates/decodex-runtime/src/agent_capabilities.rs
  - id: openwiki-source-c75093d19a3bc72db5836102
    resource: repo://crates/decodex-runtime/src/agent_host.rs
  - id: openwiki-source-1477615a268800361379ce21
    resource: repo://crates/decodex-runtime/src/agent_initial_settings.rs
  - id: openwiki-source-098c6a9588eb0a1e1188f475
    resource: repo://crates/decodex-runtime/src/agent_live_settings.rs
  - id: openwiki-source-dc51b38db429ec5fe466c5f2
    resource: repo://crates/decodex-runtime/src/agent_memory.rs
  - id: openwiki-source-81ce54e50da763fa2a1f8813
    resource: repo://crates/decodex-runtime/src/agent_model_recovery.rs
  - id: openwiki-source-a2c2a5ced9dfa1aee02eedc2
    resource: repo://crates/decodex-runtime/src/agent_model_settings.rs
  - id: openwiki-source-f251e17a7693193da84b2f7a
    resource: repo://crates/decodex-runtime/src/agent_native_goal.rs
  - id: openwiki-source-5bc08ad67fcdb104dfcde7bf
    resource: repo://crates/decodex-runtime/src/agent_permissions.rs
  - id: openwiki-source-fb8e9534b800a62196a50d2b
    resource: repo://crates/decodex-runtime/src/agent_sample_host.rs
  - id: openwiki-source-02671e6a2afc71683cf12cd0
    resource: repo://crates/decodex-runtime/src/agent_sample_loading_tests.rs
  - id: openwiki-source-d28152527a1218d5afb307f7
    resource: repo://crates/decodex-runtime/src/agent_search_settings.rs
  - id: openwiki-source-98241e88a283d90105e672a7
    resource: repo://crates/decodex-runtime/src/agent_spend.rs
  - id: openwiki-source-2446905cd66169ccfd107760
    resource: repo://crates/decodex-runtime/src/agent_voice_presentation.rs
  - id: openwiki-source-dbc533dc306a3f520c4241e0
    resource: repo://crates/decodex-runtime/src/agent.rs
  - id: openwiki-source-13f64682e8d77fd2c031de39
    resource: repo://crates/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-25b711b5c98f4b49235a9888
    resource: repo://crates/decodex-runtime/src/agent/image_generation.rs
  - id: openwiki-source-1bebc823fa8b6426acb4d5e2
    resource: repo://crates/decodex-runtime/src/agent/native_settings.rs
  - id: openwiki-source-fc1953f5b3c611122b91ca17
    resource: repo://crates/decodex-runtime/src/agent/skill_usage.md
  - id: openwiki-source-1a6e9328d4cd6c8e5904f167
    resource: repo://crates/decodex-runtime/src/agent/tests.rs
  - id: openwiki-source-a7b97dd347fbe2f630692d12
    resource: repo://crates/decodex-runtime/src/agent/tests/native_agent_wake.rs
  - id: openwiki-source-76493de361f2a5f8a7730deb
    resource: repo://crates/decodex-runtime/src/agent/tests/native_session_settings.rs
  - id: openwiki-source-2d6de0f454e69bbff3bf6e5b
    resource: repo://crates/decodex-runtime/src/agent/turn_execution.rs
  - id: openwiki-source-3edc2f094826ee56ddec6b73
    resource: repo://crates/decodex-runtime/src/ragflow.rs
  - id: openwiki-source-07c9cc033899826079f8efb5
    resource: repo://crates/decodex-runtime/tests/native_qualification/large_catalog.py
  - id: openwiki-source-b30d382781a313611ecd221f
    resource: repo://crates/decodex-runtime/tests/native_qualification/thread_settings.py
  - id: openwiki-source-003f00974f49a9f106bbcbea
    resource: repo://database/schema.sql
  - id: openwiki-source-1095606bf12a2569abd1159f
    resource: repo://database/src/agent_cost_observations.rs
  - id: openwiki-source-8c78df4b382026886ac50894
    resource: repo://database/src/usage_evidence.rs
  - id: openwiki-source-8fe6f1557e5d45d88b34bd0a
    resource: repo://scripts/macos/generate_workspace_symbols.swift
generated: { by: "codex", at: "2026-12-22T19:46:01.701Z" }
---

# Model selection and settings ownership

## One native settings owner

Codex owns the effective model catalog, task configuration, provider admission and execution settings. Decodex reads and presents these values through a retained connection. Catalog, directory, account, process and task identity belong to the observation. Absent native reasoning and service-tier values can mean unknown or inherited; metadata reads must not silently turn them into explicit overrides. A conversation with no reported model uses the startup model policy described below. Current local execution settings carry one exact `service_tier`, with no duplicate `fast` flag. A new-conversation draft includes explicit creation intent; every submitted ordinary turn includes its overrides object.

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
| New-conversation defaults | Settings > Agents; apply only when a new conversation starts |
| Speed | Native advertised speed choices in the model menu |
| Review Details | Global optional bounded private reviewer output and lifecycle observations |

## Find the retained switches

From top to bottom, the Settings sidebar lists **General**, **Accounts**, **Agents**, **Appearance**, **Shortcuts**, **Components** and **Diagnostics**. The content column is up to 620 points wide and uses compact Settings typography. General groups the app version and Check for updates under Updates; there is no separate Updates page. Sparkle retains the application update flow. Related preferences share a quiet bordered panel under a distinct section heading. Names, values and supporting explanations have separate text roles. Accounts uses one card per account, with identity and actions above the quota meters. See [Accounts and routing](../operations/accounts-and-routing.md#account-rows-and-details). Add account and model verification use the shared primary button. Component rows retain complete reported versions, including original prefixes, punctuation, build information and commit suffixes. Help text explains a choice, scope, cost, data effect, compatibility limit or recovery action. Self-explanatory controls avoid duplicate captions. Component, MCP and Diagnostics details use inset content with distinct headings, normal control text and secondary guidance. Local notices, warnings and errors share one compact inset row with an icon and quiet tone fill. Text, icons and recovery buttons align vertically at the center. Recovery buttons stay with the affected message. If Codex setup fails, a short message directs you to the setup details. Expand Codex to inspect the original error and the available component action.

When the service is online and checks are healthy, the Diagnostics status panel shows a single **Service connection** row with **Online**. In other states, it also shows the check status and any recovery information. When a report is available, **Codex capabilities**, **Local services**, **Optional features** and **Agent process** show their results directly, in that order. **Versions and identity** follows these sections and shows app information before the first report. Each section heading sits above its panel and aligns with the panel’s left edge. When a process sample is available, **Agent process** lists **Process ID**, **Resident memory** and **Physical footprint** in separate rows with right-aligned values. If an older service returns only placeholders for Codex checks, those rows show **Unavailable** with one shared explanation. Restart Decodex with the updated service, then select **Run checks** again.

Decodex checks Codex App Server, EGM and Archify at startup. The workspace opens when all three checks pass. If setup is required, select **Install required components** to authorize installation. The setup page shows progress and any installation error. Select **Retry installation** after a failure. **Settings > Components** shows the required components and the available maintenance actions. An installed private Codex runtime offers **Reinstall**.

In **Settings > Agents > New conversations**, **Permissions** shows the selected mode. Open the menu for the four explanations and the Subagent inheritance rule. **Speed** uses the shared Standard, Fast and Ultrafast segmented control, with relative included usage and credits for the selected speed visible in its row. Codex uses this same speed default. These remain two compact setting rows with visible explanations.

Appearance uses one page scroll area for all theme previews. Preview cards wrap to fit the available width and can truncate long names. Each theme has a light and dark palette. Selecting a theme keeps the selected **Color scheme**. **System** follows your Mac’s appearance.

In **Appearance > Materials**, choose **Thin**, **Classic Glass** or **Liquid Glass** independently for the window, input bar and overlays. Menu bar cards offer **Thin** and **Liquid Glass**. The Thin window uses an opaque matte from the selected theme. Classic Glass uses macOS blur. **Frosted** applies the full effect. **Soft** lets more of the background show through while keeping text and controls at full opacity. The input bar shows its blur control when Classic Glass is selected. Window, overlay and menu bar Liquid Glass finishes offer **Regular** and **Clear**.

Use Escape, Command-W or a click outside the Settings overlay to close it and return to the workspace. If a Reset Card is awaiting confirmation in Accounts, Escape first cancels that selection. It leaves Settings open.

In the **Permissions** menu, arrow keys cycle through the options. Escape closes the menu and returns focus to **Permissions**. Tab and Shift-Tab close the menu and continue navigation.

| Control | Location |
| --- | --- |
| Background compaction | Settings > Agents > Context defaults |
| Retain marked tool outputs | Settings > Agents > Context defaults |
| Cached MCP catalog, one switch per configured server | Settings > Agents > Context defaults |
| Next-message suggestions | Settings > Agents > Assistance |
| Automatic task recaps | Settings > General > Background |
| Choose or test the microphone | Settings > General > Audio |
| App version and application updates | Settings > General > Updates |
| Permissions and speed for new Agents | Settings > Agents |
| Assistant speed access | Settings > Agents > Assistant |
| Speed instruction for one new Subagent | Composer + > Subagent speed… or Collaboration > Subagent speed… |
| Model, reasoning, search, voice and Goal for the selected Agent | Composer and Agent preferences |
| Required Codex App Server, EGM and Archify components | Settings > Components |

**Test microphone** shows the selected input’s level on your Mac. See [Subscription voice](../integrations/subscription-voice.md#ui-and-verification) for device selection, permission and test controls.

Open Settings > Agents after selecting a connected Agent. The native section reads through that Agent's account and project. It uses the same controls and native configuration as Agent preferences > Context defaults. Saved user values and effective project values remain separate; project or managed policy can override a saved choice. Saving does not restart loaded conversations. Decodex keeps no second copy of these native preferences.

For background compaction and retention of marked tool outputs, an omitted effective value uses the matching native feature's `defaultEnabled` value. An explicit effective setting takes priority. The catalog's `enabled` value can reflect another working directory, so it is not the requested project's override. An absent saved user preference stays absent until an explicit edit.

The cached-catalog switch writes only `startup_readiness` for an existing user-configured MCP server: on selects `catalog`, and off selects `connection`. Native Codex owns the cache and tool connection. A missing or invalid cache keeps normal discovery; a tool call still needs the live connection. Configure project-only and plugin servers in Codex.

Tool catalog cache opens and closes with the shared 200 ms Settings disclosure animation. Current content is measured before sibling layout and clipped during motion. Agent preferences uses the same panel. Expansion, collapse and server-list refresh do not save configuration.

Menu-bar visibility and automatic task recaps are App-local preferences. The service owns quota activation settings. No service snapshot imports a second copy of menu-bar or recap state.

Automatic suggestions are enabled by default. Turning the switch off prevents future automatic requests. Turning it back on can restore a suggestion for the latest completed answer in the current empty composer. Tab acceptance still creates an undoable draft and never sends it. This setting does not turn on content export or the deferred messaging experiments.

After an application restart, reading history does not mean that the native source is loaded for sampling. The service checks that exact source before `thread/sample`. It can load a dormant source with `thread/resume`, without adding input or changing its settings, then binds the sample to the new native revision. It does not load an unloaded active native goal because resume could continue that goal. The native sampling interface requires a loaded persistent root. The repository records the reviewed development requirement in [the Codex runtime lock](../../codex-runtime.lock.json). The desktop still waits for a successful completed answer and an empty editor, and rejects stale results after a source change.

See [interface geometry and motion](../architecture/design-language.md) for shared suggestion wrapping, unknown-model display and activity-surface rules.

The [retained settings evidence](../../automations/upstream/retained-evidence.json) separates the 23 targeted checks, 12 incidental unit checks and exact-artifact configuration roundtrip from installed-app acceptance. The remaining manual proposals are outside this settings audit.

## Generated image delivery

Tell the Agent where to put the selected image. If you specify a path, the Agent should copy the image there. Otherwise, it should put final project assets in the workspace and show previews in the conversation. Ask explicitly to replace an existing file. The Agent should verify the destination or tell you why it could not save the image.

Codex controls the original file. Its default location is under Codex home. Decodex leaves existing Codex settings in place. If you configured `tools.image_generation.storage` as `workspace`, Codex uses `generated_images` in the executor's working folder. That folder can differ from the project root. If a read-only folder blocks the write, the image can remain in chat without a file in either location. See [image details](conversations-and-recovery.md#read-state-and-exact-item-details).

## Confirm a session settings change

In an eligible root conversation using Code Mode, Codex can show **Change settings for this conversation?**. Review or edit the offered **Reasoning effort** and **Subagent limit** values. The limit is the maximum number of Subagents that can run at once. Choose **Apply to this conversation** to use those values in the current native session, or choose **Keep current settings**. Decodex checks the exact pending native request and keeps the settings scoped to the current native session.

The signed-runtime fixture for the Codex revision in the [runtime lock](../../codex-runtime.lock.json) proposes High reasoning effort and four concurrent Subagents. It changes the form to Low and five, verifies both effective values in the same session, and checks that the configuration file is unchanged.

## Writes and recovery

A review binds the displayed source and current settings to an explicit action. Save once, record the outcome and read back. An acknowledgment can mean queued configuration rather than effective execution state. Another native publication can invalidate a review even if displayed values match.

Shared native configuration writes retain file/version identity and arbitration. Historical model journals remain readable; old unresolved records are not converted into successful modern operations or replayed through a second writer. Queued user execution choices must not be overwritten by an unrelated settings edit.

Cold resume inherits the saved native thread settings without reapplying creation settings. A model-only update preserves the native tier, provider and collaboration settings. The reusable qualification probe checks that the saved service tier and summary setting survive changed global defaults in both legacy and paginated thread modes. The probe also checks acknowledged approval, reviewer and read-only permission recovery despite stale turn context during fork and cold resume in both history modes. Each recovery case makes one inference request and does not replay the saved turn. This evidence applies to the selected qualified artifact; it does not establish installed-app acceptance. See [saved settings and diagnostic storage](../testing/upstream-acceptance-boundaries.md#saved-settings-and-diagnostic-storage) for the commands and limits.

Ordinary forks and Side chats read the current native source settings before creation. They pass the reported model, reasoning effort and service tier, including an explicit default tier, so an older creation default cannot replace the selected model. The existing fork bridge permits only these bounded settings overrides. An explicit current-provider recovery fork omits the source model and effort overrides and uses the target provider defaults. Native Codex validates the resulting configuration.

An exact native provider mismatch is shown with the source and current provider identities. The user can [create a branch on the current provider](conversations-and-recovery.md#continue-after-a-provider-change) through the existing fork review. A fresh native configuration check guards that write; it neither changes global settings nor resumes or sends input automatically.

Plugin installation and selection are configured in Codex. Maintenance of the current model controls does not authorize a new editor for every upstream setting.

Settings labels and control text use 11.5-point text, help uses 10.5-point text, section headings use 12-point text and page titles use 14-point text. Expanded account metrics use muted keys and primary-color values. Fast uses one lightning bolt; Ultrafast uses two overlapping bolts in the composer and shared speed controls.

In Accounts, **Codex sign-in** explains the arrows beside each account. Use the arrows to switch the shared Codex sign-in. Decodex chooses an enabled account automatically. **Show emails** is beside the account list controls. Expand an account to see activity and [Reset Cards](../operations/reset-cards.md#find-and-use-a-card).

Context defaults shows a quiet connection explanation before a conversation has a native binding. It does not issue a doomed read or show a Retry warning in that state. Once connected, a read failure uses one setting row with its explanation and adjacent Retry action.

Native model popovers stay transparent until their final bounds and drawable are ready. A content-height change hides the previous drawable until the replacement frame is prepared. The double-bolt icon uses the supplied Codex silhouette and the current Decodex theme accent color.

## Model catalog and startup

The desktop preloads the Agent catalog after the connection is ready. It reads `model/list` from the current native connection and reuses a nonempty catalog for 60 seconds. An unsuccessful or empty read permits another attempt after two seconds through the existing snapshot poll. Account, directory and process changes invalidate the observation. Model and effort cycling require that catalog; an unavailable read does not provide a fixed fallback list.

The composer model menu opens only when the current catalog contains models. Opening it does not start another metadata read. A known model stays visible while its catalog refreshes or is unavailable. Without a known model, the closed control shows `-`. Initialization does not ask the user to select a model. The popover contains model choices instead of a loading or empty-state layout.

An idle Assistant without a native thread uses the existing initial model-catalog query. Its local Agent record does not imply a running Codex connection. The desktop remembers the most recently selected or submitted model, reasoning level and speed as one group in host-local session preferences. Reading metadata or opening an old conversation does not change this group. A new conversation uses its own draft choices first, then the remembered group, then native defaults. Without a remembered model, it uses the current native catalog default. The catalog default comes from native `isDefault` metadata; the desktop does not guess a release from model names. Native configuration supplies a fallback when the provider reports no catalog default. These preferences do not rewrite native global configuration or a supported retained conversation's saved settings. Existing windows and drafts keep their own choices.

A retained Live thread can report no model before its first ordinary message. That observation requests initial model discovery and applies the same last-model and catalog-default policy. The desktop places the resolved model, reasoning level and speed in the next-message choices; it does not start a turn or send a message. It keeps compatible pending choices. A retained thread whose model is absent from the complete catalog uses its own compatible reasoning and speed when it changes to the native default.

On the first snapshot after restart, the restored editor binds to its selected independent topic before reading model settings. This retains that topic's last native model and keeps its unsent draft. A change in the thread or runtime invalidates old observations. If a command is busy when creation defaults arrive, the next snapshot after that command finishes applies the pending defaults. Metadata reads and automatic defaults do not send input.

## Unavailable models and speed

When a complete native catalog omits the selected model or gives it a retirement deadline that has passed, Decodex uses that catalog's explicit current default. This applies to new Agent settings, new Agents in an existing shared process, and loaded idle Agent recovery. Shared process configuration stays unchanged. An upgrade suggestion, an unsuccessful catalog read, an empty catalog or an account quota response alone does not establish model removal. A supported selected model stays selected.

Recovery uses the existing source-bound settings journal and publication readback. It preserves compatible effort and service-tier choices, does not change provider or permission ownership, and does not replay input. Active turns keep their current execution. A native session that cannot be loaded remains outside this retirement check.

An absent speed record selects Standard. A native null service tier also means Standard. The model menu always has a selected speed and shows the effective supported choice. This display default does not add an override to an old conversation or change its saved configuration.

An unsupported speed uses the selected model's advertised default service tier, or Standard when no usable tier default is reported. A supported saved speed stays selected. The next message writes the replacement as both the thread preference and the per-turn speed. The desktop keeps that replacement after acceptance so an older observation cannot restore the removed speed. A missing catalog does not justify replacement.

The `retained_model_retirement_defaults` record in the [stable contract catalog](../../automations/upstream/retained-contracts.json) preserves the behavior, regression groups and original qualification limits. The fixtures cover native-default selection, future or absent deadlines, missing defaults, source changes, draft preservation and no replay. Their original local qualification does not establish a real retired provider model or installed application. Current focused tests also cover catalog removal, remembered groups, old-window isolation and default-speed persistence.

## Guardian and helper settings

The composer shield and Settings > Agents use the same permission presets. Settings defines creation defaults; the shield reads and changes the selected conversation through native permission selection. Native children inherit their parent settings. Independent conversations retain their own choices. Active turns and pending human approvals keep native ownership. Global Guardian only controls optional Review Details. Live model/reasoning controls remain source-bound native edits. Speed stays in the model menu.

Full Access is a native permission choice, not a Guardian mode. Turning optional Review Details off stops new observation; it does not approve pending actions or remove native enforcement. See [approvals](approvals-and-native-ownership.md).

Native model metadata and configuration select V1 or V2 helper behavior. The selected artifact can choose V2 even when its feature flag is false. The synthetic native matrix uses V2 `gpt-5.6-sol` and V1 `gpt-5.6-luna`, both at Medium; neither requires Ultra. V2 idle-owner continuation and V1 native wait remain native execution. A selected effort level alone is not proof of better orchestration or model judgment.

An eligible native V2 `spawn_agent` call can select a service tier for the Subagent it creates. Omitting the tier lets the Subagent inherit its parent's tier. Native Codex validates the choice. The loopback fixture observes the explicit tier on one Subagent's request and the parent's tier on the root and a sibling without an explicit tier.

From a conversation with an available composer, open **+ > Subagent speed…** in the composer or **Collaboration > Subagent speed…**. Choose **Add Standard instruction**, **Add Fast instruction** or **Add Ultrafast instruction**. Fast and Ultrafast are offered when the selected model supports them. The action adds editable text to your current draft for one new Subagent. Review the instruction, add the Subagent's task, and send when ready. Adding the instruction sends no message and does not change a running Subagent.

To let the personal Assistant select a speed for eligible later conversation turns, [set up Assistant speed access](../decisions/assistant-lifecycle.md#delegate-conversation-speed).

## Native Goal editing

The Goal panel reads and edits the Goal attached to the exact owned native thread. A new Goal requires an objective and an explicit start or pause choice. An edit can keep, set or reset its token budget and can explicitly change status. Native policy enforces the allowed budget and status transition. Decodex does not create a second persistent Goal engine.

The reviewed source, thread and Goal identity must still match before a write. Long objectives use a native objective attachment instead of silently truncating the submitted objective. Display truncation is marked separately. An uncertain save requires a fresh native read; it is not permission to repeat the mutation.

**Side chat** keeps the source provider even when the configured default changes. It starts without a copied native Goal and leaves the source Goal unchanged. Creating or opening the branch sends no input. Continue it with a separate explicit message, or use its normal Goal controls after selecting that branch. The original branch qualification checks ordinary forks in both history modes, attached creation in paginated history and explicit native rejection of legacy attachment. It checks restart separately and does not certify the installed desktop. The retained saved-provider and both-history-mode fork regressions keep their original artifact limits. Native cold resume and input keep the saved configured provider after the default changes. New conversations use the new default. The separate explicit current-provider recovery action still requires an actual structured native refusal. The current development lock selects the reviewed target after its affected native consumer and component checks. HumanCommand support is user-deferred in [issue 2585](https://github.com/acg-box/decodex/issues/2585), remains unsupported, and is not daily implementation debt. See [conversation branches](conversations-and-recovery.md#edit-or-branch-at-an-earlier-input).

## Search defaults and memory observation

The search control shows the saved user preference separately from the effective project default. Supported native modes include disabled, cached, indexed and live, subject to current native requirements. Saving writes only `web_search` against the reviewed native file version, with no user-config reload. It does not restart, resume or fork an existing conversation to force the new default into its loaded settings.

Memory availability comes from the native feature observation. A capability flag is not a separate Decodex memory database or a retention policy. The implemented [Assistant lifecycle](../decisions/assistant-lifecycle.md) adds optional RAGFlow retrieval and Memory through Settings > Components. Select **Install** to prepare RAGFlow nightly and compatible Infinity in a private Docker Compose project. Component operations check the running Docker-compatible engine and Docker Compose before installation effects. Unavailable prerequisites produce a shared inline notice; the App does not install or launch a container runtime or provide an installation guide. Decodex configures the service account automatically. After successful installation, the model form opens automatically if no model settings are saved. Expand **RAGFlow** to read the saved model summary, then select **Edit** to change it. The four-field editor has one shared OpenAI-compatible **Base URL**, an **API key (optional)**, an **Extraction model** ID and an **Embedding model** ID. Both models use the shared connection. **Save** verifies both choices before updating their provider instances and initializes dedicated Memory automatically. No model runtime or model weights are installed. The component shares its version row and lifecycle controls with the other components. It reports the installed nightly version and offers **Update** and **Uninstall**. Service connection and its internal credential are automatic, with no Connect action. The model API key stays private and is left blank in a later edit; a blank field retains the saved extraction connection key only while the shared Base URL is unchanged. Loopback host names are translated for the container while the displayed URL stays unchanged. A Memory with messages retains its embedding model and endpoint to preserve the saved index.

The RAGFlow status light distinguishes installed service from configured Assistant Memory even when collapsed. The row has no repeated status caption. Container recovery guidance stays inside its expanded details, and there is no separate release-channel row. The saved **Models** summary aligns the Base URL, model IDs and API key status without exposing the key. **Edit** remains available after Save. The editor places the shared connection fields above the two model IDs. Labels sit above 24-point inputs in normal control text. Empty required fields disable submission. Complete input receives the existing URL and model validation when you submit, so an invalid address gets a useful error. Input changes refresh the form and clear the old editor error. API, model-role, Codex memory and automatic-learning guidance remain visible. Cancel and the primary Save action align to the right edge. Saved-key guidance appears only for saved settings. Collapse retains unsaved input. Cancel discards it, clears errors and returns to the saved summary while RAGFlow stays expanded.

New Memory connections enable **Automatic learning**. Existing connections keep the saved choice. The switch is available when Memory is ready, including while the model form is open. Completed Assistant conversations supply the original user input and final Assistant replies; tool output, reasoning, commentary and exchanges with recognized credentials are excluded. Automatic recall supplies bounded, scoped evidence before ordinary Assistant input. Project Agents receive neither these tools nor automatic personal-memory context. Update preserves the learning choice, the model configuration and saved data. Reset keeps the learning choice and starts a new export boundary, so older conversations do not refill the new Memory. Uninstall stops the owned service and clears its connection, while retaining data for reinstallation. Explicit knowledge dataset scopes remain available in typed Assistant configuration; empty datasets disable retrieval. The Memory explanation states that Codex memory is disabled for Assistant. Activation waits for a safe fresh context with native generation, use and the memories feature disabled, plus disabled native memory mode. Cold resume preserves this policy. Native compaction, history, unrelated Agents and shared defaults retain their settings. The saved connection uses only a private component credential reference bound to the RAGFlow origin. A connection failure remains visible without native-memory fallback.

## Read a native memory summary

Open **Agent preferences > Memory summary (read-only)** for the selected Agent conversation. The first open and **Refresh** explicitly read native `thread/memory/read`. Native Codex selects its configured memory version; Decodex does not choose a fallback file or merge versions. Disabled, missing, null or blank memory produces an empty state. An unsupported method, unloaded context or changed source remains unavailable. Open the conversation normally before trying again; inspection does not resume it implicitly.

The view preserves the returned summary text. **Copy** copies it only after a click, without changing the composer draft or treating summary text as instructions. Closing the panel clears the view. A replaced Agent/thread/runtime binding discards the old summary. The service bounds the read to 1 MiB and transfers digest-bound 8 KiB UTF-8 pages tied to the exact account, process, native connection and history revision.

Only the native read method is admitted through the retained bridge. This view does not write memory, generate a summary, change feature configuration or add distillation, retention or cleanup policy. The exact-artifact fixture checks native versions and empty states, including an unstarted thread, with zero model requests. The UI regression checks original copy text, draft preservation and source invalidation. See [Selected read-only views](../testing/upstream-acceptance-boundaries.md#selected-read-only-views) for the exact artifact and unmeasured installed-app limits.

**Actual usage** in Agent preferences and Work details reads retained native turn receipts. It reports known token deltas and native duration with source coverage. Work totals include only exactly linked, unshared turns; missing child/history evidence remains unknown. These totals do not establish billing, complete Work cost or elapsed time. The view adds no execution or automatic allocation policy.

## Conversation cost estimates

The composer shows conversation cost beside **Context**. A native dollar amount has priority and uses `$`. If the native provider returns an estimated dollar amount, it uses `≈ $`. If neither is available, the service can calculate an API-equivalent text-token amount from recorded usage and official OpenAI prices. This amount also uses `≈ $`. Hover identifies the estimate basis, the number of observed responses and the price-check date. A trailing `+` identifies incomplete coverage. Missing estimates remain `$—`; a reported zero remains zero.

The API calculation uses each recorded request's model selection, service tier, input tokens, cached input tokens, cache-write tokens and output tokens. The estimator retains the speed recorded at turn admission, so a later settings change does not reprice that turn. It uses the long-context rate when the request crosses the published threshold. Repeated cumulative counters do not add a second charge. Missing history, unknown model prices and gaps in the counters mark coverage incomplete. Cache writes use the published 30-minute rate and mark the unspecified retention cost as incomplete. Tool charges and subscription fees are outside this text-token estimate. It does not measure consumed subscription allowance.

Completed ordinary replies and Live records share one Time, Input, Output and Spend footer. Ordinary reply Spend uses the same API calculation grouped by exact native turn. The runtime reads only cost metadata for the current native context or a recorded prior context belonging to that conversation. Each native timeline entry retains its source thread when contexts are combined. Optional spend enrichment leaves native content and existing token counters intact. Missing model, speed, rates or receipts leave Spend unknown rather than using the currently selected model. Reply details show the amount and explain missing inputs or partial coverage when applicable.

Live Spend estimates the local call interval at the published desktop Voice minute rate. It remains separate from backend task model work. The installed call projection has no independent input/output token receipts, so those shared fields remain unknown. See [call previews and metrics](../integrations/subscription-voice.md#call-previews) for the rate and elapsed-time basis. These response estimates use the existing money formatting and do not create a second billing service.

The price catalog is a versioned data file included with the application. The service reads a local cache beside its database and uses that data immediately. A background request checks the official Markdown price table when the cache is more than one day old. A failed request or invalid table retains the last valid prices and permits another attempt after one hour. Price refresh does not block chat startup or require another model request. The catalog date remains available in the estimate explanation.

A source-bound background read refreshes the amount after an idle conversation update. An unchanged idle conversation does not poll billing. A changed conversation or runtime source discards the old observation. Native dollar reporting remains connected, so it takes priority when the provider supports it. [Issue #2578](https://github.com/acg-box/decodex/issues/2578) tracks native conversation cost for personal Pro plans.

## Native launch defaults

The attested app-server launch requests native child context limits, Agent message wakeups, `config_tools` and `step_model_switching`. It requests fork-prefix preservation and per-spawn service tier through dotted Multi-Agent V2 options, which preserve the user's existing multi-agent enablement. Native Codex owns tool ordering.

Native Codex retains transport selection. The integration does not force shared gRPC hosting or a global tool-output retention setting. Fork-prefix preservation and child context limits have bounded compatibility evidence; they do not establish provider cache savings, latency improvements or better model answers. Follow [acceptance boundaries](../testing/upstream-acceptance-boundaries.md) when evaluating those effects.

## Explicit model catalogs

The repository-owned `large_catalog.py` probe verifies that a configured catalog larger than 1 MiB reaches native `model/list`. The [current qualification](../../automations/upstream/qualification.json) identifies the selected artifact and names only the probes actually executed in that batch. Earlier catalog executions keep their original artifact limits in the [stable contract catalog](../../automations/upstream/retained-contracts.json). This is a compatibility contract for native configuration; it does not add a provider or account setup control. The existing account-plan boundary remains unchanged.

## Known native limits

Verify explicit service-tier changes across cold resume with the installed binary. A configured default and a runtime override are different paths. Keep unsupported or unavailable states visible and do not replay settings to hide a mismatch. Native catalog metadata is not evidence of a real enterprise entitlement.

See [plugin and App settings](../integrations/tools-plugins-and-apps.md), [product decisions](../decisions/upstream-product-scope.md) and [acceptance boundaries](../testing/upstream-acceptance-boundaries.md). Representative owners are `agent_model_settings`, native `thread_model_settings`, `live_settings` and the current model journals.
