---
type: Decision
title: LayerFS workspaces and native Codex agents
description: "Required file versioning for managed Work, the boundary with native Codex Subagents, and the checks for independent drafts and publication."
tags: [decodex, architecture, work, layerfs, codex, collaboration]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-26T07:20:58.751Z
sources:
  - id: openwiki-source-787f8ad27b8519fbed2bd039
    resource: repo://crates/decodex-codex/src/app_server_client/thread_fork.rs
  - id: openwiki-source-991553c8d747a54ecf5a9376
    resource: repo://crates/decodex-core/src/work.rs
  - id: openwiki-source-f73a01ae43d41991f32d2165
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_layerfs_tests.rs
  - id: openwiki-source-a0063c7b07a1bc990ee9af6c
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process.rs
  - id: openwiki-source-b1dd4c8ab85f342314daa6f1
    resource: repo://crates/decodex-runtime/src/agent/work.rs
  - id: openwiki-source-b64b52a38baae4a78d1f841f
    resource: repo://crates/decodex-runtime/src/agent/work/delivery.rs
  - id: openwiki-source-ec3b1ad48439ba67d77bf786
    resource: repo://database/src/agent/registration.rs
generated: { by: "codex", at: "2026-12-23T18:20:27.396Z" }
---

# LayerFS workspaces and native Codex agents

## Decision and delivery status

**Required architecture.** LayerFS owns the version history and working files that Decodex manages. This includes file Materials and Results for research, planning, writing, analysis and software. Do not offer a backend selector or manage the same files in a second Git worktree. When LayerFS is unavailable, pause only the operations that need it. Never redirect those writes to the original folder.

**Current delivery.** The repository has an opt-in macOS integration check. The desktop service still uses [conversation directories](../../crates/decodex-runtime/src/agent/workspace.rs) and [verifies an artifact by local path and digest](../../crates/decodex-runtime/src/agent/work.rs). The production path has no LayerFS dependency yet. See [the original isolation requirement](https://github.com/acg-box/decodex/issues/2555).

| Owner | Responsibility |
| --- | --- |
| Decodex service and SQLite | Manage accounts, grants, Work, assignment receipts, assessments and delivery. Allocate and reconcile LayerFS workspaces. |
| LayerFS | Store the authorized file tree, branch from an exact Commit, expose a writable Workspace, capture a Commit, compare versions and publish the chosen tree. |
| Native Codex | Own conversations, context, model choice, tools, sandbox, approvals, Subagents and messages. Use the existing app-server connection. |

Ordinary chat needs no mount or extra tools. Create a file context on demand, even for work without a Git repository. Keep credentials, Codex homes, settings, caches and the application database outside the file tree.

## Choose the unit of isolation

Allocate one Branch and one mounted Workspace to each independently writable attempt. Several tools and native Subagents can contribute to one attempt. Reuse the same mount while the tasks share authority and can safely edit the same draft. Avoid a branch per message, actor or tool call.

| Need | Native operation | Files |
| --- | --- | --- |
| Inspect one approved version | Share only authorized evidence with a reader. | Read or export selected paths at the same Commit. |
| Help with the same draft | Use native `spawn_agent`, messages, wait and follow-up. | Helpers inherit the parent's workspace and access. Giving a helper less conversation history does not isolate its files. |
| Compare alternatives or prepare separate deliverables | Use a fresh `thread/start` for each independent writer. Give each one only the authorized Materials and instructions. | Fork each Branch from the agreed input Commit. Bind each thread to its own verified mount before the first tool call. |

Keep one current conversation per persistent Agent. Extend [managed conversation receipts](../../database/src/agent/registration.rs) with a binding to each independent file attempt. Use a Collaboration Request for another Agent. Do not move a busy Agent's conversation between folders or create a persistent Agent for each branch. If independent execution is unavailable, queue the affected attempt.

In the [Codex app-server](https://learn.chatgpt.com/docs/app-server), `thread/fork` copies conversation history. LayerFS `branch fork` selects the file version. In direct app-server checks, both tested binaries accepted a new directory for a history fork. The ordinary [Decodex fork](../../crates/decodex-codex/src/app_server_client/thread_fork.rs) carries parent roots and the [bridge](../../crates/decodex-runtime/src/account_launch/agent_process.rs) rejects directory and profile overrides on that operation. Keep these protections. Do not use an ordinary conversation fork as a workspace allocator. Where supported, use Board messages for scoped references. They confer no file access or authority to release a dependency.

## Bind and recover a writer

1. **Select the input.** Stage only authorized paths in a private tree. Preserve the external source revision and selected file digests. LayerFS import can include hidden files, ignored files, symlinks and `.git`. Exclude credentials, private instructions and links outside scope before import. Give different read scopes separate trees. Keep the Store itself outside all writer grants.
2. **Record intent.** Before creating a branch, reserve the assignment in the service. Bind the Project, Work, requirements revision, instruction, attempt, authorized Agent and account to a Store, LayerFS project, input Commit and unique Branch. Use full IDs. Persist the actual Workspace ID, handle, mount path and native thread and turn receipts as they arrive.
3. **Check before execution.** Mount a non-main Branch on the execution host. Check the live workspace identity, project, branch, base, directory and health. Supply the canonical `cwd`, exact `runtimeWorkspaceRoots` and applicable native permission profile. Verify the returned environment, roots and effective permissions before input and on resume. Preserve stricter user or organization restrictions. Do not add a parent root, turn off the sandbox or rely on a prompt to change directories.
4. **Stop on uncertainty.** A directory can survive unmount. A new mount can reuse the same path, handle and Commit with a new ID. Reconcile the service receipt with LayerFS and Codex before retry. On mismatch, keep the old evidence, pause the writer and offer recovery. Remount a known clean version only after the previous writer stops. Record the replacement identity. Never automatically discard edits or force a mount.
5. **Capture the result.** Wait for all writers, including native helpers and background tools, to finish. Inspect pending changes. Commit against the expected Branch head. In the service, replace live path verification with a check of the committed bytes. Record the full Commit, relative path, digest, producing assignment and requirements in the Result. Keep referenced versions available after a clean unmount.

A host mount alone cannot enforce read access. In a macOS comparison, a broad workspace write policy allowed reads of a sibling draft. The opt-in check uses a named Codex profile with minimal system reads, access to the Codex executable and one writable workspace root. Put mounts outside shared scratch space. Verify both allowed and denied operations with the installed binary. Require separate enforcement for connectors, network requests and actions outside the tree.

## Compare, accept and deliver

For a Lisbon walk, two writers start with the same route. One proposes the west entrance and a helper checks its steps. The other proposes the east entrance. Show both versions and their evidence to the owner. Let the owner select one route or request a revision. A new accessibility finding can reopen the affected choice without erasing the previous assessment. Reuse the selected Commit as Material for the next iteration.

- Compare pinned inputs and outputs. For compatible contributions, merge frozen versions into a **new** candidate. Check the expected destination and pin the source in a dedicated Branch if it can still change. Preserve both inputs on conflict. Check the overwrite list even on success. A `.lww` rule can choose the later write.
- The [Work assessment](project-agent-work.md#contract-4-complete-work-through-a-current-assessment) identifies the exact candidate and current requirements. Release a required input only when its Work condition holds. A finished turn, a Guardian decision on one action or a successful merge is insufficient.
- Publish only the reviewed Commit with `branch publish --at <reviewed> --expected <previous-main>`. Record the returned publication ID separately. Reconcile an unknown response before another attempt. If the base moved, compare again and renew the affected approval. Never retry against a newly observed head without this check.
- Publication advances LayerFS main. Updating a user's file, creating a Git change or sending a report needs its own authorization and receipt. Check the destination against the original version before applying the selected paths. A file rollback cannot reverse external actions.

In Work details show which draft is active, who owns it and what needs a decision. Offer a comparison before acceptance. Keep version IDs in details. The graph shows Work dependencies. Do not add a node for each mount or native tool call.

## Qualification and rollout

Use the [macOS integration check](../../crates/decodex-runtime/src/account_launch/agent_process_native_layerfs_tests.rs) with a local LayerFS CLI, its matching daemon and a selected Codex binary. It enables native multi-agent v2 only in the fixture and drives the app-server with deterministic loopback model responses. It uses synthetic files and a separate profile. The two independent threads, helper, restart and filesystem operations are real.

```sh
DECODEX_TEST_LAYERFS_BINARY=/absolute/path/to/layerfs \
DECODEX_TEST_CODEX_BINARY=/absolute/path/to/codex \
cargo +stable nextest run --locked -p decodex-runtime --lib --all-features \
  --run-ignored only -E 'test(layerfs_isolates_native_writers_and_preserves_reviewed_results)'
```

Qualify a private parent directory with `DECODEX_TEST_LAYERFS_PARENT` when the runner's home is in shared scratch space. Repeat after either component changes.

- [LayerFS 2.0.0 source](https://github.com/Ephemeral-AI-Lab/layerfs/blob/8f0df5419fd051d3eb2647c10bdebbbdeb390b25/docs/versioned/2.0.0/calls.md) supports a macOS host mount. The [release status](https://github.com/Ephemeral-AI-Lab/layerfs/blob/8f0df5419fd051d3eb2647c10bdebbbdeb390b25/README.md#L72-L75) gives no assurance of power-loss durability. Keep an independent recoverable copy of irreplaceable data. The [older Codex plugin](https://github.com/Ephemeral-AI-Lab/layerfs/blob/8f0df5419fd051d3eb2647c10bdebbbdeb390b25/docs/versioned/2.0.0/migration.md#L47) does not implement this interface.
- The check passed with the [repository pin](../../codex-runtime.lock.json) at [730e91b](https://github.com/openai/codex/blob/730e91b6478516ed97a0416125015bc3671dfa37/codex-rs/core/src/thread_spawn.rs#L108-L117) and [CLI 0.180.0](https://github.com/openai/codex/blob/cc8ab2ea5654c15673ca3095fee461c88429a0c3/codex-rs/core/src/thread_spawn.rs#L108-L119). The source review also covered [upstream main at 1c4499b](https://github.com/openai/codex/blob/1c4499ba49a6d4bbc2dc6e36f56fdb111abf7a45/codex-rs/core/src/environment_selection/state/snapshot.rs#L314-L327). Native child selection filters inherited environments. It cannot allocate a new LayerFS mount for a child. Generate the installed stable and experimental schemas before using permission and root overrides. The check requires the experimental profile and root fields.

Start with one managed writer. Prove component installation, private import, interrupted writes, backup recovery and version retention. Then qualify two writers, conflict handling, restart and explicit delivery in the desktop. At cutover, replace live artifact references. Keep native message Results and account data intact.
