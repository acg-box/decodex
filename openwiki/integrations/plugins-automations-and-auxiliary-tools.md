---
type: Reference
title: "Native integrations, automations and auxiliary tools"
description: "Native integrations, automations and auxiliary tools"
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-01T19:18:25.562Z
sources:
  - id: openwiki-source-084dda009fcdfaf0e961968c
    resource: repo://apps/decodex-client/src/catalog.rs
  - id: openwiki-source-11b45efed81072ca9b970974
    resource: repo://apps/decodex-client/src/menu.rs
  - id: openwiki-source-f1814041f71d2891eea4256e
    resource: repo://apps/decodex-client/src/settings/memory.rs
  - id: openwiki-source-ca3614b6b603cc3c5850241e
    resource: repo://apps/decodex-client/src/sidebar.rs
  - id: openwiki-source-4e0b0cb63b5a53af88a53255
    resource: repo://apps/decodex-client/src/sidebar/catalog/page.rs
  - id: openwiki-source-a0589b1498c70bafd35af885
    resource: repo://apps/decodex-client/src/work/automations.rs
  - id: openwiki-source-fa918b86cc8264a5f61da068
    resource: repo://apps/decodex-client/src/work/automations/link.rs
  - id: openwiki-source-d7a592edc59b5f435b69664d
    resource: repo://apps/decodex-pro-bridge/src/events.rs
  - id: openwiki-source-9975fc5f5db6093ebb82a330
    resource: repo://apps/decodex-pro-bridge/src/lib.rs
  - id: openwiki-source-14193a66abfb7d3230f476bf
    resource: repo://automations/portfolio.toml
  - id: openwiki-source-7dcbb082d2502f1ec4386c39
    resource: repo://automations/upstream/prompts/maintainer.md
  - id: openwiki-source-5a08e742019d2186c5147313
    resource: repo://packages/decodex-database/src/agent_output.rs
  - id: openwiki-source-f481660441a21bcc4441f1b8
    resource: repo://packages/decodex-database/src/assistant.rs
  - id: openwiki-source-e699cc794d0f64ef49433a6b
    resource: repo://packages/decodex-runtime/src/agent_integrations.rs
  - id: openwiki-source-b6c7e1ff59c73b0e854405e3
    resource: repo://packages/decodex-runtime/src/agent.rs
  - id: openwiki-source-af59331de188e4c4b526e374
    resource: repo://packages/decodex-runtime/src/ragflow.rs
generated: { by: "codex", at: "2026-12-28T07:29:16.868Z" }
---

# Native integrations, automations and auxiliary tools

## Agent integrations

The service reads MCP status, installed plugins and installed Apps independently from native app-server. It reads the selected thread before and after the query and requires the same absolute working directory and live settings guard. Unsupported, unavailable and capacity-exceeded results remain distinct. A failed optional inventory does not prove that no tools are installed.

Plugin installation and connection configuration belong to Codex. Decodex retains read-only observations, native forms, resource links and task references. Inventory is not installation authority. UI clients do not copy credentials, directly edit native configuration, or substitute host files for account-owned state.

## Automation boundary

`automations/portfolio.toml` defines one daily task, the upstream Maintainer. It inherits the `ACTIVE` status from the portfolio. Pause the task during manual source catch-up. Resume it only with explicit user authorization. The Content Manager and Xurl Publisher schedules and prompts are retired. Desired configuration does not prove host registration or execution, and a documentation refresh must not resume a paused host task. The retired upstream Reviewer and Health roles are not active requirements. Agent follow-up events are a separate service behavior.

```sh
python3 automations/decodex/scripts/config/render_automation_plan.py --json
python3 automations/decodex/scripts/config/evaluate_automations.py --repo-only --json
cargo +stable make test-automations
```

Do not assume an OpenWiki scheduled workflow exists from an old setup comment. See [Wiki maintenance](../operations/wiki-maintenance.md).

### Desktop Automations

Select **Automations** directly below **Assistant** in the left sidebar to open its workspace page. Use **Back** and **Forward** to move through workspace history. **Scheduled** lists Assistant duties, Agent duties, and Work checks with an upcoming run. **Past schedules** lists tasks with recorded runs and no upcoming run, including completed and canceled schedules. Choose **Find older schedules** to look for more entries.

Select a schedule to see its timing and **Latest run**. Past schedules show the most recent recorded result and its scheduled time in the list. This time does not indicate when the run finished. For a change check, **Next check** shows when Decodex will inspect the task. **Run when** shows **The task changes**. Use **Open task** to inspect that goal. Expand **Instructions** or **Last recorded instructions** when needed.

Check **Latest run** first. A failure can include the recorded error from the exact thread and turn. If no error is available, check the receiving chat for partial results before retrying. **Find chat in Archived** previews only the linked chat. Choose **Open read-only** to read it or **Unarchive and open** to continue it. **Earlier runs** lists the other records newest first. Select a run to expand it in place. **Delivered** means the journal confirms delivery and has no terminal result yet. **Show older runs** loads more runs for the selected schedule. Resize the window or switch to another schedule and back. The reader keeps the loaded runs, expanded run and scroll position for each schedule in this session. A pending cancellation confirmation closes when you change schedules. The reader shows a message if that schedule has no recorded runs. In a narrow window, select **Back to schedules** to return to the schedule list. Cancellation stops future runs and keeps earlier records, including runs in archived chats. The history omits records for confirmed deleted threads.

In a chat, select **Scheduled follow-up** above **Steps**. Decodex checks the original thread and turn before it opens the exact run on the **Automations** page. The details pane shows the original scheduled time and the saved instruction when available. Choose **View schedule** to open the schedule and its other runs. Use **Back** to return to the chat with its unsent draft intact. If the lookup returns no receipt, the chat stays open and **Scheduled follow-up** becomes a plain label for that conversation view.

## Pro research component

The optional Pro research component uses Decodex's Rust bridge, Chrome extension and native host. Requests retain stable IDs, immutable input and send receipts. A completion subscription supplies advisory update hints; the saved request receipt remains authoritative after a lost or repeated hint. Waiting for that local connection makes no model call and cannot send a research question. The Agent Inbox carries the resulting completion evidence to its original requester for assessment.

The implemented [Assistant lifecycle](../decisions/assistant-lifecycle.md) uses the existing Inbox and host tick for independent user-delegated duties. Optional RAGFlow knowledge and Memory use a separate scoped HTTP adapter and direct-user configuration. These duties do not register a repository maintenance schedule or create a generic event bus. Pro request receipts retain their existing owner.

## Auxiliary product boundaries

Radar owns bounded research artifacts, source bundles and local evidence retention. Publisher owns candidate records, reservations, xurl effects, budgets and readback. Neither owns the application database, Agent threads, or account selection.

The retained static-site source is outside the current upstream-maintenance scope; the site is retired pending a separate redesign. Its source presence does not imply a live publication obligation. Local caches under `.agent/automations/`, build outputs, account state and credentials are not public site inputs.

`Decodex.app` is the sole GUI. Its Swift menu bar and native client library are in-process components. The local helper is `decodex serve`. See [Runtime architecture](../architecture/runtime-architecture.md), [Radar and Publisher contracts](radar-publisher-contracts.md), and [Subscription voice](subscription-voice.md).

For tool observations, native forms and the retired local management boundary, use [Tools and connections](tools-plugins-and-apps.md).
