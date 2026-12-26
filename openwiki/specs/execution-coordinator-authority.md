---
type: Reference
title: "Execution coordination"
description: "Ownership of ordinary tasks, workspace commands and native execution."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-26T06:17:47.811Z
sources:
  - id: openwiki-source-c75093d19a3bc72db5836102
    resource: repo://crates/decodex-runtime/src/agent_host.rs
  - id: openwiki-source-1c07102453cc988039a8b045
    resource: repo://crates/decodex-runtime/src/application_workspace.rs
  - id: openwiki-source-ec5c9f32d2135154f4297a49
    resource: repo://crates/decodex-runtime/src/conversation.rs
  - id: openwiki-source-6085af9603cb7ac0ff3ef1cf
    resource: repo://crates/decodex-runtime/src/work_portfolio.rs
generated: { by: "codex", at: "2026-12-22T02:12:50.580Z" }
---

# Current execution boundary

The runtime's `conversation.rs` adapter coordinates a short interactive task with the SQLite store, process supervisor, provider-attempt service and native Codex adapter. Workspace actions enter `application_workspace.rs`. Local changes, including a Work review, can finish without an active model. The Agent host handles live execution. It leaves ordinary user input on the native path and adds only the context authorized for that task. Neither graph starts a task by itself. A restored record cannot establish live process authority or authorize a retry after an uncertain result.

Use [Runtime architecture](../architecture/runtime-architecture.md), [Agent coordination](../architecture/chief-coordination.md), [ProcessGeneration](process-generation-authority.md), and [ProviderAttempt](provider-attempt-authority.md) for current implementation boundaries.
