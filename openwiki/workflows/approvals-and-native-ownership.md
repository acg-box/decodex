---
type: Reference
tags: [decodex, architecture]
title: "Approvals and native request ownership"
description: "Complete request evidence, native child ownership, Guardian observations and explicit decisions."
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T08:42:49.159Z
sources:
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-02d3ae9f81df3d07c13f659c
    resource: repo://apps/decodex-client/src/composer/creation_defaults.rs
  - id: openwiki-source-85bda217d74cf8d41aad24cc
    resource: repo://apps/decodex-client/src/composer/options.rs
  - id: openwiki-source-66b800d93c5373e8e2dd2b23
    resource: repo://apps/decodex-client/src/requests.rs
  - id: openwiki-source-c4be380216954ee5555c7ba3
    resource: repo://apps/decodex-client/src/requests/approvals.rs
  - id: openwiki-source-a36a5dec1722b98088801a8a
    resource: repo://apps/decodex-client/src/requests/forms.rs
  - id: openwiki-source-e3755e6113e0bf0d940de34a
    resource: repo://apps/decodex-client/src/requests/tests.rs
  - id: openwiki-source-db677a1a49d79aa582cd4f1f
    resource: repo://apps/decodex-client/src/settings/agents.rs
  - id: openwiki-source-213a313c7b1a4ae120f9a3fb
    resource: repo://apps/decodex-client/src/work/guardian.rs
  - id: openwiki-source-49b48f654b16080350348cbe
    resource: repo://apps/decodex-client/src/work/reply.rs
  - id: openwiki-source-95fea1bcf35b7fb00febe531
    resource: repo://packages/decodex-core/src/permissions.rs
  - id: openwiki-source-0fe4a093d2535e867a220932
    resource: repo://packages/decodex-database/src/agent_guardian.rs
  - id: openwiki-source-f481660441a21bcc4441f1b8
    resource: repo://packages/decodex-database/src/assistant.rs
  - id: openwiki-source-1b68d2cf70725f1bf4dc6289
    resource: repo://packages/decodex-database/src/guardian_settings.rs
  - id: openwiki-source-28588acfd35271f8c19f51eb
    resource: repo://packages/decodex-runtime/src/agent_permissions.rs
  - id: openwiki-source-b6c7e1ff59c73b0e854405e3
    resource: repo://packages/decodex-runtime/src/agent.rs
  - id: openwiki-source-1980c27cade944e9e6241eea
    resource: repo://packages/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-0459cac06ba03e8f53d6dfac
    resource: repo://packages/decodex-runtime/src/agent/global_guardian.rs
  - id: openwiki-source-04b97d5dba0e5fdfd028ddee
    resource: repo://packages/decodex-runtime/src/agent/guardian_details.rs
  - id: openwiki-source-63ff4388fc5243c0dc54561c
    resource: repo://packages/decodex-runtime/src/agent/native_settings.rs
  - id: openwiki-source-0bb19c6e2188edbd42bcf944
    resource: repo://packages/decodex-runtime/src/agent/native_subagents.rs
generated: { by: "codex", at: "2027-01-02T08:42:49.159Z" }
---

# Approvals and native request ownership

The implemented [Assistant lifecycle](../decisions/assistant-lifecycle.md) preserves these owners during context renewal. The service checks local and native idle state, pending approvals/questions, claimed delivery, retries, live voice, native Goals and children before creating a successor. Exact question answers and canonical edited inputs remain with their existing native thread. An unsupported anonymous permission policy defers renewal rather than changing its execution permissions. A bootstrap or Memory entry cannot answer a human-owned request.

## Authority

Codex enforces native permissions, tool policy and provider execution. Decodex presents complete evidence and sends an explicit decision for the current request. A rendered panel, saved setting or Guardian observation is not execution permission.

Native child requests resolve through verified thread-spawn ancestry to the local owner. The resolver bounds traversal and rejects cycles or mismatched parents. A fork alone does not establish child authority, and inspecting a child does not grant it local manager-tool authority.

## Respond in the composer

A pending command, permission request or question uses the input area of its conversation. It keeps the user's message draft. These native requests take priority over a task question selected from Notifications or Overview. Saving a task answer cannot approve a command. Check the reason and open **Command** to inspect or copy the exact command. Keep the decision buttons in reach while the command scrolls. Use the decisions that Codex offers for that request.

A local command can start collapsed if it has one short reason and a choice to allow it once. Open the details first for terminal input, a remote environment, extra permissions, a network approval or unfamiliar decisions. An empty or multiline reason also opens the details. The reason describes the request. It does not change the command or prove that it is safe.

For a [Grok contribution](../decisions/assistant-lifecycle.md#ask-grok-for-a-contribution), check the task, the exact text and the Ultra usage notice in the composer. **Send to Grok** answers the required MCP field in one step. **Cancel** declines this request. The shortcut applies only to the matching Decodex form.

When the request leaves the pending list, clear its details even if the same turn continues. Ignore a late response for that request. This keeps old controls out of the next decision.

## Complete evidence before a decision

Large approvals use bounded pages and durable payload records rather than a clipped preview as decision input. The selected request, turn, connection, account and process must still match the reviewed evidence. Read-only history may survive resolution; it cannot authorize a new response to an old request.

Guardian evidence is durable and can contain conflicts. It does not wake work or mark a task complete. Explicit continuation for a misalignment finding must match the current finding and checkpoint. A stale callback cannot dismiss a newer block.

## Conversation permissions

**Settings > Agents > Conversations > Default permissions** applies to new conversations and the first turn of an unbound Assistant. The composer shield follows that default until you make a choice for the draft. An explicit draft choice survives reopening and takes priority over later changes to the default. The shield offers Ask for approval, Approve for me, Full access and Read-only. Speed is a separate model option.

Ask for approval sends eligible native requests to the human. An Agent cannot impersonate the answer. Approve for me routes eligible requests to the native reviewer, which can allow or deny the action. Full access selects the native unrestricted profile; Read-only selects the inspection profile. Native filesystem, network, tool and managed policy remain authoritative.

The service reviews the exact thread, current permission facts and allowed profiles before reserving one native selection. A queued update is not proof of application; native readback supplies the effective result. Unconfirmed writes are not retried automatically. Managed restrictions remain visible.

Changes apply through native thread settings. Active turns and pending approvals keep native ownership. Native children inherit their parent's settings; independent conversations use their own settings. Several Works in one conversation do not gain separate sandboxes. Independent Collaboration does not transfer the other Agent's execution authority.

Global Guardian controls only optional Review Details. It does not overwrite conversation permissions. Saved permission, Hook and App connection settings remain configuration controls with separate observed outcomes. See [models and settings](models-and-settings.md).

## Optional Review Details

The selected runtime exposes private reviewer records without adding them to parent canonical history. The observer verifies the private Guardian source, exact reviewer thread/turn and owned parent ancestry. It retains only native assistant output and item-free terminal metadata. Raw reasoning frames are excluded.

The runtime does not expose an exact action Review ID for those private records. The UI states **No confirmed action association** and never associates the latest action by timing. A record does not grant permission, complete Work, clear the parent's active turn, start a turn or replay an action. A private interruption remains private lifecycle evidence.

Retention is bounded to 128 records at 64 KiB each. The snapshot includes the newest 32 short previews; the exact selected record is read separately. Raw-event configuration takes effect when a native source loads. The selected protocol cannot enable a raw subscription through resume. After a completed review, the service can instead recover exposed output from native history: it checks up to 32 same-directory private candidates and five turns each, verifies the parent, and retains no raw reasoning. Reconnect gaps remain explicit. Turning observation off stops new records without deleting saved review history or deciding approvals. Review Details is diagnostic output, not a complete private reasoning transcript.

## Boundaries and tests

The [Guardian contract](../decisions/project-agent-work.md#global-guardian-decision) keeps private observation separate from execution policy. Synthetic fixtures cover native permission readback and resume, private reviewer identity, parent-history isolation and opt-out. Earlier global-switch qualification remains historical evidence. Local tests cover bounds, stale receipts, protocol and UI controls. See [acceptance boundaries](../testing/upstream-acceptance-boundaries.md#project-agent-work-and-global-guardian) for actual counts and limits.

Child browser-auth and user-input handoff still need their own exact native interaction evidence; ancestry and permission tests do not establish all interactions. The later [source-built acceptance](../testing/upstream-acceptance-boundaries.md#source-built-real-provider-acceptance) exercises a real provider in one controlled scenario. It does not establish installed-app behavior or general model judgment.

Start with `agent/native_subagents.rs`, `agent/guardian.rs`, `agent/global_guardian.rs`, the large-request payload owner and their native tests. See [tools and integrations](../integrations/tools-plugins-and-apps.md).
