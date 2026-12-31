---
type: Guide
title: "Review and reuse Work"
description: "Keep an answer, check what other decisions depend on it and compare it with later evidence."
tags: [decodex, work, feedback]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-31T19:49:43.277Z
sources:
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-6cd357ac4689faa2d8166501
    resource: repo://apps/decodex-client/src/islands/status.rs
  - id: openwiki-source-388832889562de53e30a3c5e
    resource: repo://apps/decodex-client/src/sidebar/search.rs
  - id: openwiki-source-8e87f3d266951e874ea0e094
    resource: repo://apps/decodex-client/src/timeline.rs
  - id: openwiki-source-471604eaa6ea219a765af16a
    resource: repo://apps/decodex-client/src/work.rs
  - id: openwiki-source-5bbcc0170452662735337e0b
    resource: repo://apps/decodex-client/src/work/assessment.rs
  - id: openwiki-source-3e596717fd0d64836e12965d
    resource: repo://apps/decodex-client/src/work/delivery.rs
  - id: openwiki-source-158b4da4b910f6b084cab207
    resource: repo://apps/decodex-client/src/work/drafts.rs
  - id: openwiki-source-7c62754dd8954a85c75c4d47
    resource: repo://apps/decodex-client/src/work/evidence.rs
  - id: openwiki-source-e4a47fe3dc5e0a337002a867
    resource: repo://apps/decodex-client/src/work/feedback.rs
  - id: openwiki-source-f0b374235867dce696e3a5f4
    resource: repo://apps/decodex-client/src/work/feedback/editor.rs
  - id: openwiki-source-bda336dd60fd8a79b9eba391
    resource: repo://apps/decodex-client/src/work/feedback/methods.rs
  - id: openwiki-source-28aeae6362f62ed0a6720dbe
    resource: repo://apps/decodex-client/src/work/files.rs
  - id: openwiki-source-2abe084d20cbd637b45a6b3f
    resource: repo://apps/decodex-client/src/work/graph.rs
  - id: openwiki-source-8811e47b715d35f9ee4cea9d
    resource: repo://apps/decodex-client/src/work/inputs.rs
  - id: openwiki-source-6164356d78f6413d105e67d0
    resource: repo://apps/decodex-client/src/work/inputs/check.rs
  - id: openwiki-source-985001fb00276d882feeb29a
    resource: repo://apps/decodex-client/src/work/inputs/picker.rs
  - id: openwiki-source-4901f461c0c4082c91c7cb5b
    resource: repo://apps/decodex-client/src/work/keep.rs
  - id: openwiki-source-ae59ae7b7e537998187b15ec
    resource: repo://apps/decodex-client/src/work/keep/methods.rs
  - id: openwiki-source-9ae6e89df547eb5a4aad9f27
    resource: repo://apps/decodex-client/src/work/list.rs
  - id: openwiki-source-5c6a67850ae4e9439aabbf3f
    resource: repo://apps/decodex-client/src/work/overview.rs
  - id: openwiki-source-7846d0d33dc64e48f7eae691
    resource: repo://apps/decodex-client/src/work/overview/flow.rs
  - id: openwiki-source-23291ec1d6fd44bed7d670fd
    resource: repo://apps/decodex-client/src/work/overview/flow/layout.rs
  - id: openwiki-source-86484951f673922b6bf72d8a
    resource: repo://apps/decodex-client/src/work/overview/inspector.rs
  - id: openwiki-source-2707db6496b2eb13039d5a41
    resource: repo://apps/decodex-client/src/work/overview/plans.rs
  - id: openwiki-source-ff8a789414eb0a20a4031ce6
    resource: repo://apps/decodex-client/src/work/relations/scene.rs
  - id: openwiki-source-49b48f654b16080350348cbe
    resource: repo://apps/decodex-client/src/work/reply.rs
  - id: openwiki-source-d4e968c1024860db46d0974a
    resource: repo://apps/decodex-client/src/work/review.rs
  - id: openwiki-source-2887e5d94a58be35ae914b0b
    resource: repo://apps/decodex-client/src/work/saved.rs
  - id: openwiki-source-d569fad38b6d7da93f10dc87
    resource: repo://apps/decodex-client/src/workspace.rs
  - id: openwiki-source-2f053c0df9d0cc6283e844f6
    resource: repo://packages/decodex-core/src/work/feedback.rs
  - id: openwiki-source-754d0a08f4f12589ecd28830
    resource: repo://packages/decodex-core/src/work/overview.rs
  - id: openwiki-source-cce5786f75d7c9c9ff2880cc
    resource: repo://packages/decodex-database/src/works/commands.rs
  - id: openwiki-source-8a0bc9c1569ac197b9fecb53
    resource: repo://packages/decodex-database/src/works/feedback.rs
  - id: openwiki-source-ee9ace0804c8e7e465fad2cc
    resource: repo://packages/decodex-database/src/works/inputs.rs
  - id: openwiki-source-6250185bfe582198f5b591a1
    resource: repo://packages/decodex-database/src/works/methods.rs
  - id: openwiki-source-061a00e3fbb260b9270b31b9
    resource: repo://packages/decodex-database/src/works/overview.rs
  - id: openwiki-source-e62e92136873fcb7705ebcaf
    resource: repo://packages/decodex-database/src/works/tests.rs
  - id: openwiki-source-91575f3df1fd218c8a034d4b
    resource: repo://packages/decodex-database/src/works/tests/inputs.rs
  - id: openwiki-source-868833d5e4f79d9c4151db3a
    resource: repo://packages/decodex-database/src/works/tests/inputs/observations.rs
  - id: openwiki-source-4a4db13475f3c1544b63c025
    resource: repo://packages/decodex-database/src/works/tests/method_checks.rs
  - id: openwiki-source-bdb1bc6a60130d64f5d13dfb
    resource: repo://packages/decodex-database/src/works/tests/reply.rs
  - id: openwiki-source-f161fa7b52a6580ab58da5d9
    resource: repo://packages/decodex-database/src/works/tests/review.rs
  - id: openwiki-source-50cd04e75e6f27447f404279
    resource: repo://packages/decodex-runtime/src/agent/work_manage.md
  - id: openwiki-source-fb40cb974208d69dfb1297e1
    resource: repo://packages/decodex-runtime/src/work_portfolio.rs
generated: { by: "codex", at: "2026-12-29T16:45:21.302Z" }
---

# Review and reuse Work

Use a task when an answer needs a decision, evidence or a later check. For example, an event plan predicts that 80% of registered guests will attend. You can accept a well-supported forecast today and still need to check it after the event.

## Start with a goal

Ask in chat or tell the Assistant what result you need. For example, ask for an attendance forecast and a way to check it after the event. If a reply already contains the forecast, you can keep that reply for review.

To specify a separate assignment yourself, search for **New task…** with Command-K or select it from the **All tasks** title menu. Check the project and owner. **Set up Assistant** creates an idle owner if needed. For a new goal, leave the optional criteria blank to check the result against your request. The owner receives the full goal.

**Save task** records the goal. To assign it later, open it and select **Start task**. **Save and start** sends the assignment and can use account quota. **Task queued** means that the assignment is waiting. Sending a second request can duplicate the assignment.

Open a task to see the question, blocker or result. From the sidebar preview, select **Full details**. The **Task actions** (…) menu holds occasional changes. To record a new question, choose **Add question…**, enter the question and select **Save question**.

Open **Notifications** or press Command-B for **Overview**. Select a task question. You can also choose **Answer** beside the question in the owner chat. Type your answer in the composer.

- To continue an eligible task, check the recipient and select **Send and continue**. This can use account quota. For example, you can allow a longer route to avoid stairs without leaving a draft in another chat. **Task queued** confirms that the owner has a request to process. Check the owner chat for the result.
- To record the answer without requesting a run, select **Save only** or **Save answer**. Enter in the chat answer field also saves only. If another question, plan or required input needs review, follow the next action on the task.

Your unsent message returns. Press Escape to go back without saving. If a native approval needs the composer, answer the task in the sidebar. For multiple questions, choose **View questions**. You can resume unsaved answers for the same question in the same service session. When you add a question, **Close** keeps unsaved text. Use **Task actions** → **Resume question…** to return to it. Quitting the app or switching service sessions ends this recovery.

Use [View all pending items](../architecture/desktop-workspace.md#decisions-and-deliveries) in Notifications to find decisions in other projects. Choose **View** → **All tasks** for the full list. Expand **Completed** and select the outcome to check its evidence.

To defer a goal, select **Task actions** → **Put on hold**. In the task list, choose **On hold** in the status filter to find it again. Open the goal and select **Release hold**. Clear the filter to see the current status. An unanswered decision still needs your answer. A task already running can still return a result during the hold.

## Review a plan before assigning work

1. Ask for a plan in the conversation. For example, ask how to check which of nine articles use independent sources.
2. Choose **Review plan** below the reply or in the right sidebar. Check the project, owners, intended results and dependencies. A proposal starts no assignments. Choose **Dismiss…** to discard it.
3. Choose **Save only** to wait. Select **View plan** below the original reply or find the plan by title in **All tasks** or Command-K. Choose **Review and start…** when ready. To begin directly from a proposal, choose **Start plan**.
4. Check which outcomes were assigned. An assignment can wait for delivery. Paused goals and unchecked dependencies can prevent work from starting. Inspect the original scope again if the Project was removed.

## Keep a response

1. Point to a completed answer or use the keyboard to focus the bookmark below it. Choose **Save reply**. The filled bookmark stays visible. You can also select the question in **Chat outline** and choose **Save reply** in Command-K.
2. Return to the original chat and open **Overview** (Command-B), or choose **Show saved replies** in Command-K. Under **Saved replies**, expand the entry. Each bookmark is a local reference for this account, project and thread. Saving a reply costs no model quota. It does not create an assignment or a memory.
3. Choose **Quote in draft** to add the original reply to an editable draft. If only part is available, the action says **Quote excerpt in draft**. When a native question is open, the quote waits in your regular draft. Answer or skip the question to see it.
4. Choose **Remove from saved replies** to remove the bookmark. A quote already in your draft stays there. Choose **New task…** only when you want to track a separate outcome.

A decision records a choice. It does not authorize a purchase, a message or another action. If you want the Assistant to track progress, use **Task actions → Share status…**. This shares the title, owner, identifiers and status for the current requirements. It leaves the questions, answers and evidence private.

## Check an input before relying on it

Open the dependent Work, such as the catering budget. Choose **Task actions → Add dependency…** and find the attendance forecast. Select it and choose the effect.

| Choice | Effect |
| --- | --- |
| **Add reference** | Keep the source available for reading. Work can continue. |
| **Require input** | Block new assignments and completion until someone checks the required evidence. |

Open the input, select the current decision or accepted result, record why it applies and choose **Use this answer**, **Use this result** or **Use selected evidence**. Check the source again if its requirements change. Previously authorized assignments can continue when all required inputs are ready. Removing a link retains the two Works and earlier checks.

Select **Check inputs** in the status filter to find affected goals. Choose **Map** from the task list title menu to follow a required input to its consumers. Tasks with no required link on this page appear as separate cards. If links extend beyond the page, select a task to see all its inputs. Opening a full record keeps the history groups open when you return to the same page. If the venue and the caterer both need the final attendance, check the recorded number for each one. Confirming the room capacity leaves the catering check open.

Open the **Agents** [Dock](../architecture/desktop-workspace.md#information-hierarchy) (Command-J) to see who exchanged information. **Show latest reply** can help you find an Agent's public answer. A more recent reply can belong to another turn. Open the source before you rely on it. Only an explicit Work input links the outcomes.

## Compare a result with later evidence

Read the answer in the conversation. To check the actual text, expand the filename or **Files** below the answer. [Review the files and their sources in place](../architecture/conversation-presentation.md#review-a-delivery-in-chat). Ask for edits in your next message. To compare two groups, open **Earlier files** under the original reply and **Files** under the revised reply. Confirm the version you want to keep. For example, “Use the combined visitor guide. Keep it private.”

For a saved text result with a **View result** link, follow that link. To find the same task later, open **Search and filter tasks**. Search by title, goal, criteria or result filename. Phrases from the current question, blocker, resume condition or delivery and feedback previews also work. This search reads local records. It does not read file contents or chat history.

For a single accepted text reply from the owner, the first view shows the complete original message when available. **Details** contains the acceptance summary, the original request and the sources. A saved summary is marked if Decodex cannot display the original. For a file delivery, select the filename to read supported text after a digest check. Expand **Subagent contributions** to see the checks behind the result.

Choose **Continue in chat** to reply in the owner's chat. Otherwise look for **Open original chat** on the task or in **Task actions**. For an archived chat, choose **Open read-only** to check the conversation or **Unarchive and open** to resume it. Check the message before sending. An existing draft stays in place. If the owner prepares feedback, select **Review feedback** below the reply. Check the result, observation date, finding and source. Edit the draft if necessary and choose **Save feedback**. **View saved feedback** reopens the record. A message alone does not save feedback.

On the accepted result, choose **Plan review…**. Enter an expected outcome and date. For example, compare checked-in attendees with registrations for the same event. A due review appears under **Review due** in Work. No Agent starts automatically. You can cancel a planned review without deleting the delivery.

Choose **Compare outcome…** and record the observation date, finding and source. If you leave the form, use **Resume comparison…** in the same session to recover the text. Check the choice before you select **Save comparison**. Only the user can record this feedback.

| Observation | Choice |
| --- | --- |
| 80 of 100 registered guests arrived, matching the forecast. | **Met expectation** |
| 63 of 100 arrived under the same counting rule. | **Missed expectation** |
| The check-in report is unavailable. | **Missing evidence** |
| The report includes walk-ins and does not distinguish registrations. | **Not comparable** |

Use a date on or before today. Include a source except for **Missing evidence** or a preference. To record a finding without a scheduled comparison, choose **Add feedback…**. Keep **Observed outcome** for a measurement. Select a correction if the original fact was wrong. A preference stays with the result.

For example, a teacher asks for a familiar object beside each measurement. Select **Review feedback** and check the proposed preference. Choose **Save feedback**. Under **Saved preference**, choose **Use in new task…**. The new draft has a blank goal and editable completion criteria for the same owner and project. Enter a new task, such as a paper airplane question. Check that the answer explains 12 meters as 24 floor tiles of 50 centimeters each. The old file and acceptance record stay intact.

## Test a change on a new case

1. Open the observation that prompted the change. Use **Earlier feedback** for an older observation. Select **Test a change…**. Name a fresh case and specify what it covers. Record both methods and predictions before you see the outcome. Use one criterion and choose **Save comparison plan**.
2. For example, one method predicts 18% growth and the other predicts 11%. Compare the absolute error in percentage points for the same period and product. A later filing that reports 10% gives errors of 8 and 1 points.
3. Select the due comparison in the right sidebar, or open **Record comparison…** in Work. **Show original evidence** reveals the earlier result. Record the date, finding and source. If the evidence is missing or incomparable, leave the decision open.
4. Decide whether to keep the change, limit its use or retire it. For **Limit its use**, enter the narrower scope in **Use only for**. You can also decide later. Select **Save comparison**. This preserves the original acceptance and does not change Agent instructions.
5. Use **Try another case…** to check whether the change still works. Check the retained criterion and scope. Enter fresh predictions.

### Apply a method to a new goal

Use a saved method when the new case falls within its scope. For example, a correction to a tide chart may apply only to stations with a published UTC offset.

1. Open the comparison on the original result and select **Use in new task…**. You can also start with **New task…**. Select the same project and owner. When a method is available, choose **Use a saved method** and select the original goal by title and date.
2. Read the scope. Expand **Previous example** to check the earlier prediction and its source. The form suggests the criterion. Enter the new goal and adjust the criterion as needed. The old prediction stays in the example.
3. To drop the reference, select **Remove method**. Changing the owner or project also removes the reference. The form clears an unchanged suggestion and keeps a criterion that you edited.
4. Select **Save task** for a local record or **Save and start** to assign the new goal. Under **Method used**, use **Open original task** to check the earlier review. A contributor who receives the new criteria gets no access to the old case through this reference.

The picker shows up to eight recent choices for that owner and project. A narrower decision replaces the previous scope. Retiring the change removes the suggestion. A new correction, a missed expectation or revised requirements can also withdraw it. The service checks eligibility again when you save. Earlier goals retain their original reference.

## Revise or reuse

A missed expectation or factual correction can put a direct required input back into review. Open **Check new evidence** on the affected Work and inspect the changed result. Earlier acceptance stays on record. Feedback does not rewrite the original forecast, silently change every later plan or grant permission to act.

Choose **Task actions → Revise requirements…** if the intended outcome changes. **Save revision** clears the current blocker or reopens a completed task. Earlier decisions and deliveries stay on record. To retain a previous result, choose **Check for reuse…**, explain why it still applies and choose **Use for these requirements**.

## Inspect without changing Work

Use the same service from the CLI. Replace `WORK_ID` with a returned identifier.

```sh
decodex --output json agent work --filter due
decodex --output json agent work --filter inputs
decodex --output json agent work --id WORK_ID
```

Use `--after` with the returned cursor for the next page. See [Project, Agent and Work](../decisions/project-agent-work.md) for ownership and [local database operations](../operations/local-database.md) for persistence.
