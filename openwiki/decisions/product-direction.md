---
type: Decision
title: "Product direction, client architecture and feedback across iterations"
description: "The Rust and NSH client decision, macOS cutover, account preservation and feedback across projects and accounts."
tags: [decodex, product, assistant, work, feedback, research, forecasting, nsh, macos, architecture]
verified:
  - by: openwiki/0.10.1
    at: 2026-12-21T15:16:35.274Z
sources:
  - id: openwiki-source-33ae8d32cc179d343274671d
    resource: repo://apps/decodex-cli/src/service.rs
  - id: openwiki-source-bb00b4ac55e7582d5a15e8a4
    resource: repo://apps/decodex-client/Cargo.toml
  - id: openwiki-source-82eabf80f5f4afad5a926220
    resource: repo://apps/decodex-client/src/main.rs
  - id: openwiki-source-991553c8d747a54ecf5a9376
    resource: repo://crates/decodex-core/src/work.rs
  - id: openwiki-source-6230c010baca677fa60c32c1
    resource: repo://crates/decodex-protocol/src/client.rs
  - id: openwiki-source-13f64682e8d77fd2c031de39
    resource: repo://crates/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-82e4f987f46e34e31621081e
    resource: repo://crates/decodex-runtime/src/auth_projection.rs
  - id: openwiki-source-e159160ccb74d828d08c541f
    resource: repo://crates/decodex-runtime/src/native_board.rs
  - id: openwiki-source-003f00974f49a9f106bbcbea
    resource: repo://database/schema.sql
  - id: openwiki-source-7c3b932da49e58b50b150e50
    resource: repo://database/src/development_reset.rs
  - id: openwiki-source-28af4781ad8d9558410630da
    resource: repo://database/src/works.rs
  - id: openwiki-source-c0eb738b42368debe7ef7545
    resource: repo://database/src/works/commands.rs
  - id: openwiki-source-3b57179b92b257bc3fff51a1
    resource: repo://scripts/macos/stage_decodex_app.sh
generated: { by: "codex", at: "2026-12-21T15:16:35.274Z" }
---

# Product direction, client architecture and feedback across iterations

Decodex should help people manage ongoing work across projects and accounts. A person who returns after months away should be able to answer three questions. What changed? What needs my decision? What can continue with the evidence we already have?

This page defines the direction for the redesign. The examples are acceptance scenarios for future work. The [Work contract](project-agent-work.md), [Assistant lifecycle](assistant-lifecycle.md) and [native integration scope](upstream-product-scope.md) describe current behavior.

## Client architecture and macOS cutover

**Decision.** Use one Rust client built with [Longbridge Native Shell](https://nsh.dev/docs/rust/) (NSH). Use its AppKit backend directly. This gives us one component model for conversation lists, selectable text and streaming Markdown. Keep the platform code needed for window behavior, sound, accessibility and system materials. Do not ship a second GPUI client, a GPUI compatibility renderer, a JavaScript runtime or a separate SwiftUI implementation. The active executable is `decodex-client`. It uses the Rust NSH crates and the macOS backend. See [Desktop workspace](../architecture/desktop-workspace.md) for layout ownership. The toolkit choice does not certify visual parity.

Only macOS is in scope for this cutover. Windows, iOS, iPadOS and other clients are future plans. Keep device-specific interaction separate from the service. The current service accepts local clients of the same OS user. A remote profile cannot open a session. Future device access needs its own pairing and authorization design.

| Owner | Responsibility |
| --- | --- |
| NSH client | Render the desktop, menu bar, conversation and Work views. Preserve selection, drafts, input composition, scroll position and animation continuity. Send typed requests and consume live revisions and saved history. |
| Local Rust service | Own account selection, credentials, access decisions, schedules, Work and external action receipts. Use one authorized query for each view and Assistant tool. Apply access rules before sorting, paging, counting or generating a summary. |
| Codex adapter | Check the installed runtime and use supported app-server operations. Keep native thread, turn and item identities. Reconcile uncertain sends before retrying them. |
| Codex | Own ordinary conversations, language, context, execution, approvals, temporary helpers and supported messaging. Add coordination context only for an active assignment or an explicit Assistant responsibility. |

The client and the CLI use the same service. Keep one execution path for direct chat and managed work. Store outcomes and their dependencies independently of the thread tree. A completed turn alone cannot release an input that needs a decision. Retire superseded UI, dependencies, build patches and unused dispatch paths when their responsibilities have moved. Keep working integrations and their regression checks.

### Account preservation

Keep SQLite. Separate durable account storage from resettable workspace state. The current credential records depend on account identities and credential write operations. A single shared Codex sign-in represents only one account. Preserve every account, credential, refresh association, selection policy and the current sign-in. Keep credentials in the service. A quota change does not grant access to another project's content.

The development cutover can discard old Decodex conversations, Work, drafts, execution state and caches. It requires no general historical reader. Never clear the whole database to achieve this. Leave project files and unrelated native sessions intact. Verify the account set and usable sign-ins after restart before retiring the source store. If verification fails, retain the original and report the failed check. Use synthetic credentials for destructive tests.

The development reset checks for active turns in a transaction. It retains account records, command receipts, account policy, settings and project registrations. Installing or testing the desktop does not require this reset.

### Release criteria for macOS

Use the last desktop before the port as the visual reference. Match [interface geometry and motion](../architecture/design-language.md) in light and dark appearances at the same bounds, display scale and content. Use native Liquid Glass on supported systems. Check the material against moving content, its mask, tint, corners, vibrancy, window focus and hit testing. Preserve the existing fallback and system accessibility settings.

Compare frames during sidebar, panel, activity island, composer and step transitions. Reverse each transition before it settles. Check hover dwell, keyboard focus, reduced motion, scrolling during output, selectable error text and live-to-history handoff. Verify a long conversation, a user decision, a multi-step tool run, the menu bar and account switching. A successful build or a still image alone cannot establish parity.

## What to build on

- Each Work has a stable identity, one accountable Agent and a current set of requirements. A Result identifies its source and the requirements it used. Completion requires the owner's assessment. The owner can reuse an older Result for the same Work after checking it against the current requirements.
- The personal Assistant can read a limited Work overview. When it renews its context, it receives the current mandate, teams and scheduled duties. The original decisions retain their authority.
- Decodex reads local Codex Board posts for the relevant conversation tree. Codex owns the posts. A discussion can inform a decision. It cannot by itself complete Work or authorize an action.

## What the redesign should make easier

**Decide where to focus.** Give the user one personal Assistant for an overview of authorized work. Distinguish decisions that need the user from waits for other people or data. Identify the account and project before the user acts. Preserve each account's access rules, including for summaries. Let the user open a direct chat without involving the Assistant.

**Follow the work.** Show which outcome needs which Result or decision. Explain what is waiting and what can proceed in parallel. This view must work with one Agent. Keep the Agent tree for inspecting who did what. An existing Agent can serve as Project Lead when coordination helps. Avoid a permanent role for every step.

**Keep execution native.** Use Codex for ordinary conversations, context, permissions, recovery, temporary Subagents and supported messaging or Board tools. Use Decodex for durable Work, access to shared evidence, dependencies and user decisions. Keep simple conversations lightweight. The user need not create a project, draw a graph or select a team to ask a question.

## Revisit a decision when evidence changes

Use this process for forecasts, recurring tasks and decisions that may change with new evidence.

1. **Preserve the starting point.** Keep the goal, success criteria, dated sources, assumptions and uncertainty with the original Result. Record what could change the conclusion and which observation, event or date would make a check useful. A suggested check requires user authority before the Assistant schedules it.
2. **Separate delivery from later effects.** A report can meet its delivery criteria today while a prediction remains unverified. Compare later observations with the original criteria. Distinguish a user preference, a factual correction and an observed outcome. If the evidence is missing or incomparable, leave the effect unknown.
3. **Show the impact.** Keep the original judgment visible. Identify what changed, what still holds, which downstream decisions need review and why. Reassess affected Results. A review alone cannot reopen completed Work, change the goal or repeat an external action.

## Check whether a better method transfers

An individual correction can fix today's answer. Improving the method requires a second check. Keep the proposed change with the failure that motivated it, the scope where it may help and a way to compare it with the previous approach. Bring it to the next comparable task with permission to use the evidence.

Compare both methods on fresh cases using the same criteria. Preserve mixed or inconclusive outcomes. Keep, narrow or retire the change as evidence accumulates. One favorable outcome does not establish a general rule. A lesson from one project cannot change another project's instructions or permissions.

## Acceptance scenarios for the redesign

These examples use fictional data.

| Scenario | What a returning user should see | How to test the next iteration |
| --- | --- | --- |
| Research | Nine articles trace to one survey. Keep the survey and flag the claim of independent confirmation. Identify conclusions that rely on it. | Group a new set of citations by original data source. Compare the old and new counts with an independent audit. |
| Investment research | A delivered report projected at least 20% growth in subscription revenue. A comparable filing reports 12%. If only total revenue is available, the forecast remains unverified. | Record both forecasts before the next filing. Compare errors on the same metric and period. Keep the original forecast even if the method changes. |
| Event planning | Attendance rises from 60 to 80. Check venue capacity and catering before approving the revised budget. Keep unaffected work and existing booking receipts. | Confirm that the changed inputs reach both estimates. Verify that the review produces no duplicate booking. |
| Software | Users open fewer approval details, but selection accuracy is unknown. Keep the original success criterion of selecting the right request. | Compare both versions on fresh cases with similar names. Measure correct choices as well as detail views. |

**Handoff check.** Start a fresh authorized conversation without the prior transcript. It should recover the original decision, cite its evidence, explain the new observation and identify the next useful check. If a source is unavailable, it should say what remains unknown. Repeat with an account that lacks access and check that no restricted content appears.
