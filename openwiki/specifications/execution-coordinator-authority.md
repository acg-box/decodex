---
type: Reference
title: "Execution coordination"
description: "Ownership of ordinary tasks, workspace commands and native execution."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-01T06:41:39.431Z
sources:
  - id: openwiki-source-bb5257de7915f0d5811a3668
    resource: repo://packages/decodex-runtime/src/agent_host.rs
  - id: openwiki-source-0b3b2cc522405a962522ba64
    resource: repo://packages/decodex-runtime/src/application_workspace.rs
  - id: openwiki-source-f90f1100d3a4298852157117
    resource: repo://packages/decodex-runtime/src/conversation.rs
  - id: openwiki-source-fb40cb974208d69dfb1297e1
    resource: repo://packages/decodex-runtime/src/work_portfolio.rs
generated: { by: "codex", at: "2027-01-01T06:41:39.431Z" }
---

# Current execution boundary

The runtime's `conversation.rs` adapter coordinates a short interactive task with the SQLite store, process supervisor, provider-attempt service and native Codex adapter. Workspace actions enter `application_workspace.rs`. Local changes, including a Work review, can finish without an active model. The Agent host handles live execution. It leaves ordinary user input on the native path and adds only the context authorized for that task. Neither graph starts a task by itself. A restored record cannot establish live process authority or authorize a retry after an uncertain result.

Use [Runtime architecture](../architecture/runtime-architecture.md), [Agent coordination](../architecture/chief-coordination.md), [ProcessGeneration](process-generation-authority.md), and [ProviderAttempt](provider-attempt-authority.md) for current implementation boundaries.
