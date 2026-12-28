---
type: Integration
title: "Elephant–Goldfish and Archify"
description: "Set up optional native components and use the original design, independent review and architecture skills in Decodex."
tags: ["components", "egm", "plugins", "review"]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-28T11:44:16.030Z
sources:
  - id: openwiki-source-0065b7ba52ef388a466ae5a2
    resource: repo://apps/decodex-client/src/settings.rs
  - id: openwiki-source-85be06543fe6608d138fce3b
    resource: repo://apps/decodex-client/src/settings/components.rs
  - id: openwiki-source-802da11858733f8575cc8ecf
    resource: repo://apps/decodex-client/src/startup.rs
  - id: openwiki-source-1071c6747d038a87dcaa7704
    resource: repo://apps/decodex-client/src/startup/tests.rs
  - id: openwiki-source-bae864a5cc75b28cccb23c25
    resource: repo://apps/decodex-client/src/timeline/batches.rs
  - id: openwiki-source-ebf3e73ff3bc2c3e321e6795
    resource: repo://apps/decodex-client/src/work/context.rs
  - id: openwiki-source-2c3d8796cca8357bf6d0be34
    resource: repo://apps/decodex-client/src/work/exchanges.rs
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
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
generated: { by: "codex", at: "2026-12-28T11:44:16.030Z" }
---

# Elephant–Goldfish and Archify

[Elephant–Goldfish (EGM)](https://github.com/google/elephant-goldfish-model) is a Google plugin for design and independent review. Its skills coordinate fresh-context reviewers with the continuing conversation. [Archify](https://github.com/tt-a1i/archify) is a Codex skill for architecture diagnosis, diagrams and visual explanations.

## Install and use

1. Start Decodex. The bundled local service checks the selected Codex App Server. If setup offers to install or repair it, use the explicit action.
2. Open **Settings → Components**. Expand **Elephant–Goldfish (EGM)** or **Archify**. Choose **View source** to inspect the publisher. Choose **Install** for a missing component.
3. Check the version. Start a new conversation after an update so native skill discovery can see the current installation. Use the enabled skill that matches the task.

Use the original brainstorm, drafting, review or resolution skill that fits the task. The plugin's [Codex integration guide](https://github.com/google/elephant-goldfish-model/blob/main/docs/codex.md) defines resource lookup, fresh reviewers and human decision gates. Start a new conversation after an update to load the current plugin. Archify uses the Node.js runtime available to Codex for rendering and validation.

## Choose a skill

Use the Codex skill inventory and invocation policy in chat and on delegated work. Decodex adds no EGM or Archify recommendation to a turn. Choose EGM when independent review could change a decision. For example, ask a fresh reviewer to compare a research summary with the cited measurements before release. Use Archify for a diagram when useful.

The coordinating Agent reads the original EGM resources, gives Goldfish the current artifact and bounded materials in fresh context, waits for their findings, and follows the original human decision gates. A completed review requires the actual findings.

## Follow a review in the workspace

Open the **Agents** Dock (Command-J) to inspect the native child and its source conversation. In a conversation, open **Overview** (Command-B) and choose **Agent messages** to read the assignment and returned findings. The owner checks the findings against the request.

Opening a skill file cannot establish the reviewer’s role, progress or verdict. The timeline groups commands normally and uses native collaboration events to show Agent activity.

Native questions and approvals retain their existing controls. Answer text checkpoints in the coordinating conversation.

## Lifecycle and owners

| Control | Effect |
| --- | --- |
| Refresh | Read the enabled native installation and report its version. |
| Install | Ask native Codex to prepare the original Google plugin or install the pinned Archify skill, depending on the selected row. |
| Update | Refresh its Git marketplace, then reinstall the plugin. A marketplace refresh alone does not update the installed payload. |
| Reinstall | Ask the selected runtime or plugin owner to prepare its files again. |

The EGM row uses the same disclosure, version and operation feedback as the other component rows. Only an enabled EGM installation supplies a visible version. Expand an installed EGM row to update it.

Codex owns the marketplace, plugin cache and enabled state. The desktop runs `NativePlugins` on a background worker. The request ignores repeat presses while busy. On failure, it displays the error and retains the last successful observation. To check only EGM, expand its row and select the refresh icon.

A version identifies the configured installation. It does not verify every file. The native adapter can remove an orphaned installation independently of the desktop controls.

The desktop points to the original repositories for Codex App Server, EGM and Archify. The [runtime architecture](../architecture/runtime-architecture.md) describes acquisition and verification.

General plugin and connection setup remains native. The generic Agent app-server bridge still rejects plugin-management methods. The explicit Component controls use the native CLI and do not reopen that bridge.

## Isolated qualification

Use focused fixtures to check each boundary separately.

- A missing Codex component offers explicit setup. Inspection alone leaves the component directory untouched.
- The native plugin adapter tests installation, same-version payload updates, failed-update preservation and removal. It also covers incomplete orphan installations, repeated cleanup and preservation of unrelated files and another installed plugin in a shared marketplace.
- The optional-component worker exercises the original Google Git install, update and uninstall path in a private native home.
- The opt-in native EGM fixture discovers the original skill suite, compares installed skills, personas, standards and documentation with the marketplace source, and uses the existing app-server client for real model turns. The first review leaves the target unchanged at the decision gate. A separate approval permits repairs; another explicit message starts a second fresh-context review of Revision 2. The fixture retains both target versions, reports and native events, then explicitly halts the loop. It verifies actual reviewer completion and source reads rather than accepting the parent's summary.

The live fixture reads the existing native subscription through the protected credential reader. It projects access only into the test process, uses no refresh token and asserts that the private home contains no persisted auth file. Component setup needs no new API key. Live review qualification consumes subscription model quota.

This fixture qualifies one bounded review, approved repair and second-review cycle. It does not qualify every EGM workflow, nested synthesizer dispatch, long-running quality or an installed Decodex application. A review can still report remaining findings; the fixture does not require the model to declare success. Run the [focused commands](../operations/commands-and-validation.md#qualify-components-and-original-egm) with the qualified runtime and an explicit private evidence directory. The pinned Codex source and generated protocol remain separate from the installed desktop binary.

See [tools and integrations](tools-plugins-and-apps.md) for native skill selection and [runtime architecture](../architecture/runtime-architecture.md) for execution ownership.
