---
type: Architecture
title: Conversation presentation and motion
description: Bounded chat layout, grouped voice history, incremental loading, and adaptive streamed text in the native desktop.
tags: [desktop, conversation, motion]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-29T17:27:46.786Z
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
  - id: openwiki-source-b1948e1beb6e361503aa2db1
    resource: repo://crates/decodex-codex/src/app_server_client.rs
  - id: openwiki-source-ecdf4586908bb6226955607a
    resource: repo://crates/decodex-codex/src/app_server_client/history_item.rs
  - id: openwiki-source-0a216bf5d987044be8ce171d
    resource: repo://crates/decodex-codex/src/app_server_client/output_rate.rs
  - id: openwiki-source-05eed4188305f36a07538b31
    resource: repo://crates/decodex-codex/src/app_server_client/provider_recovery.rs
  - id: openwiki-source-787f8ad27b8519fbed2bd039
    resource: repo://crates/decodex-codex/src/app_server_client/thread_fork.rs
  - id: openwiki-source-991553c8d747a54ecf5a9376
    resource: repo://crates/decodex-core/src/work.rs
  - id: openwiki-source-8b27f0ff96b57583d8d59731
    resource: repo://crates/decodex-protocol/src/agent_timeline.rs
  - id: openwiki-source-f73a01ae43d41991f32d2165
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_layerfs_tests.rs
  - id: openwiki-source-a0063c7b07a1bc990ee9af6c
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process.rs
  - id: openwiki-source-b2869e6da778a74cb6afc667
    resource: repo://crates/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-720a745d503e0e60ebcad0c5
    resource: repo://crates/decodex-runtime/src/agent_detail.rs
  - id: openwiki-source-c3df87a54ef9d43795de5124
    resource: repo://crates/decodex-runtime/src/agent_message_history.rs
  - id: openwiki-source-8a155c93f55f20176452e149
    resource: repo://crates/decodex-runtime/src/agent_message_history/tests.rs
  - id: openwiki-source-98241e88a283d90105e672a7
    resource: repo://crates/decodex-runtime/src/agent_spend.rs
  - id: openwiki-source-c6a513f4a72008998a474ca0
    resource: repo://crates/decodex-runtime/src/agent_titles.rs
  - id: openwiki-source-7111b71a47931c3e55d3ff6f
    resource: repo://crates/decodex-runtime/src/agent_titles/host.rs
  - id: openwiki-source-2446905cd66169ccfd107760
    resource: repo://crates/decodex-runtime/src/agent_voice_presentation.rs
  - id: openwiki-source-dbc533dc306a3f520c4241e0
    resource: repo://crates/decodex-runtime/src/agent.rs
  - id: openwiki-source-a11095ee2d127564345b4574
    resource: repo://crates/decodex-runtime/src/agent/conversation_drafts.rs
  - id: openwiki-source-deaf00afb3b01f66706578c1
    resource: repo://crates/decodex-runtime/src/agent/reasoning.rs
  - id: openwiki-source-f9fa675d8069996d0fe72c8d
    resource: repo://crates/decodex-runtime/src/agent/selected_input.rs
  - id: openwiki-source-6b78c4fcf18e4d7a81d69679
    resource: repo://crates/decodex-runtime/src/agent/timeline/attachments.rs
  - id: openwiki-source-cb57a61e719abcde2e5a7754
    resource: repo://crates/decodex-runtime/src/agent/timeline/media_tests.rs
  - id: openwiki-source-8d3e8e016f038e821f68dd0c
    resource: repo://crates/decodex-runtime/src/agent/timeline/media.rs
  - id: openwiki-source-74145d84eb83d80ec3062595
    resource: repo://crates/decodex-runtime/src/agent/timeline/metrics.rs
  - id: openwiki-source-4e34ff19d29a629ff2103943
    resource: repo://crates/decodex-runtime/src/agent/timeline/statistics.rs
  - id: openwiki-source-d579f242643c5637afa274fa
    resource: repo://crates/decodex-runtime/src/agent/work_manage.md
  - id: openwiki-source-b9f76645f95a6118b377881e
    resource: repo://crates/decodex-runtime/src/agent/work/layerfs/writer.rs
  - id: openwiki-source-a6440a3d3a3c3121fd4c553f
    resource: repo://database/src/agent_output.rs
  - id: openwiki-source-82bb214209944301d2efacfb
    resource: repo://database/src/agent_titles.rs
  - id: openwiki-source-6197a876b2effbe992b1e2ec
    resource: repo://database/src/agent.rs
  - id: openwiki-source-2e417eebd4f4e41ea0a42a84
    resource: repo://database/src/agent/tests/partial_output.rs
  - id: openwiki-source-a3de5873132a0cb3fa99778c
    resource: repo://database/src/works/chat.rs
  - id: openwiki-source-437220c9467face2bf9227d4
    resource: repo://database/src/works/tests/reply.rs
generated: { by: "codex", at: "2026-12-29T17:27:46.786Z" }
---

# Conversation presentation and motion

Use the same conversation to check live output and saved history. The macOS client renders both with NSH. Codex supplies the thread, turns, items, public reasoning summaries, model settings and usage. Decodex owns the view, selection and recovery controls.

## Native answer display

A native item belongs to a thread and turn. The client uses its identity to reconcile partial and saved items. The runtime collects public reasoning summary parts per item. A completed summary replaces its partial parts. The answer stays in the same selectable view while Markdown arrives. The reveal follows frame time and adapts to irregular output. Corrections replace the affected text without replaying the full answer.

A slow reader must not cancel a reply. The [stdio reader](../../crates/decodex-runtime/src/account_launch/process.rs) and [account bridge](../../crates/decodex-runtime/src/account_launch/agent_process.rs) wait for space. The [client](../../crates/decodex-codex/src/app_server_client.rs) can join adjacent text updates for one thread, turn and item while it continues to process RPC replies. It keeps requests, completions and different items in order. This limits pending work without a timer or a second model request. The final native item takes precedence. When the connection closes, release both ends of the transport before waiting for a reader to collect pending events. Otherwise a peer that waits for end of input can block shutdown.

The [signed Alpha 0.181.0-alpha.34](https://github.com/openai/codex/blob/ca3330cf1adbff537f9e28969c3708981d73b88f/codex-rs/app-server/src/bespoke_event_handling.rs#L1646-L1663) and [upstream main at cfbdbdcc](https://github.com/openai/codex/blob/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/app-server/src/bespoke_event_handling.rs#L1646-L1663) report an interrupted turn separately from a failure. An interruption alone cannot identify who stopped the response. Show **Response stopped** in the secondary text color. Show an explicit provider error or a failed turn as an error. Replace the stream with the saved items in the same NSH update. If a saved fragment lacks a final native item, show the fragment before the notice. Match the thread, turn and item. Read saved text with the [turn receipt](../../database/src/agent.rs) for the requested history page. The separate local event list may only include newer work. Use the same item text limit for the saved preview and indicate any truncation. Keep the fragment separate from completed answers so it cannot imply success.

A change to the selected conversation or its live output requests a fresh read. Use the service's active and idle checks to recover from missed events. Loading an earlier page still uses the native cursor.

A user assignment appears as **Task queued** while it waits for a conversation. A delivery receipt links the full request to the matching owner, conversation and turn. A short title can omit task requirements, so the conversation shows the assigned goal. An automatic check does not become a user message. Keep a reply with Work controls separate from a later wake so the reader can still open its plan, result or feedback. Read the current action from the receipt and keep the original answer unchanged.

A background result can arrive without a new user message. Keep each completed reply, its links, copy action and measurements in the conversation. For example, a museum label must stay readable after an activity guide arrives. Fold earlier steps into a later result only if the earlier turn has no answer. A late tool item stays with its original turn.

### Review a delivery in chat

Read a short visitor guide directly in the conversation. Expand [Files](../../apps/decodex-client/src/work/delivery.rs) under the answer to check the saved text. One file uses its name. A file with the same relative path and digest as a contribution shows the original author. Changed inputs remain under **Originals**. This lets an editor compare several contributions without opening a window for each one.

The service [links each file version](../../database/src/works/chat.rs) to the original thread and turn. A late writer cannot move it to a later answer. If the reply stops after files are ready, the interrupted turn still shows those files. Opening a file does not confirm it. The conversation keeps the files open when a confirmation arrives. After a revision, an earlier reply can still show a complete file group if all its results match the saved records. Use **Earlier files** for a previous group and add **(earlier version)** to a single filename or named alternative. This distinguishes the old version before the reader opens it. A check mark identifies the confirmed version for the current requirements. Ask for a change or confirm a specific version in the conversation. The [review rules](../decisions/project-agent-work.md) still apply.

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

A new text conversation and its first message are saved together. The same transaction adds Project membership when applicable. A first Live call can reserve an unpublished draft. Recovery checks the native conversation before it discards a draft that appears empty. A delayed send acknowledgement belongs to the originating draft. It must leave later edits intact. The message stays in place until the native history page takes over, even when a local copy appears first. The editor remains available. If the read stalls for eight seconds, the temporary preview expires. This does not retry the send.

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
