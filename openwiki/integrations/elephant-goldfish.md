---
type: Integration
title: "Elephant–Goldfish and Archify"
description: "Set up optional native components and use the original design, independent review and architecture skills in Decodex."
tags: ["components", "egm", "plugins", "review"]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-28T07:29:16.868Z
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
  - id: openwiki-source-471604eaa6ea219a765af16a
    resource: repo://apps/decodex-client/src/work.rs
  - id: openwiki-source-2c3d8796cca8357bf6d0be34
    resource: repo://apps/decodex-client/src/work/exchanges.rs
  - id: openwiki-source-86484951f673922b6bf72d8a
    resource: repo://apps/decodex-client/src/work/overview/inspector.rs
  - id: openwiki-source-8a460625c5629bcdcf173026
    resource: repo://apps/decodex-client/src/work/overview/tasks.rs
  - id: openwiki-source-6a49e92963dfdd9773ae23eb
    resource: repo://apps/decodex-client/src/work/relations/data/reviews.rs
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
  - id: openwiki-source-4a97944ff4c701a054e27291
    resource: repo://crates/decodex-runtime/src/agent/activity.rs
  - id: openwiki-source-f20a9fcd74237051ab396266
    resource: repo://crates/decodex-runtime/src/agent/review_activity.rs
  - id: openwiki-source-fc1953f5b3c611122b91ca17
    resource: repo://crates/decodex-runtime/src/agent/skill_usage.md
generated: { by: "codex", at: "2026-12-28T07:29:16.868Z" }
---

# Elephant–Goldfish and Archify

[Elephant–Goldfish (EGM)](https://github.com/google/elephant-goldfish-model) is a Google plugin for design and independent review. Its skills coordinate fresh-context reviewers with the continuing conversation. [Archify](https://github.com/tt-a1i/archify) is a Codex skill for architecture diagnosis, diagrams and visual explanations.

## Install and use

1. Start Decodex. The bundled local service checks the selected Codex App Server. If setup offers to install or repair it, use the explicit action.
2. Open **Settings → Components**. Expand **Elephant–Goldfish (EGM)** or **Archify**. Choose **View source** to inspect the publisher. Choose **Install** for a missing component.
3. Check the version. Start a new conversation after an update so native skill discovery can see the current installation. Use the enabled skill that matches the task.

Use the original brainstorm, drafting, review or resolution skill that fits the task. The plugin's [Codex integration guide](https://github.com/google/elephant-goldfish-model/blob/main/docs/codex.md) defines resource lookup, fresh reviewers and human decision gates. Start a new conversation after an update to load the current plugin. Archify uses the Node.js runtime available to Codex for rendering and validation.

## Choose a skill

Ordinary chat uses the native inventory and invocation policy. For a turn with a relevant assignment or coordination event, Decodex can include application guidance for the persistent owner. It recommends EGM when independent review helps, and Archify for a complex system or dependency diagram. Follow the skill's user decision points.

The coordinating Agent reads the original EGM resources, gives Goldfish the current artifact and bounded materials in fresh context, waits for their findings, and follows the original human decision gates. A completed review requires the actual findings.

## Follow a review in the workspace

Open the **Agents** Dock (Command-J) to inspect the native reviewer and source conversation. When the owner is waiting for review, select the reviewer in the owner's details to inspect the assignment. In a conversation, press Command-B and choose **Agent messages** from the **Overview** menu to see exchanges and returned findings. A finished Subagent has ended its turn. The owner must still check the findings against the task.

The adapter recognizes supported successful reads of installed EGM instructions, including a limited plain multi-file `cat` command. A launch, a failed read or a message containing the skill name cannot establish a review. The timeline keeps classified review activity out of ordinary command batches.

Native pending questions and approvals retain their existing controls and owners. Text-only EGM checkpoints remain in the Lead conversation; the panel offers that conversation rather than fabricating a native question. No new panel, scheduler, review database or EGM modification is required.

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
