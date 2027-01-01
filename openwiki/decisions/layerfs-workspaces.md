---
type: Decision
title: LayerFS workspaces and native Codex agents
description: "Required file versioning for managed Work, the boundary with native Codex Subagents, and the checks for independent drafts and publication."
tags: [decodex, architecture, work, layerfs, codex, collaboration]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-01T19:18:25.562Z
sources:
  - id: openwiki-source-784acef896096825c555f092
    resource: repo://apps/decodex-client/src/timeline/process.rs
  - id: openwiki-source-5bbcc0170452662735337e0b
    resource: repo://apps/decodex-client/src/work/assessment.rs
  - id: openwiki-source-7c62754dd8954a85c75c4d47
    resource: repo://apps/decodex-client/src/work/evidence.rs
  - id: openwiki-source-86484951f673922b6bf72d8a
    resource: repo://apps/decodex-client/src/work/overview/inspector.rs
  - id: openwiki-source-8af328bf6ed82e3f2e90cc5d
    resource: repo://packages/decodex-codex/src/app_server_client/mcp_progress.rs
  - id: openwiki-source-b5bcd4929a8d240e90c88624
    resource: repo://packages/decodex-codex/src/app_server_client/thread_fork.rs
  - id: openwiki-source-913da6eaaf3023b8ee0d3087
    resource: repo://packages/decodex-database/src/agent/registration.rs
  - id: openwiki-source-244559324f893bf10a1de9e1
    resource: repo://packages/decodex-database/src/works.rs
  - id: openwiki-source-d8f30c11a71d57933e26e530
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_layerfs_tests.rs
  - id: openwiki-source-787aa57812be7bea7fbaa11b
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_registration_tests.rs
  - id: openwiki-source-cfda33d9352074a99f6b8a99
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process.rs
  - id: openwiki-source-39ba26066619058a9fb44941
    resource: repo://packages/decodex-runtime/src/agent/managed_tools_tests.rs
  - id: openwiki-source-1c3e78f5cdba8ad344e3d4da
    resource: repo://packages/decodex-runtime/src/agent/managed_tools.rs
  - id: openwiki-source-85392b9524316c004d35e68f
    resource: repo://packages/decodex-runtime/src/agent/tests/work_contract.rs
  - id: openwiki-source-f3a862f75e057947c429664e
    resource: repo://packages/decodex-runtime/src/agent/work.rs
  - id: openwiki-source-b5466c875abe974c334a30ad
    resource: repo://packages/decodex-runtime/src/agent/work/layerfs.rs
  - id: openwiki-source-338a8cbb74474ac05ddf3337
    resource: repo://packages/decodex-runtime/src/agent/work/layerfs/writer.rs
  - id: openwiki-source-573369b1b990dc14153733e7
    resource: repo://packages/decodex-runtime/src/agent/work/layerfs/writer/merge.rs
  - id: openwiki-source-32fcb391b6939d80c8f7208f
    resource: repo://packages/decodex-runtime/src/agent/work/layerfs/writer/mount.rs
  - id: openwiki-source-212d6f71829d1455d6456146
    resource: repo://packages/decodex-runtime/src/layerfs_fixture.rs
  - id: openwiki-source-3b57179b92b257bc3fff51a1
    resource: repo://scripts/macos/stage_decodex_app.sh
  - id: openwiki-source-aabb5fb5dc1af4e657c631d6
    resource: repo://scripts/macos/stage_layerfs.py
generated: { by: "codex", at: "2027-01-01T19:18:25.562Z" }
---

# LayerFS workspaces and native Codex agents

## Decision and delivery status

**Required architecture.** LayerFS owns the version history and working files that Decodex manages. This includes file Materials and Results for research, planning, writing, analysis and software. Do not offer a backend selector or manage the same files in a second Git worktree. When LayerFS is unavailable, pause only the operations that need it. Never redirect those writes to the original folder.

**Current delivery.** macOS bundles the [verified LayerFS CLI and daemon](../../scripts/macos/stage_layerfs.py). The service [pins selected files](../../packages/decodex-runtime/src/agent/work/layerfs.rs) when a user or an authorized Agent adds a local Material or submits a file Result. It checks the current assignment, native working directory, regular file and SHA-256 before import. Each new file import has its own branch in the outcome’s private LayerFS project. The command receipt preserves retry identity. The read-only path records the full Commit and original filename. Detail reads can restore a missing export. Acceptance reads the Commit and checks its digest again. A later change to the original file cannot change that delivery.

**Independent file drafts.** Use [write_drafts](../../packages/decodex-runtime/src/agent/work_manage.md) for separate alternatives or a scoped file assignment. For example, ask for independent east and west routes in two files named `route.md`. The [MCP server](../../packages/decodex-runtime/src/agent/managed_tools.rs) describes this use in its initialization response. This lets ordinary chat discover the operation before Codex loads the tool schemas. The model chooses the tool. Two subfolders under one conversation do not prove isolation. Check the two draft versions and their separate mount identities when you test this flow. Keep the original unchanged. Compare the files in the task and accept the one that meets the current requirements. Ordinary chat keeps its [native directory](../../packages/decodex-runtime/src/agent/workspace.rs). A helper that can share a draft still uses native collaboration. Do not allocate a new permanent Agent for an alternative.

**Boundaries.** The [writer](../../packages/decodex-runtime/src/agent/work/layerfs/writer.rs) requires an open task, a current instruction for a contributor and a recognized writable permission mode on the caller. It accepts up to four alternatives per call and up to 16 explicitly selected file Materials. Each writer declares 1 to 64 relative output paths, up to 12 components deep. A writer can create the required folders. The service rejects undeclared changes, missing files and ambiguous paths. Give shared edits to native helpers. Keep external delivery separate from internal publication. An independent writer cannot grant itself access to a destination.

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

Keep one current conversation per persistent Agent. Extend [managed conversation receipts](../../packages/decodex-database/src/agent/registration.rs) with a binding to each independent file attempt. Use a Collaboration Request for another Agent. Do not move a busy Agent's conversation between folders or create a persistent Agent for each branch. If independent execution is unavailable, queue the affected attempt.

In the [Codex app-server](https://learn.chatgpt.com/docs/app-server), `thread/fork` copies conversation history. LayerFS `branch fork` selects the file version. In direct app-server checks, both tested binaries accepted a new directory for a history fork. The ordinary [Decodex fork](../../packages/decodex-codex/src/app_server_client/thread_fork.rs) carries parent roots and the [bridge](../../packages/decodex-runtime/src/account_launch/agent_process.rs) rejects directory and profile overrides on that operation. Keep these protections. Do not use an ordinary conversation fork as a workspace allocator. Where supported, use Board messages for scoped references. They confer no file access or authority to release a dependency.

## Bind and recover a writer

The service keeps each [attempt receipt](../../packages/decodex-runtime/src/agent/work/layerfs/writer.rs) under its private LayerFS directory. It reserves the branch identity before the fork. An immutable input branch separates the selected file set from later publications. A retry with the same request can return the existing status. A changed request cannot take over the branch.

1. Check the Work, requirements, hold and assignment. Stage only authorized pinned files. Keep the relative paths of accepted drafts so that two chapters can each contain `notes.md`. Reject missing digests, duplicate paths, private instructions and credentials. Never import the whole chat directory.
2. Bind the Agent, account, process generation, current instruction, input version and branch. Store the [mount ID, handle, directory and branch head](../../packages/decodex-runtime/src/agent/work/layerfs/writer/mount.rs). Check the live list, doctor and status before dispatch. The same path with another mount ID is a different workspace.
3. Start an ephemeral native thread on the existing connection. Verify the returned directory, single local root, named permission profile, sandbox and approval policy before sending input. The profile limits file access to the selected workspace and minimal system reads. It disables network access for sandboxed commands. The dedicated writer cannot delegate further. Disable configured MCP servers, plugins, apps and web search on this thread. A background MCP process can keep the working directory open after the turn ends. These overrides leave the caller's tools available. Record the native thread and turn IDs. The parent keeps its own permission and collaboration settings.
4. Match the exact terminal turn and check background commands. Release the subscription through Codex. A closed thread notification can arrive much later. Save changes against the original head, then unmount only a clean workspace. If release fails after a successful turn, check the draft again. Retry the release from the saved version without paying for another turn. Preserve interrupted edits separately. Do not retry a prompt or discard edits after a crash. On restart, finish a disconnected capture only when the recorded generation and account match positive process death evidence. Unknown ownership or a replaced mount pauses recovery.
5. After a successful native turn, compare the Commit with the input tree. Check the exact set of changed files and export each one at that Commit. Record all file Results in [one transaction](../../packages/decodex-database/src/works.rs). A missing file prevents the whole set from appearing as ready.

The [MCP call](../../packages/decodex-runtime/src/agent/managed_tools.rs) reports each writer by assignment as replies arrive. Chat shows writer status on the existing Codex tool row. Some synchronous calls have no progress token. The local server updates the [same active call](../../packages/decodex-codex/src/app_server_client/mcp_progress.rs) by thread, turn and item. It also sends native MCP progress when the caller supplies a token. Completion removes transient status. A call waits up to 240 seconds to leave time for a handoff before the native MCP deadline. If a writer is still active, keep the same turn open. Call `work_read` with `workId` and `waitForDrafts: true` to wait for the same writers. This checks the caller, thread, turn and Work. It does not start another writer. Read the complete set of saved results before combining them. Ending the parent turn can interrupt unfinished writers. The [task view](../../apps/decodex-client/src/work/evidence.rs) reads the receipt after a snapshot change. It shows the combined version first and names its sources. Expand a source to check its files. In the [overview](../../apps/decodex-client/src/work/overview/inspector.rs), review the whole version below the files. A single file cannot represent a combined delivery. Keep full version IDs in Details.

A host mount alone cannot enforce read access. In a macOS comparison, a broad workspace write policy allowed reads of a sibling draft. The helper qualification gives the named profile read access to the Codex executable. The dedicated writer uses minimal system reads and one writable workspace root. Put mounts outside shared scratch space. Verify both allowed and denied operations with the installed binary. Require separate enforcement for connectors, network requests and actions outside the tree.

## Compare, accept and deliver

For a Lisbon walk, two writers start with the same route. One proposes the west entrance and a helper checks its steps. The other proposes the east entrance. Show both versions and their evidence to the owner. Let the owner select one route or request a revision. A new accessibility finding can reopen the affected choice without erasing the previous assessment. Reuse the selected Commit as Material for the next iteration.

For a joint guide, one writer can prepare `guide/east.md` and `guide/notes.md` while another prepares `guide/west.md`. The owner calls [merge_drafts](../../packages/decodex-runtime/src/agent/work/layerfs/writer/merge.rs) with one Result per version. Each selection includes the entire branch. One combined version then contains all three files.

- Select 2 to 8 verified branches from the same open task, requirements, LayerFS project, base and publication target. The combined version has the same 64-file limit. Pin the source Commits before each native `branch merge`. Merge into a new branch and verify the parents. Preserve both inputs on conflict. Reject reported overwrites even on success. A `.lww` rule can choose the later write.
- The [Work assessment](project-agent-work.md#contract-4-complete-work-through-a-current-assessment) identifies the exact candidate and current requirements. Release a required input only when its Work condition holds. A finished turn, a Guardian decision on one action or a successful merge is insufficient.
- Publish only the reviewed Commit with `branch publish --at <reviewed> --expected <previous-main>`. Record the returned publication ID separately. Reconcile an unknown response before another attempt. If the base moved, compare again and renew the affected approval. Never retry against a newly observed head without this check.
- Publication advances LayerFS main. Updating a user's file, creating a Git change or sending a report needs its own authorization and receipt. Check the destination against the original version before applying the selected paths. A file rollback cannot reverse external actions.

Use `publish_draft` after acceptance to advance only the internal project. The service checks acceptance of every file in the selected version and each recorded digest, publishes against the recorded head and reconciles a missing response with the source Commit. To reuse the accepted version after a revision, supply its export path and digest to `add_material`. The service checks the previous assessment. An unselected alternative cannot become an input by that route.

## Qualification and rollout

The [managed file test](../../packages/decodex-runtime/src/account_launch/agent_process_native_layerfs_tests.rs#L416) checks separate Results, retries, recovery of missing exports, selection and publication through the service. The [combined guide test](../../packages/decodex-runtime/src/account_launch/agent_process_native_layerfs_tests.rs#L809) checks nested files, source links, retries, acceptance and internal publication. The [replacement test](../../packages/decodex-runtime/src/agent/work/layerfs/writer.rs#L1020) checks a different mount at the original path. The tests use a local model fixture and real native file operations. The [first-turn test](../../packages/decodex-runtime/src/account_launch/agent_process_native_registration_tests.rs#L215) checks the guidance that reaches the model, including the final merge operation. This detects truncation when Codex defers tool discovery.

The implementation uses the [thread start contract in the original Codex qualification](https://github.com/openai/codex/blob/3ee6ea5bb8897ab50bb79ab06d2b04f0a3addf09/codex-rs/app-server/tests/suite/v2/thread_start.rs#L840-L884). The [reviewed upstream source](https://github.com/openai/codex/blob/8eb11e410dab255ba2cb9ab4545b73e4805a3e1a/codex-rs/core/src/thread_spawn.rs#L108-L123) selects inherited environments for a child. Verify the installed experimental schema and the effective directory and permissions before relying on the capability. See the [current qualification](../../automations/upstream/qualification.json#retained_consumers) for the exact Codex and LayerFS binaries, test selectors and limits.

Use the [macOS integration check](../../packages/decodex-runtime/src/account_launch/agent_process_native_layerfs_tests.rs) with a local LayerFS CLI, its matching daemon and a selected Codex binary. It enables native multi-agent v2 only in the fixture and drives the app-server with deterministic loopback model responses. It uses synthetic files and a separate profile. The two independent threads, helper, restart and filesystem operations are real.

```sh
DECODEX_TEST_LAYERFS_BINARY=/absolute/path/to/layerfs \
DECODEX_TEST_CODEX_BINARY=/absolute/path/to/codex \
cargo +stable nextest run --locked -p decodex-runtime --lib --all-features \
  --run-ignored only -E 'test(layerfs_)'
```

Qualify a private parent directory with `DECODEX_TEST_LAYERFS_PARENT` when the runner's home is in shared scratch space. Repeat after either component changes.

An empty mount directory does not show that LayerFS has released the store. Before removing the private test home, the [fixture](../../packages/decodex-runtime/src/layerfs_fixture.rs) checks `sandbox get host --detail`. It waits for an empty workspace list and an end record for every reported daemon. If the check fails or times out, keep the home for inspection.

- [LayerFS 2.0.0 source](https://github.com/Ephemeral-AI-Lab/layerfs/blob/8f0df5419fd051d3eb2647c10bdebbbdeb390b25/docs/versioned/2.0.0/calls.md) supports a macOS host mount. The [release status](https://github.com/Ephemeral-AI-Lab/layerfs/blob/8f0df5419fd051d3eb2647c10bdebbbdeb390b25/README.md#L72-L75) gives no assurance of power-loss durability. Keep an independent recoverable copy of irreplaceable data. The [older Codex plugin](https://github.com/Ephemeral-AI-Lab/layerfs/blob/8f0df5419fd051d3eb2647c10bdebbbdeb390b25/docs/versioned/2.0.0/migration.md#L47) does not implement this interface.
- The check passed with the [repository pin](../../codex-runtime.lock.json) at [730e91b](https://github.com/openai/codex/blob/730e91b6478516ed97a0416125015bc3671dfa37/codex-rs/core/src/thread_spawn.rs#L108-L117) and [CLI 0.180.0](https://github.com/openai/codex/blob/cc8ab2ea5654c15673ca3095fee461c88429a0c3/codex-rs/core/src/thread_spawn.rs#L108-L119). The source review also covered [upstream main at 1c4499b](https://github.com/openai/codex/blob/1c4499ba49a6d4bbc2dc6e36f56fdb111abf7a45/codex-rs/core/src/environment_selection/state/snapshot.rs#L314-L327). Native child selection filters inherited environments. It cannot allocate a new LayerFS mount for a child. Generate the installed stable and experimental schemas before using permission and root overrides. The check requires the experimental profile and root fields.

The [managed file check](../../packages/decodex-runtime/src/agent/tests/work_contract.rs) verifies two projects, a Material and a file Result in the same outcome, scope rejection, retry after edits and recovery of missing exports. Keep publication independent of assessment. When qualifying a new runtime, check interrupted writes, backup recovery, conflict handling and restart with real assignment receipts.
