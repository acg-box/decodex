---
type: Architecture
title: Conversation presentation and motion
description: Bounded chat layout, grouped voice history, incremental loading, and adaptive streamed text in the native desktop.
tags: [desktop, conversation, motion]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T09:53:48.512Z
sources:
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-87579f563b92dea38decb6e8
    resource: repo://apps/decodex-client/src/client/delivery.rs
  - id: openwiki-source-de14c6c71c4b00022d360313
    resource: repo://apps/decodex-client/src/cloudlet.rs
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-44aa55887b54590ecc5f8adc
    resource: repo://apps/decodex-client/src/composer/attachments.rs
  - id: openwiki-source-712aec84cbf36be653d4f0ee
    resource: repo://apps/decodex-client/src/composer/suggestions.rs
  - id: openwiki-source-b1483c83d4b69a58308453be
    resource: repo://apps/decodex-client/src/composer/usage.rs
  - id: openwiki-source-f2bcfedd8f5feda3c04a1444
    resource: repo://apps/decodex-client/src/composer/voice/history.rs
  - id: openwiki-source-7569f1e88ffea82b376e4fbf
    resource: repo://apps/decodex-client/src/composer/welcome.rs
  - id: openwiki-source-4282baf18968f8dfc97eaa61
    resource: repo://apps/decodex-client/src/islands.rs
  - id: openwiki-source-a303e583deb226f4fb761e85
    resource: repo://apps/decodex-client/src/islands/progress.rs
  - id: openwiki-source-350ef4e07d325550f8ed30ac
    resource: repo://apps/decodex-client/src/islands/work.rs
  - id: openwiki-source-6b21da5bb6efaf63c2d410b5
    resource: repo://apps/decodex-client/src/motion.rs
  - id: openwiki-source-51a14bd446758b265b124f59
    resource: repo://apps/decodex-client/src/overlay.rs
  - id: openwiki-source-a3724d960bbabd58038454ae
    resource: repo://apps/decodex-client/src/prompt/recovery.rs
  - id: openwiki-source-c39bbbd2617b04dd08293242
    resource: repo://apps/decodex-client/src/requests/recovery.rs
  - id: openwiki-source-578bcc59cd7fe85c446dd090
    resource: repo://apps/decodex-client/src/service/view.rs
  - id: openwiki-source-db677a1a49d79aa582cd4f1f
    resource: repo://apps/decodex-client/src/settings/agents.rs
  - id: openwiki-source-35e85a1805673e76fe8570af
    resource: repo://apps/decodex-client/src/tabs.rs
  - id: openwiki-source-b76d5e856dde6839194b9f78
    resource: repo://apps/decodex-client/src/tabs/find.rs
  - id: openwiki-source-33d8f396465d6eb1b895f4b9
    resource: repo://apps/decodex-client/src/tabs/find/search.rs
  - id: openwiki-source-633426c21cddfc21a460d82c
    resource: repo://apps/decodex-client/src/tabs/options.rs
  - id: openwiki-source-8e87f3d266951e874ea0e094
    resource: repo://apps/decodex-client/src/timeline.rs
  - id: openwiki-source-63eb3e19e6d4cb7cdb372b41
    resource: repo://apps/decodex-client/src/timeline/activity.rs
  - id: openwiki-source-bae864a5cc75b28cccb23c25
    resource: repo://apps/decodex-client/src/timeline/batches.rs
  - id: openwiki-source-3bb4965dc3909b76a20a0abe
    resource: repo://apps/decodex-client/src/timeline/call.rs
  - id: openwiki-source-50df2bd2763e6d30f1a5eb4b
    resource: repo://apps/decodex-client/src/timeline/delivery.rs
  - id: openwiki-source-a5c30940b519dce06b7f964b
    resource: repo://apps/decodex-client/src/timeline/find.rs
  - id: openwiki-source-6a9ce9ff937109b829e63617
    resource: repo://apps/decodex-client/src/timeline/find/context.rs
  - id: openwiki-source-33d2f0b20775e0c89d729fe0
    resource: repo://apps/decodex-client/src/timeline/math.rs
  - id: openwiki-source-4963ceb2371b095027ccf485
    resource: repo://apps/decodex-client/src/timeline/media.rs
  - id: openwiki-source-18aeec8bda5b7d5c3a6c23a6
    resource: repo://apps/decodex-client/src/timeline/media/tests.rs
  - id: openwiki-source-f3c678f0889b1a3dfe78951f
    resource: repo://apps/decodex-client/src/timeline/mermaid.rs
  - id: openwiki-source-b032e47ce96e8ebdaa9da888
    resource: repo://apps/decodex-client/src/timeline/metrics.rs
  - id: openwiki-source-3d1fa1fca02b4fbdbcd96842
    resource: repo://apps/decodex-client/src/timeline/model.rs
  - id: openwiki-source-f9c6906c95f70fcf230237eb
    resource: repo://apps/decodex-client/src/timeline/pacing.rs
  - id: openwiki-source-adbdf2b821428f511bc84beb
    resource: repo://apps/decodex-client/src/timeline/pages.rs
  - id: openwiki-source-784acef896096825c555f092
    resource: repo://apps/decodex-client/src/timeline/process.rs
  - id: openwiki-source-88d2449d45d7fc5544a4c85b
    resource: repo://apps/decodex-client/src/timeline/process/details.rs
  - id: openwiki-source-94549f01718b469c9a72b323
    resource: repo://apps/decodex-client/src/timeline/rail.rs
  - id: openwiki-source-e9ccd43e1b1b17ef1e2164eb
    resource: repo://apps/decodex-client/src/timeline/reading.rs
  - id: openwiki-source-6d566beb651dcc5e503d72fd
    resource: repo://apps/decodex-client/src/timeline/reveal.rs
  - id: openwiki-source-6cff318b5b56d90e89d4c014
    resource: repo://apps/decodex-client/src/timeline/rich_text.rs
  - id: openwiki-source-cf19ad6cec5f8de47b26c22f
    resource: repo://apps/decodex-client/src/timeline/step_labels.rs
  - id: openwiki-source-added8a8a6668440f9e62256
    resource: repo://apps/decodex-client/src/timeline/tests.rs
  - id: openwiki-source-cfabe04ed4c32f00297645db
    resource: repo://apps/decodex-client/src/timeline/transition.rs
  - id: openwiki-source-3e596717fd0d64836e12965d
    resource: repo://apps/decodex-client/src/work/delivery.rs
  - id: openwiki-source-e4a47fe3dc5e0a337002a867
    resource: repo://apps/decodex-client/src/work/feedback.rs
  - id: openwiki-source-28aeae6362f62ed0a6720dbe
    resource: repo://apps/decodex-client/src/work/files.rs
  - id: openwiki-source-86484951f673922b6bf72d8a
    resource: repo://apps/decodex-client/src/work/overview/inspector.rs
  - id: openwiki-source-b59e4a51bfdde4d4c126a55a
    resource: repo://apps/decodex-client/src/work/viewer.rs
  - id: openwiki-source-f8d62dec0441d34fc62844d6
    resource: repo://packages/decodex-codex/src/app_server_client.rs
  - id: openwiki-source-1caab64b7bb5f4503343ffc3
    resource: repo://packages/decodex-codex/src/app_server_client/history_item.rs
  - id: openwiki-source-9054f726b0e02398807ead84
    resource: repo://packages/decodex-codex/src/app_server_client/output_rate.rs
  - id: openwiki-source-02891e5cb8fe59bcce91b6c5
    resource: repo://packages/decodex-codex/src/app_server_client/provider_recovery.rs
  - id: openwiki-source-b5bcd4929a8d240e90c88624
    resource: repo://packages/decodex-codex/src/app_server_client/thread_fork.rs
  - id: openwiki-source-fd88af758be46f03903305e7
    resource: repo://packages/decodex-core/src/work.rs
  - id: openwiki-source-5a08e742019d2186c5147313
    resource: repo://packages/decodex-database/src/agent_output.rs
  - id: openwiki-source-c93d8c85a4323a8b73481f6f
    resource: repo://packages/decodex-database/src/agent_titles.rs
  - id: openwiki-source-9719f8a03697b4871fbfb430
    resource: repo://packages/decodex-database/src/agent.rs
  - id: openwiki-source-c717ec96e3ca2e0a0807bd88
    resource: repo://packages/decodex-database/src/agent/tests/partial_output.rs
  - id: openwiki-source-f37f1f5b1154395028d14a6b
    resource: repo://packages/decodex-database/src/assistant/grok.rs
  - id: openwiki-source-434251e5d3026b2b048e5c1a
    resource: repo://packages/decodex-database/src/works/chat.rs
  - id: openwiki-source-bdb1bc6a60130d64f5d13dfb
    resource: repo://packages/decodex-database/src/works/tests/reply.rs
  - id: openwiki-source-5b5c12f5e49444c412e574f8
    resource: repo://packages/decodex-protocol/src/agent_timeline.rs
  - id: openwiki-source-d8f30c11a71d57933e26e530
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_layerfs_tests.rs
  - id: openwiki-source-cfda33d9352074a99f6b8a99
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process.rs
  - id: openwiki-source-a0ce3a835c15c1381f204d11
    resource: repo://packages/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-43efce6c4d81969225e74bcc
    resource: repo://packages/decodex-runtime/src/agent_detail.rs
  - id: openwiki-source-a970f0f399df52a07be4b3ce
    resource: repo://packages/decodex-runtime/src/agent_message_history.rs
  - id: openwiki-source-0f4b64412a1cef5d7d8be3ce
    resource: repo://packages/decodex-runtime/src/agent_message_history/tests.rs
  - id: openwiki-source-f96fe6959e5d0434e5c25c24
    resource: repo://packages/decodex-runtime/src/agent_spend.rs
  - id: openwiki-source-8f9d4418860499e35f465618
    resource: repo://packages/decodex-runtime/src/agent_titles.rs
  - id: openwiki-source-40705b8cefebf7b5912bbb64
    resource: repo://packages/decodex-runtime/src/agent_titles/host.rs
  - id: openwiki-source-158d4365d19d96b54e745f1d
    resource: repo://packages/decodex-runtime/src/agent_voice_presentation.rs
  - id: openwiki-source-b6c7e1ff59c73b0e854405e3
    resource: repo://packages/decodex-runtime/src/agent.rs
  - id: openwiki-source-2e2dec590734f20d8d94ced4
    resource: repo://packages/decodex-runtime/src/agent/activity.rs
  - id: openwiki-source-bfcb6feeda578041d0e3baae
    resource: repo://packages/decodex-runtime/src/agent/conversation_drafts.rs
  - id: openwiki-source-09a1a1ae4ef23d54d3917a50
    resource: repo://packages/decodex-runtime/src/agent/reasoning.rs
  - id: openwiki-source-35007e2a510262af5f231787
    resource: repo://packages/decodex-runtime/src/agent/selected_input.rs
  - id: openwiki-source-2a9efc00b165e6981859454e
    resource: repo://packages/decodex-runtime/src/agent/tests/native_grok.rs
  - id: openwiki-source-d5fde31a3c7a05d0a48b3efc
    resource: repo://packages/decodex-runtime/src/agent/timeline.rs
  - id: openwiki-source-c8982efb686990c38b8c6b31
    resource: repo://packages/decodex-runtime/src/agent/timeline/attachments.rs
  - id: openwiki-source-6acfb9131d5b15afd7497f0b
    resource: repo://packages/decodex-runtime/src/agent/timeline/media_tests.rs
  - id: openwiki-source-9d8e3a4b92c7187a0e16eed8
    resource: repo://packages/decodex-runtime/src/agent/timeline/media.rs
  - id: openwiki-source-c46c9e00a5d9533e597426ac
    resource: repo://packages/decodex-runtime/src/agent/timeline/metrics.rs
  - id: openwiki-source-694c422af84168fd7fe85113
    resource: repo://packages/decodex-runtime/src/agent/timeline/statistics.rs
  - id: openwiki-source-50cd04e75e6f27447f404279
    resource: repo://packages/decodex-runtime/src/agent/work_manage.md
  - id: openwiki-source-338a8cbb74474ac05ddf3337
    resource: repo://packages/decodex-runtime/src/agent/work/layerfs/writer.rs
generated: { by: "codex", at: "2027-01-02T09:53:48.512Z" }
---

# Conversation presentation and motion

Use the same conversation to check live output and saved history. The macOS client renders both with NSH. Codex supplies the thread, turns, items, public reasoning summaries, model settings and usage. Decodex owns the view, selection and recovery controls.

## Native answer display

A native item belongs to a thread and turn. The client uses its identity to reconcile partial and saved items. The runtime collects public reasoning summary parts per item. A completed summary replaces its partial parts. The answer stays in the same selectable view while Markdown arrives. The reveal follows frame time and adapts to irregular output. Corrections replace the affected text without replaying the full answer.

A slow reader must not cancel a reply. The [stdio reader](../../packages/decodex-runtime/src/account_launch/process.rs) and [account bridge](../../packages/decodex-runtime/src/account_launch/agent_process.rs) wait for space. The [client](../../packages/decodex-codex/src/app_server_client.rs) can join adjacent text updates for one thread, turn and item while it continues to process RPC replies. It keeps requests, completions and different items in order. This limits pending work without a timer or a second model request. The final native item takes precedence. When the connection closes, release both ends of the transport before waiting for a reader to collect pending events. Otherwise a peer that waits for end of input can block shutdown.

The [signed Alpha 0.181.0-alpha.34](https://github.com/openai/codex/blob/ca3330cf1adbff537f9e28969c3708981d73b88f/codex-rs/app-server/src/bespoke_event_handling.rs#L1646-L1663) and [upstream main at cfbdbdcc](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/app-server/src/bespoke_event_handling.rs#L1646-L1663) report an interrupted turn separately from a failure. An interruption alone cannot identify who stopped the response. Show **Response stopped** in the secondary text color. Show an explicit provider error or a failed turn as an error. Replace the stream with the saved items in the same NSH update. If a saved fragment lacks a final native item, show the fragment before the notice. Match the thread, turn and item. Read saved text with the [turn receipt](../../packages/decodex-database/src/agent.rs) for the requested history page. The separate local event list may only include newer work. Use the same item text limit for the saved preview and indicate any truncation. Keep the fragment separate from completed answers so it cannot imply success.

A change to the selected conversation or its live output requests a fresh read. Use the service's active and idle checks to recover from missed events. Loading an earlier page still uses the native cursor.

A user assignment appears as **Task queued** while it waits for a conversation. A delivery receipt links the full request to the matching owner, conversation and turn. A short title can omit task requirements, so the conversation shows the assigned goal. An automatic check does not become a user message. Keep a reply with Work controls separate from a later wake so the reader can still open its plan, result or feedback. Read the current action from the receipt and keep the original answer unchanged.

A background result can arrive without a new user message. Keep each completed reply, its links, copy action and measurements in the conversation. For example, a museum label must stay readable after an activity guide arrives. Fold earlier steps into a later result only if the earlier turn has no answer. A late tool item stays with its original turn.

### Review a delivery in chat

Read a short visitor guide directly in the conversation. Expand [Files](../../apps/decodex-client/src/work/delivery.rs) under the answer to check the saved text. One file uses its name. A file with the same relative path and digest as a contribution shows the original author. Changed inputs remain under **Originals**. This lets an editor compare several contributions without opening a window for each one.

The service [links each file version](../../packages/decodex-database/src/works/chat.rs) to the original thread and turn. A late writer cannot move it to a later answer. If the reply stops after files are ready, the interrupted turn still shows those files. Opening a file does not confirm it. The conversation keeps the files open when a confirmation arrives. After a revision, an earlier reply can still show a complete file group if all its results match the saved records. Use **Earlier files** for a previous group and add **(earlier version)** to a single filename or named alternative. This distinguishes the old version before the reader opens it. A check mark identifies the confirmed version for the current requirements. Ask for a change or confirm a specific version in the conversation. The [review rules](../decisions/project-agent-work.md) still apply.

## Progressive disclosure

During a turn, read progress in order. A single tool action shows its operation. Adjacent operations can share a row. A command group can show command text from the activity record. Open it to inspect the individual actions, status, duration and retained output. **Command failed** reports one command in the normal detail color. The turn has its own status because execution can continue after a command fails. A separate intervening item breaks the group. Only a matching adjacent wait belongs with a collaboration event. Choose the operation and icon from the typed action that Codex reported. Keep display text separate, so a translated caption or a file name cannot turn a search into another operation.

For a Work subagent, show the first sentence of the recorded assignment when the dispatch matches the owner, conversation, turn and native task name. To inspect the full assignment, open **Details** on the Work record. Hide the generated task identifier in the heading. A start or finish event records a notification. Its duration does not measure the subagent's work.

Choose **Show in conversation** to read an item in the surrounding turn. **Jump to this item** opens the enclosing steps and moves to the item in the full conversation. The list leaves room for the button that jumps to the latest message. **Return to conversation** goes back to the previous reading position. For a completed subagent, **Latest reply** shows the latest available answer. A compact activity record can omit the sent message. A later reply cannot recover it.

When you open another task and go back, the window restores the open steps, commands and **Technical details** for the same task, account and Codex thread. If you close a command or its group, its technical details stay closed the next time you open it.

When you switch conversations, the [reading controls](../../apps/decodex-client/src/timeline/reading.rs) keep the key of the first visible row and how far you have read into it. NSH measures this position in the list. On return, the window finds the row by key and restores the same point within it. This works when an earlier page moves the row or NSH estimates the heights of unseen rows again. If the row is absent from the loaded page or you were at the end, the list opens at the latest message. The window keeps row identifiers and display state. It reads the conversation from the source again.

When the answer is ready, the process moves under a step count and a horizontal rule above the answer. A turn with no answer keeps the activity visible unless it has a failure to show. Closing the group clears the expansion of its children. An inspected item can keep the group open when it becomes history. A new outgoing message appears on its first frame and moves into place over 180 ms. Switching views does not repeat this motion for the same submission. Saved turns do not replay arrival animations. A live step takes 260 ms to appear and 280 ms to complete. An interactive disclosure takes 200 ms. Reduce Motion skips these transitions.

### Observed turn activity

The compact footer puts duration or status first and the completion date or time last. A same-day reply shows the local clock. Earlier replies show the month and day. A reply from another year shows the year and keeps the time in details. Hover or press the footer for the activity, model calls, input, output and spend that were actually recorded. If Codex reports no token count or price, the footer omits that field. The composer omits an unknown conversation cost. A recorded zero still shows **$0.00**. Short operations show milliseconds. Longer operations use seconds, minutes, hours or days. The cost uses cents. A positive price below one cent shows **< $0.01**.

The [title bar indicator](design-language.md#activity-islands) shows **Idle** when no chat is active. Count each active chat once. The row above the editor counts tasks in the selected chat, so one live chat can have two active tasks. Add the latest measured rates of distinct streams that are generating output. Round the sum for display. A chat can stay active during a tool wait without contributing to the rate. Show **— tok/s** when there is no usable combined rate. Open the indicator to inspect active streams and cumulative token counts.

An approved [Grok contribution](../decisions/assistant-lifecycle.md#ask-grok-for-a-contribution) keeps its chat active through delivery. When the Codex turn ends first, the activity details show **Waiting for Grok**. The empty composer shows **Message while Grok works**. You can keep chatting. The client defers next-message suggestions in that chat until the result arrives. Count it once if Codex starts generating again. A previous Codex sample cannot supply the rate while only Grok is working. The activity names the review, web search or X search. Omit the submission time because the work continues after approval. Keep the internal instruction that returns the result out of the visible steps.

In the composer, show the selected chat's context usage and capacity, conversation cost and latest measured **tok/s**, in that order. Keep speed next to the actions. Show the exact counts, cost basis and whether the rate is current or from an earlier observation on hover and in accessibility labels. This keeps the readings short and does not move them when generation pauses. Use Codex output counters and observed generation intervals. Omit the rate until there is a valid observation. Tool waits, whole-turn averages and the text reveal animation cannot supply this value. At narrow widths, reduce context to a percentage. Give priority to the rate, then the percentage, then the cost. Keep the actions in place.

The [detail panel](design-language.md#hover-content-and-surfaces) groups timing and model calls, token counts, then spend and completion time. **Reply ended** applies to that reply. Other tasks in the chat can continue. Each reported percentage follows its count in parentheses, as in **1,000(80%)**. The pair shares one right edge so the reader can see which count the percentage describes. Click the footer to keep the panel open. Opening a dialog dismisses it so the panel cannot cover a search result.

The cached share uses cached input divided by total input for the turn. The reasoning share uses reasoning output divided by total output for the turn. A single response count cannot fill either gap. Incomplete coverage or a counter reset can leave these details unavailable. The reply estimate uses API-equivalent prices. Live voice uses its own elapsed-time estimate.

## Loading and retained content

The timeline shows file names and selected chat titles with the message. For a visible user image, the client can request a preview from the original account and thread. It limits automatic reads to four visible images of up to 512 KiB each. Select a larger image to request it within the service limit. The viewer does not download images from links.

The service requests the selected work and thread. It sends the continuation cursor back when the reader asks for earlier content. The client merges overlapping pages, retires acknowledged live items and keeps local history separate from the native cursor. A pending question or unsent message retains its own actions when the page changes.

When the service confirms a new native context for the same Assistant, the reader keeps the loaded native entries and their original sources. It updates the pagination cursor and clears the old live state and context totals. The reader and composer check the same thread and turn before they retire a live response or stop accepting steering input. A reused turn ID from an earlier thread cannot end the current turn. A different runtime or an unrelated thread gets a new reader.

## Find in retained history

Use **Find in conversation** to step through matching messages. The line beside a message identifies the current result. In plain user text and formatted replies, the client marks the first matching phrase when the text view can draw it. The search uses the visible text so Markdown punctuation and emoji do not shift the mark. Search can combine loaded activity and native message pages. When a native page is unavailable, the result stays incomplete. Load earlier records to inspect more of the conversation.

Use the rail at the right edge to move through the conversation. Drag it to scroll or select a tick to jump to a question. The rail highlights visible exchanges and marks the current question in the theme accent. Hover over a tick for a 320-point preview. A dense conversation uses fewer ticks. **Overview > Chat outline** still lists every loaded question across its pages. The outline adjusts its page size to the available height. You can browse earlier questions without moving the conversation. Select a question to move the reading position.

**Jump to latest message** returns to the end. Expanding a command can move the latest message out of view. The reading area makes room for the button only while it is visible. Three moving dots indicate an active turn.

## Side chat tabs

To ask a follow-up here, select text in a reply and choose **Quote**. This adds the passage after any notes in your draft and returns focus to the editor. The selection menu also offers **Quote in this chat** and **Ask in side chat** when available. Neither action sends the draft.

Native Shell 0.12 replaces the system menu when the reply has custom actions.
Include the native **Copy** and **Select All** roles in that menu. If no
reply action is available, let the system supply the menu. Check that the
floating button and the menu each add the selected text once after any
existing notes.

The header keeps the source and its Side chats together. A closed tab can be reopened from saved branches. Asking about a selected passage opens a draft with a bounded quote. Review the text before sending. Ordinary native forks carry the reported source settings. An explicit verified provider change leaves model defaults to the target provider.

If a different writer owns the thread, the draft stays in place. After the writer releases it, choose whether to resend a held input. If Codex refuses a missing provider, review the original and proposed providers. **Create fork** creates a separate thread. It does not submit the held input. A managed policy conflict gives recovery guidance and a new-chat action.

## Automatic conversation topics

A title can summarize the first completed exchange. After seven more completed user exchanges, the service can review the title. A stable focus keeps its title. Generated titles have a 36-character limit.

The title should describe the question. A reference can give two different conversations the same topic if the title generator reads the source title. For title generation only, replace each verified file or chat reference text part with `[Attachment]`. Keep the user's words intact, including text that resembles a reference. This rule does not change the conversation, voice history or Assistant handoff.

## Conversation layout

The reading column has an 880-point maximum and 16-point horizontal insets. Ordinary rows have a 24-point gap. Related compact rows use 6 points. The current operation determines the cloud's pose. The cloud and its label share a centered row and an animation clock. The inline offset applies to the whole cloud so its gestures can move freely.

Give each Markdown list item at least one line at the selected text scale, including empty entries on a sign-up list. NSH places the marker outside the text flow. Without this space, adjacent markers can overlap each other and the reply footer during generation or replay.

The composer adapts the toolbar to the available width. The native text view keeps its measured height, marked text and selection while the clip around it changes height. Attachments open above the draft. The last line stays next to the toolbar. NSH measures the text at full width. The editor enables the native scroll bar only when the text exceeds six lines. Editor shortcuts must preserve an active composition.

The service can accept a message before Codex starts its turn. While the submitted message stands in for the native input, keep the empty editor's primary action in the starting state. This prevents an accidental voice call. Enable Stop only when a running turn is available. A new draft can still be sent after acceptance.

To check the [input geometry](design-language.md), attach a folder, an image and a file with a long name. Select the thumbnail to check the image at its original aspect ratio. Use the separate remove button to discard an attachment. Narrow the window. The file name must shorten before the remove button leaves the attachment. The attachment area can scroll after two image rows or three rows of labels. When you remove an item, keyboard focus returns to the draft so you can continue typing.

## Empty editors and saved conversations

A new text conversation and its first message are saved together. The same transaction adds Project membership when applicable. A first Live call can reserve an unpublished draft. Recovery checks the native conversation before it discards a draft that appears empty. A delayed send acknowledgement belongs to the originating draft. It must leave later edits intact. The message stays in place until the native history page takes over, even when a local copy appears first. The editor remains available. When dispatch is inactive and the read stalls for eight seconds, the temporary preview expires. This does not retry the send.

If another message arrives during the active turn, show **Queued** for the exact unclaimed input after native history replaces the local view. Match the conversation and event ID. The preview does not confirm delivery or send the message again.

## Voice history and pagination

The client groups speech by call occurrence. Earlier pages extend the same record. It merges overlapping transcript fragments and keeps delegation evidence in the record. The folded row previews the first user speech when available. Open it for the transcript. The footer uses the call interval for its estimate. A Live question can start a separate Side chat.

## Prose links and formulas

The NSH text view renders raw HTML literally. It does not fetch remote images. An enclosing link takes precedence over a thumbnail. Allowed links use the current theme accent. Formula input is bounded to 4,096 bytes. Incomplete content can stay readable as source during streaming.

## Open a local file

Open a local Markdown or text link in an answer to read it in place. The reader accepts UTF-8 text up to 2 MiB and checks any recorded digest. If the file is missing, restore it and try again. Collapse the files or close the inline preview to hide the text. Hover over the preview or use keyboard focus to find **Show in Finder**. Opening a Work file in an external viewer requires confirmation.

## Generated image attachments

A native file ID takes precedence over transitional inline bytes. The attachment is labelled as stored without exposing the identity. The generated image reader accepts inline data and cannot substitute a service-host saved path for the native file. Supported local media reads check and bound the opened regular file.

## Conversation read status

Use **Mark as read** or **Mark as unread** in conversation settings to update native read status.

## Context defaults

Inspect background compaction, marked tool output retention and available MCP catalog settings under **Context defaults**. The client displays the effective setting and indicates when project or managed settings apply.

## Mermaid diagrams

An unfinished fence stays selectable as source. Ondine renders complete diagrams with image loading and interactive links disabled. The client bounds the raster dimensions and area. It caches prepared output and keeps source available when rendering fails.

## Change and verify

Compare the same turn while it streams, when it completes, after reopening it and after a resize. Check an interrupted disclosure, multiple commands, delayed output, selected text, the compact footer, a long draft and a missing file. Use [the desktop validation workflow](../operations/commands-and-validation.md) and [the native recovery guide](../workflows/conversations-and-recovery.md).
