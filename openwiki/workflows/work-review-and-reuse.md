---
type: Guide
title: "Review and reuse Work"
description: "Keep an answer, check what other decisions depend on it and compare it with later evidence."
tags: [decodex, work, feedback]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-22T19:47:51.271Z
sources:
  - id: openwiki-source-9f74f8cc21d2fa33e52b5171
    resource: repo://apps/decodex-cli/src/agent/work.rs
  - id: openwiki-source-388832889562de53e30a3c5e
    resource: repo://apps/decodex-client/src/sidebar/search.rs
  - id: openwiki-source-471604eaa6ea219a765af16a
    resource: repo://apps/decodex-client/src/work.rs
  - id: openwiki-source-5bbcc0170452662735337e0b
    resource: repo://apps/decodex-client/src/work/assessment.rs
  - id: openwiki-source-158b4da4b910f6b084cab207
    resource: repo://apps/decodex-client/src/work/drafts.rs
  - id: openwiki-source-7c62754dd8954a85c75c4d47
    resource: repo://apps/decodex-client/src/work/evidence.rs
  - id: openwiki-source-e4a47fe3dc5e0a337002a867
    resource: repo://apps/decodex-client/src/work/feedback.rs
  - id: openwiki-source-f0b374235867dce696e3a5f4
    resource: repo://apps/decodex-client/src/work/feedback/editor.rs
  - id: openwiki-source-2abe084d20cbd637b45a6b3f
    resource: repo://apps/decodex-client/src/work/graph.rs
  - id: openwiki-source-6164356d78f6413d105e67d0
    resource: repo://apps/decodex-client/src/work/inputs/check.rs
  - id: openwiki-source-985001fb00276d882feeb29a
    resource: repo://apps/decodex-client/src/work/inputs/picker.rs
  - id: openwiki-source-4901f461c0c4082c91c7cb5b
    resource: repo://apps/decodex-client/src/work/keep.rs
  - id: openwiki-source-9ae6e89df547eb5a4aad9f27
    resource: repo://apps/decodex-client/src/work/list.rs
  - id: openwiki-source-5c6a67850ae4e9439aabbf3f
    resource: repo://apps/decodex-client/src/work/overview.rs
  - id: openwiki-source-23291ec1d6fd44bed7d670fd
    resource: repo://apps/decodex-client/src/work/overview/flow/layout.rs
  - id: openwiki-source-d4e968c1024860db46d0974a
    resource: repo://apps/decodex-client/src/work/review.rs
  - id: openwiki-source-720a745d503e0e60ebcad0c5
    resource: repo://crates/decodex-runtime/src/agent_detail.rs
  - id: openwiki-source-6085af9603cb7ac0ff3ef1cf
    resource: repo://crates/decodex-runtime/src/work_portfolio.rs
  - id: openwiki-source-003f00974f49a9f106bbcbea
    resource: repo://database/schema.sql
  - id: openwiki-source-a81d734fe9cb41496b391d70
    resource: repo://database/src/works/feedback.rs
  - id: openwiki-source-0e690ee673d43111221d6483
    resource: repo://database/src/works/inputs.rs
  - id: openwiki-source-50473e60e84bcfcf735ccfab
    resource: repo://database/src/works/tests/feedback.rs
  - id: openwiki-source-e66b948862932de268e5c57b
    resource: repo://database/src/works/tests/inputs.rs
  - id: openwiki-source-a62707ee597411e930158c97
    resource: repo://database/src/works/tests/inputs/observations.rs
  - id: openwiki-source-b9dc16f5ca1e68d38439c3e1
    resource: repo://database/src/works/tests/review.rs
generated: { by: "codex", at: "2026-12-22T19:47:51.271Z" }
---

# Review and reuse Work

Use Work when an answer needs a decision, evidence or a later check. For example, an event plan predicts that 80% of registered guests will attend. You can accept a well-supported forecast today and still need to check it after the event.

## Start with a goal

1. Open **Work** in the sidebar or press Command-K. Choose **New Work…**. To keep a goal in a project, select that project in Work before you create the goal.
2. Check the owner. If two Agents have the same name, match the number with the Agents graph. In an empty profile, use **Set up Assistant**. You can enter the goal and completion criteria before setup.
3. Choose **Save Work**. This creates a local record without starting a task. To capture a choice, open the goal and select **Add decision**. Enter the question and choose **Save question**.

Press Command-B to see **Needs you**. Select the question, enter the decision and choose **Record answer**. To switch tasks before finishing, return to the same goal in this session. **Hide question** keeps unfinished text available through **Resume question**. Quitting the app or switching service sessions ends this recovery.

## Keep a response

1. Open the original conversation after the answer finishes.
2. Press Command-K and choose **Save last response as Work…**. Check the answer, goal and completion criteria. Specify the measure, time period and source you expect to use.
3. Choose **Save Work**. This records the answer without sending another prompt. If the status is uncertain, look in Work before trying again.
4. In Work, resolve outstanding decisions and check required inputs. Choose **Review results…**, select the evidence you checked and explain how it meets the criteria. Record any limitations. Choose **Mark complete**.

A decision records a choice. It does not authorize a purchase, a message or another action. If you want the Assistant to track progress, use **Share status…**. This shares the title, owner, identifiers and status for the current requirements. It leaves the questions, answers and evidence private.

## Check an input before relying on it

Open the dependent Work, such as the catering budget. Choose **Add input…** and find the attendance forecast. Select it and choose the effect.

| Choice | Effect |
| --- | --- |
| **Add reference** | Keep the source available for reading. Work can continue. |
| **Require input** | Block new assignments and completion until someone checks the required evidence. |

Open the input, select the current decision or accepted result, record why it applies and choose **Confirm input**. Check the source again if its requirements change. Previously authorized assignments can continue when all required inputs are ready. Removing a link retains the two Works and earlier checks.

Select **Check inputs** in the Work status filter to find affected goals. Press Command-J and choose **Work** to follow a required input to its consumers. If the venue and the caterer both need the final attendance, check the recorded number for each one. Confirming the room capacity leaves the catering check open.

Choose **Agents** in the same [Dock](../architecture/desktop-workspace.md#information-hierarchy) to see who exchanged information. **Show latest reply** can help you find an Agent's public answer. A more recent reply can belong to another turn. Open the source before you rely on it. Only an explicit Work input links the outcomes.

## Compare a result with later evidence

On the accepted result, choose **Plan review…**. Enter an expected outcome and date. For example, compare checked-in attendees with registrations for the same event. A due review appears under **Review due** in Work. No Agent starts automatically. You can cancel a planned review without deleting the delivery.

Choose **Compare outcome…** and record the observation date, finding and source. If you leave the form, use **Resume comparison…** in the same session to recover the text. Check the choice before you select **Save comparison**. Only the user can record this feedback.

| Observation | Choice |
| --- | --- |
| 80 of 100 registered guests arrived, matching the forecast. | **Met expectation** |
| 63 of 100 arrived under the same counting rule. | **Missed expectation** |
| The check-in report is unavailable. | **Missing evidence** |
| The report includes walk-ins and does not distinguish registrations. | **Not comparable** |

Use a date on or before today. Include a source except for **Missing evidence** or a preference. Use **Add feedback…** for a factual correction or a preference that does not need a scheduled comparison. A preference stays with the result. You can copy it into a later request.

## Revise or reuse

A missed expectation or factual correction can put a direct required input back into review. Open **Check new evidence** on the affected Work and inspect the changed result. Earlier acceptance stays on record. Feedback does not rewrite the original forecast, silently change every later plan or grant permission to act.

Use **Revise requirements…** if the intended outcome changes. **Save revision** reopens the Work and preserves earlier decisions and deliveries. To retain a previous result, choose **Check for reuse…**, explain why it still applies and choose **Use for these requirements**.

## Inspect without changing Work

Use the same service from the CLI. Replace `WORK_ID` with a returned identifier.

```sh
decodex --output json agent work --filter due
decodex --output json agent work --filter inputs
decodex --output json agent work --id WORK_ID
```

Use `--after` with the returned cursor for the next page. See [Project, Agent and Work](../decisions/project-agent-work.md) for ownership and [local database operations](../operations/local-database.md) for persistence.
