---
type: Integration
title: "Elephant–Goldfish and Archify"
description: "Prepare the required Codex components, then use the original design, independent review and architecture skills in Decodex."
tags: ["components", "egm", "plugins", "review"]
sources:
  - id: openwiki-source-3708e6cf9324a8ff1f6c39ae
    resource: repo://apps/decodex-gpui/src/agent_collaboration_tests.rs
  - id: openwiki-source-2a6989c7fa25b9681df71f95
    resource: repo://apps/decodex-gpui/src/agent_collaboration.rs
  - id: openwiki-source-a1250bcb34986a02a14e8466
    resource: repo://apps/decodex-gpui/src/agent_relation_header.rs
  - id: openwiki-source-02d96e83c5e4b010bd8b2fe7
    resource: repo://apps/decodex-gpui/src/agent_review.rs
  - id: openwiki-source-59ed67d26d1c310707a365e5
    resource: repo://apps/decodex-gpui/src/component_plugins.rs
  - id: openwiki-source-e8596cc5aac62aa16bde932b
    resource: repo://apps/decodex-gpui/src/component_runtime.rs
  - id: openwiki-source-37f9a508a2aebf9382d3b23f
    resource: repo://apps/decodex-gpui/src/main.rs
  - id: openwiki-source-0813b2e35e2133631c0aa4db
    resource: repo://apps/decodex-gpui/src/settings_components.rs
  - id: openwiki-source-cfb92e5db8b3a39d51f6a057
    resource: repo://apps/decodex-gpui/src/settings_updates.rs
  - id: openwiki-source-1291f5243fa6c9cb52149bda
    resource: repo://apps/decodex-gpui/src/shell.rs
  - id: openwiki-source-391187cccb682abbbe41cf12
    resource: repo://crates/decodex-components/src/archify.rs
  - id: openwiki-source-fac913afc0144f630680095f
    resource: repo://crates/decodex-components/src/lib.rs
  - id: openwiki-source-e379b8a714d71f87371ae328
    resource: repo://crates/decodex-components/src/plugins.rs
  - id: openwiki-source-9976259de97569ef11093ba6
    resource: repo://crates/decodex-runtime/src/account_launch/process_native_component_tests.rs
  - id: openwiki-source-dbc533dc306a3f520c4241e0
    resource: repo://crates/decodex-runtime/src/agent.rs
  - id: openwiki-source-f20a9fcd74237051ab396266
    resource: repo://crates/decodex-runtime/src/agent/review_activity.rs
  - id: openwiki-source-fc1953f5b3c611122b91ca17
    resource: repo://crates/decodex-runtime/src/agent/skill_usage.md
  - id: openwiki-source-1a6e9328d4cd6c8e5904f167
    resource: repo://crates/decodex-runtime/src/agent/tests.rs
generated: { by: "codex", at: "2026-12-08T07:03:57.842Z" }
verified:
  - by: openwiki/0.11.0
    at: 2026-12-23T04:04:37.532Z
---

# Elephant–Goldfish and Archify

Elephant–Goldfish (EGM) is a required [Google plugin](https://github.com/google/elephant-goldfish-model). Its skills guide design work and coordinate fresh-context Goldfish reviewers with the persistent Elephant conversation. [Archify](https://github.com/tt-a1i/archify) is a required Codex skill for architecture diagnosis, diagrams and visual explanations.

## Install and use

1. Start Decodex. **Required components** lists Codex App Server, EGM, and Archify when any component needs installation.
2. Select a publisher link to open its upstream GitHub repository. Select **Install required components** to prepare the missing packages and check all three. A failure keeps setup available for retry.
3. When setup succeeds, Decodex opens the workspace. It prepares the local profile for a fresh bundled installation. Use the appropriate enabled skill from the native inventory. Native EGM names can include a plugin prefix, such as `egm:egm-review-loop`.

Use the original brainstorm, drafting, review or resolution skill that fits the task. The plugin's [Codex integration guide](https://github.com/google/elephant-goldfish-model/blob/main/docs/codex.md) defines resource lookup, fresh reviewers and human decision gates. Start a new conversation after an update to load the current plugin. Archify uses the Node.js runtime available to Codex for rendering and validation.

## Choose a skill

Decodex gives the personal Assistant and persistent Agents skill-selection guidance through Codex application context when it starts a turn. The guidance applies to direct requests and authorized scheduled follow-ups, including turns in existing conversations. It prompts the Agent to select the smallest original EGM workflow for significant design and independent review. It also prompts use of Archify for architecture diagnosis and for complex goals and dependencies that benefit from an offline diagram. Codex owns skill availability and invocation policy. Native Subagents follow their assigned work through Codex.

The coordinating Agent reads the original EGM resources, gives Goldfish the current artifact and bounded materials in fresh context, waits for their findings, and follows the original human decision gates. A completed review requires the actual findings.

## Follow a review in the workspace

The existing Graph marks an observed native EGM reviewer with `Review`. The existing Collaboration panel shows its relation to the Lead, current activity and report excerpt. Expand the entry to open the original report conversation or the Lead. Report excerpts prefer the original severity paragraph. A completed report remains distinct from an accepted result.

The adapter observes successful reads of installed EGM instructions through native read actions or a limited plain multi-file `cat` command. It does not infer a review from message keywords, a failed read or a launch alone. Unsupported read forms remain ordinary activity. The current native thread and turn bound the marker; an ordinary later turn retires the previous phase. Recorded task labels can identify review passes, but the UI does not infer round numbers from the number of children.

Native pending questions and approvals retain their existing controls and owners. Text-only EGM checkpoints remain in the Lead conversation; the panel offers that conversation rather than fabricating a native question. No new panel, scheduler, review database or EGM modification is required.

## Lifecycle and owners

| Control | Effect |
| --- | --- |
| Refresh | Read native installed version and enabled state. |
| Install required components | Prepare the pinned Codex App Server, install or enable `egm@egm` from the original Google marketplace, and verify and install the pinned official Archify archive. Reuse components that pass the check. |
| Update | Refresh its Git marketplace, then reinstall the plugin. A marketplace refresh alone does not update the installed payload. |
| Retry | Repeat the selected failed action after its cause is resolved. |

The EGM row shares component version labels, status lights, lifecycle buttons, disclosure and inline feedback with Pro Research and RAGFlow. Native EGM state selects Install, Enable or Update. Its light uses the selected theme’s success tone when enabled, warning when disabled, muted before inspection or when absent, information during an operation, and error after a failed check. Passive refresh retains the previous light.

Codex owns marketplace configuration, package materialization, the plugin cache and enabled state. `NativePlugins` is a narrow CLI adapter. `PluginOperations` runs an action outside the UI thread, coalesces repeated input while busy and reads native state after failure as well as success. An action error remains visible beside the observed state. Decodex adds no second installed-version database or plugin download cache.

The displayed version and enabled flag report native configuration. They do not prove that all installed files are intact. A missing marketplace can leave cache and configuration behind; an empty catalog is not proof of cleanup. Removal therefore calls native uninstall even when the marketplace is absent, retaining unrelated plugins and user work.

The app download contains the installer and its source and integrity references. The required components are acquired during setup. In **Settings > Components**, expand a required component to open its upstream repository. Use the same panel for Codex and EGM maintenance. The app's required installer selects the pinned Archify package. Sparkle application updates remain in **Settings > General > Updates**. See [runtime architecture](../architecture/runtime-architecture.md#components-and-app-updates).

General plugin and connection setup remains native. The generic Agent app-server bridge still rejects plugin-management methods. The explicit Component controls use the native CLI and do not reopen that bridge.

## Isolated qualification

The focused fixtures cover these different boundaries:

- An empty component store prepares the qualified runtime, then the owned service starts. Failure and retry preserve the connection retry budget.
- The native plugin adapter tests installation, same-version payload updates, failed-update preservation and removal. It also covers incomplete orphan installations, repeated cleanup and preservation of unrelated files and another installed plugin in a shared marketplace.
- The optional-component worker exercises the original Google Git install, update and uninstall path in a private native home.
- The opt-in native EGM fixture discovers the original skill suite, compares installed skills, personas, standards and documentation with the marketplace source, and uses the existing app-server client for real model turns. The first review leaves the target unchanged at the decision gate. A separate approval permits repairs; another explicit message starts a second fresh-context review of Revision 2. The fixture retains both target versions, reports and native events, then explicitly halts the loop. It verifies actual reviewer completion and source reads rather than accepting the parent's summary.

The live fixture reads the existing native subscription through the protected credential reader. It projects access only into the test process, uses no refresh token and asserts that the private home contains no persisted auth file. Component setup needs no new API key. Live review qualification consumes subscription model quota.

This fixture qualifies one bounded review, approved repair and second-review cycle. It does not qualify every EGM workflow, nested synthesizer dispatch, long-running quality or an installed Decodex application. A review can still report remaining findings; the fixture does not require the model to declare success. Run the [focused commands](../operations/commands-and-validation.md#qualify-components-and-original-egm) with the qualified runtime and an explicit private evidence directory. The pinned Codex source and generated protocol remain separate from the installed desktop binary.

See [tools and integrations](tools-plugins-and-apps.md) for native skill selection and [runtime architecture](../architecture/runtime-architecture.md) for execution ownership.
