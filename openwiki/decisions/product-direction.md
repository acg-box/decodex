---
type: Decision
title: "Product direction and feedback across iterations"
description: "How the Assistant helps people manage ongoing work, revisit decisions and test improvements across projects and accounts."
tags: [decodex, product, assistant, work, feedback, research, forecasting]
verified:
  - by: openwiki/0.10.1
    at: 2026-12-21T13:15:44.108Z
sources:
  - id: openwiki-source-991553c8d747a54ecf5a9376
    resource: repo://crates/decodex-core/src/work.rs
  - id: openwiki-source-13f64682e8d77fd2c031de39
    resource: repo://crates/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-e159160ccb74d828d08c541f
    resource: repo://crates/decodex-runtime/src/native_board.rs
  - id: openwiki-source-28af4781ad8d9558410630da
    resource: repo://database/src/works.rs
  - id: openwiki-source-c0eb738b42368debe7ef7545
    resource: repo://database/src/works/commands.rs
  - id: openwiki-source-d09dfdea9b65815f3a76b46c
    resource: repo://database/src/works/tests.rs
generated: { by: "codex", at: "2026-12-21T13:15:44.108Z" }
---

# Product direction and feedback across iterations

Decodex should help people manage ongoing work across projects and accounts. A person who returns after months away should be able to answer three questions. What changed? What needs my decision? What can continue with the evidence we already have?

This page defines the direction for the redesign. The examples are acceptance scenarios for future work. The [Work contract](project-agent-work.md), [Assistant lifecycle](assistant-lifecycle.md) and [native integration scope](upstream-product-scope.md) describe current behavior.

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
