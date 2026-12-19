---
type: Reference
title: "Conversation input, history and recovery"
description: "Explicit native branches, same-thread edits, canonical drafts, complete export and uncertain result recovery."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.10.1
    at: 2026-12-19T15:50:45.275Z
sources:
  - id: openwiki-source-7ae74e50dfed52e1206b6e48
    resource: repo://apps/decodex-gpui/src/agent_archive_catalog.rs
  - id: openwiki-source-6512b631b67649d924c16ba3
    resource: repo://apps/decodex-gpui/src/agent_archive.rs
  - id: openwiki-source-dac0b6b29f475a07a99ba3a4
    resource: repo://apps/decodex-gpui/src/agent_async_questions.rs
  - id: openwiki-source-bf03f317e64cfefd11f6ea83
    resource: repo://apps/decodex-gpui/src/agent_attached_branches.rs
  - id: openwiki-source-4f748464984e05f0240896f2
    resource: repo://apps/decodex-gpui/src/agent_command_palette_tests.rs
  - id: openwiki-source-48758ba7d154c82885281d2c
    resource: repo://apps/decodex-gpui/src/agent_composer.rs
  - id: openwiki-source-d56ea7499f2ed784b1b6c970
    resource: repo://apps/decodex-gpui/src/agent_conversation_tab_tests.rs
  - id: openwiki-source-1bf529ea3f1649ac9a28334a
    resource: repo://apps/decodex-gpui/src/agent_conversation_tabs.rs
  - id: openwiki-source-258277a596f7d23ef310055b
    resource: repo://apps/decodex-gpui/src/agent_draft_merge.rs
  - id: openwiki-source-5eddd1d872eed61f8ba7e703
    resource: repo://apps/decodex-gpui/src/agent_draft_storage.rs
  - id: openwiki-source-9e6b2fcb5c2b3d17fcfda57b
    resource: repo://apps/decodex-gpui/src/agent_drafts.rs
  - id: openwiki-source-d701c906e7fcc9ab2d0917bc
    resource: repo://apps/decodex-gpui/src/agent_inspection.rs
  - id: openwiki-source-85ab533d66ee904d83d8a21a
    resource: repo://apps/decodex-gpui/src/agent_item_context_tests.rs
  - id: openwiki-source-7aecb0d94903aac848b2cdfd
    resource: repo://apps/decodex-gpui/src/agent_item_context.rs
  - id: openwiki-source-77ad5024b567271a0f618fd7
    resource: repo://apps/decodex-gpui/src/agent_list_branch.rs
  - id: openwiki-source-89a6e0bcef9377afc01425eb
    resource: repo://apps/decodex-gpui/src/agent_list_status_tests.rs
  - id: openwiki-source-02f8a02cdfa0616877cdad62
    resource: repo://apps/decodex-gpui/src/agent_list_status.rs
  - id: openwiki-source-ae2ce5cda718ede63f50be9b
    resource: repo://apps/decodex-gpui/src/agent_native_composer.rs
  - id: openwiki-source-3664c9b8790465805ef686fd
    resource: repo://apps/decodex-gpui/src/agent_navigation_actions.rs
  - id: openwiki-source-541c96314da57ad5afa1835e
    resource: repo://apps/decodex-gpui/src/agent_navigation_sidebar.rs
  - id: openwiki-source-6a1c55b61be8ac251a493046
    resource: repo://apps/decodex-gpui/src/agent_portfolio.rs
  - id: openwiki-source-0eea3c2bab20e4a9d8e3d80a
    resource: repo://apps/decodex-gpui/src/agent_prompt_confirm_wire_tests.rs
  - id: openwiki-source-0a913db08f7e3fac688dbce5
    resource: repo://apps/decodex-gpui/src/agent_prompt_confirm.rs
  - id: openwiki-source-b2084dffd07b4229957a0f94
    resource: repo://apps/decodex-gpui/src/agent_prompt_edit.rs
  - id: openwiki-source-1fce7fb96d5047e0528f5301
    resource: repo://apps/decodex-gpui/src/agent_prompt_fork_wire_tests.rs
  - id: openwiki-source-5e245e8cc4db92f2dbe2ba47
    resource: repo://apps/decodex-gpui/src/agent_prompt_fork.rs
  - id: openwiki-source-0f9840ddf9e841a062aa905a
    resource: repo://apps/decodex-gpui/src/agent_prompt_suggestions.rs
  - id: openwiki-source-56b561d7e6dd906d218aa9d1
    resource: repo://apps/decodex-gpui/src/agent_read_state.rs
  - id: openwiki-source-3362ac542db6e3212a621c47
    resource: repo://apps/decodex-gpui/src/agent_recap_automatic.rs
  - id: openwiki-source-218f7834832fc84c2fbc7cf7
    resource: repo://apps/decodex-gpui/src/agent_reconnect_queue_tests.rs
  - id: openwiki-source-833f63423276cad9a26295cf
    resource: repo://apps/decodex-gpui/src/agent_resource_owners.rs
  - id: openwiki-source-9db9edbd5ce47e3b722c8750
    resource: repo://apps/decodex-gpui/src/agent_sample_request.rs
  - id: openwiki-source-296a92a9cefecb19f0fc1f95
    resource: repo://apps/decodex-gpui/src/agent_sample_tests.rs
  - id: openwiki-source-912dbe8f46e7ec6026887bbe
    resource: repo://apps/decodex-gpui/src/agent_sample.rs
  - id: openwiki-source-012d0a3289dff03dd84a5971
    resource: repo://apps/decodex-gpui/src/agent_side_chat_question.rs
  - id: openwiki-source-5da2f5dd568514f1f464d177
    resource: repo://apps/decodex-gpui/src/agent_surface.rs
  - id: openwiki-source-92ca1d78f1b4ce0789118f6f
    resource: repo://apps/decodex-gpui/src/agent_task_references.rs
  - id: openwiki-source-2fb9e466c6aafdf4f4950bc1
    resource: repo://apps/decodex-gpui/src/agent_timeline_find.rs
  - id: openwiki-source-d57edbe5de23ebee985fc88b
    resource: repo://apps/decodex-gpui/src/agent_timeline_inputs.rs
  - id: openwiki-source-1849030b658783d8ea0855b0
    resource: repo://apps/decodex-gpui/src/agent_timeline_receipts.rs
  - id: openwiki-source-73d67d21d29d49e7272436e0
    resource: repo://apps/decodex-gpui/src/agent_timeline_render.rs
  - id: openwiki-source-691432bb61082c358b6f9c24
    resource: repo://apps/decodex-gpui/src/agent_timeline.rs
  - id: openwiki-source-5606e779f593d160176b0a27
    resource: repo://apps/decodex-gpui/src/agent_transcript.rs
  - id: openwiki-source-28bed4ab59e05dbf07917451
    resource: repo://apps/decodex-gpui/src/agent_work_board.rs
  - id: openwiki-source-3fa6d6c49e3542409542045b
    resource: repo://apps/decodex-gpui/src/agent_work_browser.rs
  - id: openwiki-source-5d032c6be684964aa2c401fa
    resource: repo://apps/decodex-gpui/src/agent_workspace.rs
  - id: openwiki-source-f339a4d1910db63ca305c2df
    resource: repo://apps/decodex-gpui/src/assistant_settings.rs
  - id: openwiki-source-7a7e7b3407a8222085c2d27e
    resource: repo://apps/decodex-gpui/src/composer_input.rs
  - id: openwiki-source-7b89f5bc6ecd604ca4e97dc2
    resource: repo://apps/decodex-gpui/src/composer_text.rs
  - id: openwiki-source-1291f5243fa6c9cb52149bda
    resource: repo://apps/decodex-gpui/src/shell.rs
  - id: openwiki-source-2f256c95c226c1326d164ad3
    resource: repo://apps/decodex-gpui/src/ui_feedback.rs
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-b1948e1beb6e361503aa2db1
    resource: repo://crates/decodex-codex/src/app_server_client.rs
  - id: openwiki-source-ecdf4586908bb6226955607a
    resource: repo://crates/decodex-codex/src/app_server_client/history_item.rs
  - id: openwiki-source-08977baecd43b927489f58e8
    resource: repo://crates/decodex-codex/src/app_server_client/item_context.rs
  - id: openwiki-source-39451b0d34adbe432c6dac48
    resource: repo://crates/decodex-codex/src/app_server_client/mcp_progress_tests.rs
  - id: openwiki-source-5e5574d1e537eea39ad3b494
    resource: repo://crates/decodex-codex/src/app_server_client/mcp_progress.rs
  - id: openwiki-source-830a575f82404942511da59b
    resource: repo://crates/decodex-codex/src/app_server_client/prediction.rs
  - id: openwiki-source-05eed4188305f36a07538b31
    resource: repo://crates/decodex-codex/src/app_server_client/provider_recovery.rs
  - id: openwiki-source-f13eb50e9ef32ef30a001558
    resource: repo://crates/decodex-codex/src/app_server_client/server_requests.rs
  - id: openwiki-source-70cef05a60580eb56e0ed4e5
    resource: repo://crates/decodex-codex/src/app_server_client/temporary_events.rs
  - id: openwiki-source-dc292a3cdb3064363ab29907
    resource: repo://crates/decodex-codex/src/app_server_client/temporary_structured.rs
  - id: openwiki-source-787f8ad27b8519fbed2bd039
    resource: repo://crates/decodex-codex/src/app_server_client/thread_fork.rs
  - id: openwiki-source-3f3906c6a18399735bd2c213
    resource: repo://crates/decodex-core/src/conversation.rs
  - id: openwiki-source-67a8dd518ed404cf3556afd6
    resource: repo://crates/decodex-protocol/src/agent_questions.rs
  - id: openwiki-source-eccf08613126ff810078b520
    resource: repo://crates/decodex-protocol/src/agent.rs
  - id: openwiki-source-caeefdea0805519b59a469aa
    resource: repo://crates/decodex-protocol/src/desktop_drafts.rs
  - id: openwiki-source-c01ab8da738707861c64c143
    resource: repo://crates/decodex-protocol/src/desktop_message_delivery.rs
  - id: openwiki-source-0e388e008b549ea179c5abe6
    resource: repo://crates/decodex-protocol/src/native_agents.rs
  - id: openwiki-source-95a7168e447de14b4b758f16
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_archive_tests.rs
  - id: openwiki-source-9e21e877b2d7ad96b0a4d637
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_capacity_tests.rs
  - id: openwiki-source-a490ea3fbcddb9c007caf196
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_context_tests.rs
  - id: openwiki-source-4a57fba4bea69171318c6323
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_fork_tests.rs
  - id: openwiki-source-ddbcad5474bc4311e2556223
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_recap_service_tests.rs
  - id: openwiki-source-4474c7ac8350396b75f4752c
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_skills_tests.rs
  - id: openwiki-source-3a1759d9e35679143260ea0f
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_structured_tests.rs
  - id: openwiki-source-b2869e6da778a74cb6afc667
    resource: repo://crates/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-720a745d503e0e60ebcad0c5
    resource: repo://crates/decodex-runtime/src/agent_detail.rs
  - id: openwiki-source-c3df87a54ef9d43795de5124
    resource: repo://crates/decodex-runtime/src/agent_message_history.rs
  - id: openwiki-source-2472acee5fc29ab48001c45d
    resource: repo://crates/decodex-runtime/src/agent_prompt_edit_host.rs
  - id: openwiki-source-3d25cb6558fde84d70520ac2
    resource: repo://crates/decodex-runtime/src/agent_read_state.rs
  - id: openwiki-source-adc5eb7bfe6eb3c7c00d1ff1
    resource: repo://crates/decodex-runtime/src/agent_recap.rs
  - id: openwiki-source-0fd8aafba525326a72dee733
    resource: repo://crates/decodex-runtime/src/agent_recap/host.rs
  - id: openwiki-source-ac4b738d63d48fc19492febe
    resource: repo://crates/decodex-runtime/src/agent_resources.rs
  - id: openwiki-source-c6a513f4a72008998a474ca0
    resource: repo://crates/decodex-runtime/src/agent_titles.rs
  - id: openwiki-source-7111b71a47931c3e55d3ff6f
    resource: repo://crates/decodex-runtime/src/agent_titles/host.rs
  - id: openwiki-source-5a9a9e8bb72a23939f23f6f6
    resource: repo://crates/decodex-runtime/src/agent_transcript.rs
  - id: openwiki-source-f4bc7020783c49a911b7fb29
    resource: repo://crates/decodex-runtime/src/agent_visibility.rs
  - id: openwiki-source-dbc533dc306a3f520c4241e0
    resource: repo://crates/decodex-runtime/src/agent.rs
  - id: openwiki-source-4a97944ff4c701a054e27291
    resource: repo://crates/decodex-runtime/src/agent/activity.rs
  - id: openwiki-source-052a4071b057633df77b1e21
    resource: repo://crates/decodex-runtime/src/agent/archive.rs
  - id: openwiki-source-13f64682e8d77fd2c031de39
    resource: repo://crates/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-25b711b5c98f4b49235a9888
    resource: repo://crates/decodex-runtime/src/agent/image_generation.rs
  - id: openwiki-source-acd129fd3a88516b785fc929
    resource: repo://crates/decodex-runtime/src/agent/instructions.md
  - id: openwiki-source-2a0e86d8a9789b05a13deccc
    resource: repo://crates/decodex-runtime/src/agent/prompt_edit.rs
  - id: openwiki-source-fc1953f5b3c611122b91ca17
    resource: repo://crates/decodex-runtime/src/agent/skill_usage.md
  - id: openwiki-source-631e27120327368f732ba4b7
    resource: repo://crates/decodex-runtime/src/agent/task_history.rs
  - id: openwiki-source-e464ca0bbad9eaab6ec7a754
    resource: repo://crates/decodex-runtime/src/agent/task_history/scoped.rs
  - id: openwiki-source-5af40fd50adccf5d93ff82a0
    resource: repo://crates/decodex-runtime/src/agent/tests/capacity.rs
  - id: openwiki-source-daa6d2b734110b9df8313b66
    resource: repo://crates/decodex-runtime/src/agent/tests/native_task_references.rs
  - id: openwiki-source-2e224a468b9f4baeca984e09
    resource: repo://crates/decodex-runtime/src/agent/tests/task_history.rs
  - id: openwiki-source-a4c75938a6b0995e02960ba0
    resource: repo://crates/decodex-runtime/src/agent/tests/unsent_input.rs
  - id: openwiki-source-64d7588c1af50398568a792e
    resource: repo://crates/decodex-runtime/src/agent/timeline.rs
  - id: openwiki-source-8d3e8e016f038e821f68dd0c
    resource: repo://crates/decodex-runtime/src/agent/timeline/media.rs
  - id: openwiki-source-88f0c8f25b91c6fdaa9933ae
    resource: repo://crates/decodex-runtime/src/agent/timeline/summary.rs
  - id: openwiki-source-a09c082db4ad1473c4d1e557
    resource: repo://crates/decodex-runtime/src/application.rs
  - id: openwiki-source-88b81a215b1bac061dad80ec
    resource: repo://crates/decodex-runtime/tests/native_qualification/model_errors.py
  - id: openwiki-source-c6bea677adcde563202b65b9
    resource: repo://crates/decodex-runtime/tests/native_qualification/response_identity.py
  - id: openwiki-source-58c0167d31c3e40dc89591ab
    resource: repo://database/src/agent_fork.rs
  - id: openwiki-source-19db8626100a957faa6818d2
    resource: repo://database/src/agent_questions.rs
  - id: openwiki-source-8df40b7eae979cd40a1dfa84
    resource: repo://database/src/agent_task_references.rs
  - id: openwiki-source-82bb214209944301d2efacfb
    resource: repo://database/src/agent_titles.rs
  - id: openwiki-source-dd880acfb699314e78cc9985
    resource: repo://database/src/agent/archive.rs
  - id: openwiki-source-7c1fe4a0f054521cb1d94e08
    resource: repo://database/src/agent/collaboration.rs
  - id: openwiki-source-86596187dc9df4e756031ef3
    resource: repo://database/src/agent/deletion.rs
  - id: openwiki-source-3f60f3a3aae45b3e3b355d3e
    resource: repo://database/src/assistant.rs
  - id: openwiki-source-28af4781ad8d9558410630da
    resource: repo://database/src/works.rs
generated: { by: "codex", at: "2026-12-19T15:50:45.275Z" }
---

# Conversation input, history and recovery

## Owners and normal input

The desktop composer stores editable client drafts. The service accepts a typed command with a stable identity, persists its input and dispatch state, and submits through the retained native Codex connection. Queue acceptance is not proof of provider execution. Thread, turn, account and process identities remain attached to observations and receipts.

The Agent composer and the separate ordinary History workbench share recovery mechanisms but are different consumers. Normal startup does not expose the ordinary workbench as a new navigation destination.

## Persistent Agent and Work context

The built-in [Assistant lifecycle](../decisions/assistant-lifecycle.md) keeps a stable identity across fresh native contexts. Assistant is always available from the sidebar; first use initializes an idle independent Agent without sending a message. It supports delegated independent Agents, teams, wakes and optional RAGFlow Memory. Renewal waits for a safe ordinary-input boundary, records exact native creation and activation receipts, then retains the current editor, loaded history and reading state. The saved draft follows only that Assistant's acknowledged context chain and remains editable, including after restart. Submitted commands and history references retain their original identities. The native context chain remains readable with exact thread, turn and item sources. Unknown creation is reconciled without blind replay. Retiring the old context unsubscribes it and does not run Agent archive cleanup.

Each user-created Agent has one current native conversation. It can own several Works and act as Project Lead without creating a permanent component manager. Direct work with any Agent keeps that conversation's own input and context. Current Work requirements and authorized Materials are read before assignment, recovery and assessment; a compacted summary alone is not the authority. Different Work records do not create independent native directories or sandboxes within that conversation.

The canonical tool revision uses Work business commands and native Subagents. Ordinary input retains its native conversation and recorded tool set. The selected Assistant can instead use the safe fresh-context lifecycle described above. A new local tool revision does not replace that conversation. The runtime checks the capabilities of the bound native context before it uses versioned tools. Old parent identifiers do not grant another persistent Agent input or private-history authority.

Work Results and command receipts are separate from the conversation's latest reply. Restored pending evidence remains awaiting the owner assessment. A requirement change rejects old completion; a pause stays effective after restart. Native continuation and exact terminal readback remain native-owned, with V1 native wait and qualified V2 idle wake limits in the [acceptance record](../testing/upstream-acceptance-boundaries.md).

### Find an Agent by assignment

Use the expanded sidebar or the conversation browser to read a short task below the conversation title. For example, if Iris checks inventory and Mira checks invoices, press **Command-K**, type **invoices**, then press **Return** to open Mira's conversation. The preview also helps identify the task in the relationship graph. Check the separate status to see if the Agent needs attention.

For local assignments, Decodex uses the latest confirmed delivery to the current conversation. It skips unconfirmed sends. A later ordinary user prompt clears the earlier assignment from the preview. Peer requests require a matching delivery and current instruction. Native Subagents can show their first native input. A Codex thread preview can therefore differ from the most recent local task.

The list shows up to 120 characters of task text. Decodex omits recognized credentials and can omit the preview to keep the full conversation list within its size limit. Treat ordinary task wording as visible before the chat opens.

## Drafts and uncertain outcomes

`agent_draft_storage` and `ClientDraftStore` keep the current editable input under its original conversation owner. A shared-store conflict merges current edits and unresolved delivery records. It does not create alternative whole-editor copies or a separate recovery manager. The current draft format is version 12. Creation intent is explicit, and execution settings store one exact service tier.

An exact local message has its own delivery state. A positively unsent message shows **Not sent** and **Resend** below its normal user bubble. Resend preserves the original input and its attachments; it does not replace text that the user entered later. Repeated retries refer to one successor event. An **Unconfirmed** message offers **Check status**: an unknown outcome is not safe to resend. Queue acceptance remains separate from native execution.

The original text stays visible and wraps inside the ordinary bubble at the end of the transcript. It scrolls with chat history and is not pinned above the input bar. The status and Resend action share one aligned row. Hover over the failure status to read its reason. There is no separate error panel or disclosure. Archived conversations have no retry accessory.

Persist input before dispatch. A lost response can mean that an operation ran. Check the exact saved receipt or native history before changing its state; do not resend an uncertain command. A later observation from another task, account or generation cannot settle it. Native closing-thread recovery resumes the existing conversation and keeps delivery evidence.

### Reconnect a saved send

A follow-up can lose its connection while the desktop saves the explicit Send operation. If dispatch has not started, the same live write-ahead slot waits for reconnection. The conversation shows **Waiting for connection. Nothing sent yet** and **Cancel send**. A fresh ready connection resumes the original command key, input, attachments and execution choices only for the same profile, runtime and conversation/thread. Pending requests and compaction keep the send paused. Later edits remain separate and are not cleared by the older input.

A changed source or target refuses that intent and keeps the draft. Cancel send removes the pending preview and retains current input. An ordinary offline draft is not an accepted send. Application restart, an attempted or uncertain delivery, a steer, a new conversation or a native child input does not gain automatic replay authority from this slot. Use the existing receipt and status workflow for uncertain outcomes.

## Native archive changes

Codex owns archive state. A confirmed archive removes every bound archived conversation, including the Assistant, from the active list and graph. The service keeps stored history and original relationships. Active descendants remain visible as independent roots in the active projection. See [archive synchronization](../architecture/chief-coordination.md#archive-synchronization).

On startup, Decodex waits for the service to finish loading before it checks the saved conversation. If the conversation is active, Decodex restores its editor. If the conversation is archived or missing, Decodex opens **New chat** with its own unsent draft or an empty input. It does not select another active chat, move the old text into the new chat, or send a message. Opening a conversation from **Archived** lets you read it and unarchive it. That read-only view does not reopen at startup.

When you archive the current chat or a refresh confirms its removal, Decodex cancels dictation and keeps the draft with its original work and thread. A failed read or a connection that is still starting does not switch the editor. Live separately checks whether its own conversation was removed or archived. A closed Side chat can return to its source. An unconfirmed delivery keeps its original target for reconciliation.

Archiving ends local pending interactions: never-dispatched input and failed-message retry records are discarded, old questions and request notices are retired, and pending automatic retries and scheduled checks are cancelled. Sent history, claimed delivery receipts, Work and Results remain. The current editor stays under its original owner.

After Codex restores the original thread, a positive active-list observation restores its original relationships through the normal background refresh. An application restart is not required. Opening that conversation restores its saved editor under the original work and thread IDs. Native child tabs follow the same complete-list rule and retain their own editor when removed from the active view. Restoration does not replay discarded input or an uncertain command.

## Delete an archived conversation

Delete removes the selected native conversation and every earlier context recorded for that same Assistant. The service confirms native absence before it purges local message copies, partial output and related conversation state. The desktop clears that conversation's saved drafts and cached history. A failed partial deletion remains visible in Archive for retry with the same native identities.

Deleting the Assistant chat keeps its stable identity, configuration and learned personal Memory. It returns to an empty idle conversation. Independently owned Work and Results remain available. Archive itself preserves history; restoring an archive does not resend the input that archive cancelled.

## Branch from the conversation list

For an existing locally managed conversation, choose **Fork** on its list row. Decodex opens that exact source, preserves the current drafts, and reads the latest completed native turn and its own user input. If needed, it uses the existing bounded earlier-history pages. An active turn is not selected. Incomplete, unavailable or summary-only history cannot supply a branch boundary.

Review the source, then choose **Fork**. This uses the existing **Fork** (after this turn) path; creation sends no input. **Cancel** closes the review without changing the source draft. A profile, thread, selected source or history change cancels the pending review. A native-only inventory row without a local source does not offer this shortcut and is not adopted. The [qualification](../testing/upstream-acceptance-boundaries.md#conversation-list-branch-qualification) records the focused checks and limits.

## Continue after a provider change

Changing the default provider applies to new conversations. Native Codex resumes and continues an existing conversation on its saved provider while that provider remains configured and native policy permits it. Ordinary branches and Side chats keep the saved source provider. Decodex uses this native admission result.

The existing recovery flow requires an actual structured `modelProviderMismatch` on the live native connection. In that case, Decodex keeps history readable and preserves the original draft. The feedback band above the disabled composer names both providers and offers **Fork** for the named current provider.

Choose **Fork** once to create and open a branch on the named current provider. Decodex reads the latest completed native turn, checks the current source and native configuration, and persists the existing fork intent before dispatch. There is no second confirmation. If the source or configuration changed, creation stops. It does not change the original conversation, send input, or bypass native policy.

Progress and recovery use the same feedback band and bordered buttons. An uncertain result checks the saved fork identity instead of creating another branch. The original draft remains saved.

The new branch receives the reviewed history prefix and the ordinary composer draft through the existing branch flow. The next explicit send shares that inherited context with the chosen provider. Unsent source messages are not retried automatically. Ordinary branching and Side chats retain their source provider; changing providers is this separate explicit choice.

The [qualification record](../testing/upstream-acceptance-boundaries.md#provider-recovery-qualification) distinguishes the exact native tests from a user's experience. The [historical refusal rehearsal](../operations/commands-and-validation.md#rehearse-provider-recovery) uses an isolated desktop profile and requires an artifact that emits that refusal; the current saved-provider regressions have separate exact-CLI evidence.

## Filter existing lists by status

The conversation browser and Work list offer their existing status labels as filters. Choose a label to narrow the current rows, or **All statuses** to clear that choice. Status filtering combines with the existing Project and text search filters; clearing status leaves those filters in place. Work stays grouped by Project.

Each list saves its own view choice. Switching views or opening a conversation does not replace the other list's selection or the source draft. A row that changes status can leave the filtered view; the selected label stays visible even when no rows match, so it can be cleared. Native child labels remain native observations, and Work completion remains an explicit business assessment.

Filtering reads the already retained list. It does not send input, change Work state, discover missing or archived conversations, or adopt unmanaged native rows. Exact row opening and Work detail loading keep their existing identities and ownership. See [the focused qualification](../testing/upstream-acceptance-boundaries.md#list-status-filter-qualification).

## Edit or branch at an earlier input

A locked conversation can offer **Fork** when its current native timeline contains a readable user prompt. Clicking it creates and opens a branch from that prompt's turn without a second confirmation. It uses the existing source preparation, native fork and receipt recovery path. It does not acquire the original writer's lease or unlock the source conversation. A stale timeline binding does not offer this entry.

Review the exact native item and complete input, including image, skill and mention identity. The confirmation panel offers four explicit choices:

| Choice | Native history | Draft |
| --- | --- | --- |
| **Fork** (before this prompt) | Create a fork before the selected input; keep the original conversation unchanged | Restore the edited canonical input on the new branch |
| **Fork** (after this turn) | Copy the selected completed turn and all earlier turns; keep the original unchanged | Copy the separate ordinary composer draft, including attachments and references; do not prefill the selected historical input |
| **Side chat** | Open a temporary native branch at the reviewed source boundary | Open its own composer without sending input. Closing the tab discards the Side chat. |
| **Remove turns from original and keep draft** | Revert the original before the selected input, removing it and all later turns | Keep the edited draft on the original thread |

A branch before the first input is an empty-prefix native fork, not an unrelated replacement conversation. Ordinary branches defer copied Goal continuation. A Side chat starts with an empty transcript and inherits the source context for inference. Its later turns stay in its own transcript. Opening any branch does not send input or start a model turn. Neither a fork nor a same-thread revert undoes workspace file changes.

The desktop saves the exact choice, destination and edited draft before dispatch. The service reserves the operation before one native write and records the returned fork ID. Ordinary forks validate the reviewed prefix. A temporary Side chat uses the verified fork identity on its current connection. If creation acceptance is unknown, retain the draft and read its receipt. The source keeps its normal history and has no branch-draft input fence.

For a before-input branch or same-thread edit, projection refresh and durable draft handback must finish before that destination can accept normal input. Images and skill references stay in the canonical input path. **Send edited input** remains a separate explicit action. Ordinary composer drafts remain independent. Resuming a saved confirmation retains its original choice rather than asking for a new destination.

## Archive or restore a saved Side chat

A saved attached Side chat keeps its original source, Project, role, provider and tool revision. It has its own transcript and starts without a copy of the source Goal. In the source conversation's header, select the **Conversation settings** gear and open **Side chats**. Choose **Open** to continue a verified active Side chat. The list shows up to 100 recent saved Side chats and tells you when there are more. Use **Refresh** to check their current status.

When a saved Side chat is idle, choose its **Archive** action in the header's **Side chats** menu. You can also choose **Archive Side chat** from the source's **Conversation settings**. After Decodex confirms the archive, the branch leaves the active tabs. Its native conversation and source relationship stay saved. Choose **View Archived** from the header menu, or open **Archived** in the sidebar. Select **Restore** for the Side chat, then open it again from the source. Native archive and parent-deletion rules still apply. The [attached-branch acceptance record](../testing/upstream-acceptance-boundaries.md#persistent-attached-branches) describes the original persistent branch fixtures.

In **Archived**, the row and preview show **From** followed by the source conversation's name, including when the source is archived. Search by words from the Side chat title, source name or project. You can combine words from those fields in one search. If Decodex still has the source relationship but cannot find the source conversation, it shows **Source conversation unavailable**.

## Open Side chats in tabs

The conversation header groups the source and its Side chats in one tab strip. The source tab is **Main**, or **Assistant** for the built-in Assistant. Use **+** beside the tabs or press Option-Command-S to open a temporary Side chat from the source's current native context. Decodex opens it without a second confirmation or a message send.

Side chats use their native conversation titles when available. Otherwise they use numbered names such as **Side chat 1** and **Side chat 2**. Active Side chats use the same name on the tab and in the source's **Conversation settings**. Archiving a Side chat preserves its name in **Archived**. For each source, saved chats count in creation order, including archived chats. Temporary Side chats get numbers after the saved ones. Discarding a temporary Side chat leaves saved numbers unchanged.

Each Side chat starts with an empty visible history and the reviewed source prefix in its model context. Later source messages do not automatically enter an existing Side chat. Continue the Side chat with its own composer. Switching tabs restores each conversation's draft and reading position. The strip scrolls horizontally and reveals the selected tab; existing activity indicators and header controls remain available.

Use the header's **Side chats** menu to **Open** an active tab or **Reopen** a hidden saved tab. A temporary tab's close action is **Discard temporary Side chat**. It discards the chat and returns to its source if it was selected. A saved tab's close action is **Hide tab**. The saved Side chat stays available in the header menu.

## Reference another conversation

In the composer, open **+** and choose **Reference Conversation…**. Search for the conversation and select it to add a reference to the current draft. The draft stays in the current conversation. You can remove the reference before you send the message.

A manager can read the selected conversation after Codex confirms delivery of your message. A draft or a pending delivery gives no access. The reference covers that conversation only. It does not give the manager access to other tasks in the same team or to a replacement conversation.

### Search across a manager's Work

Ask the manager to find an earlier message, for example an invoice number. It can search its own Work, earlier versions of its own conversations, assigned conversations and delivered references. Another manager's team stays outside that scope. Archived conversations require a separate search.

For paginated history, Decodex asks Codex to search visible messages in the permitted conversations. A page lists up to 20 matching conversations, most recent first. If a new reply changes the order, the next page skips conversations already checked. Start a new search if the set of permitted conversations changes.

For older or mixed history, Decodex filters the native content search results. An empty page can still have a continuation. Before it returns evidence, Decodex checks access again. Reading a result does not resume the task or send a message.

## Finish or cancel an edit

Cancel edit removes the exact saved draft when no confirmation, native receipt, pending handback, fork or send exists. Once a native operation may have run, closing the editor retains its identity for recovery. It does not cancel a confirmed history mutation or make an unknown send safe to repeat.

An accepted edited-input send removes its matching draft without creating a recovered archive copy. A completed after-turn branch removes the finished source edit operation; a before-input branch keeps the canonical draft on its new destination until the user sends it. Explicit Fork is the way to preserve the original conversation while continuing elsewhere.

Unfinished edit entries and Refresh conversation live in Details. The normal timeline shows the active editor or one unresolved-edit notice rather than a list of saved drafts. The current editor and unresolved edit operations retain their own identities; there is no saved-copy list.

## History and rendering

Native history supplies the transcript. If the initial timeline cannot load, Decodex tries saved native items, then a read-only summary of up to 100 recent turns. The summary shows available prompts and final replies. It omits intermediate activity. If all reads fail, history stays unavailable. Pending input and unfinished output can still show their delivery status.

A recovered **Task input** is an instruction from an Agent. For example, a request to check supplies for 30 people explains a reply that five containers are missing. Only a new, identified assignment at the start of a turn qualifies. Older instructions without the native marker and peer wake notifications can be absent. Reading the summary does not resend a request or change the Work.

Current native timeline readers preserve complete selected items through paging. Large approvals, long tool output, unfinished answers, native image references and public reasoning must not become fabricated complete text. Optional math, Mermaid, weather and rich previews keep source access and literal fallback. A historical opaque media reference does not prove the underlying media is currently available.

An active MCP tool can show a message such as **Scanning 12 of 30 partitions** beside its name. Decodex shows the latest message it receives for that call. Some servers send no updates. A message can be skipped or shortened. Wait for the tool result to confirm completion. The message disappears when the call ends or the connection closes. It does not enter saved history or wake the Agent.

Complete Markdown export reads the full native conversation through its history owner. The service transfers bounded chunks tied to the exact source and export token, then releases the temporary document. The desktop can save it to a file or copy it. **Loaded excerpt** is a distinct action and must not be described as a complete export when older history is not loaded.

### Find conversation text

Open **Cmd-F** or the search control in the conversation header. Type literal text, then use **Previous**, **Next**, Enter or Shift-Enter to move between matching loaded records. Escape closes the query. Find owns Enter while open and preserves the message draft.

Find reads the existing timeline, including text in folded activity and the retained live reply. It temporarily reveals the current matching group without changing manual disclosures. The matched native text revision stays readable during refresh and resize. Use **Load earlier and search** to extend the search through the existing older cursor. The count covers the loaded window; shortened output and unavailable full tool output remain incomplete. Summary-only history does not provide a complete-search claim. This adds no search database, history importer or new native execution request.

### Read items near a known message

Choose **Show in conversation** in an expanded tool or evidence detail. If the exact native item is already loaded, the main conversation scrolls to it, highlights it and temporarily opens its process group. This path does not query history again. Ordinary messages have no nearby-history button.

If the item is not loaded, the existing native history owner reads that item and up to three earlier and three later items in its exact turn. The main transcript shows this bounded window through the ordinary message and tool renderers. **Earlier messages** and **Later messages** replace the window through native opaque cursors. Item pages have no canonical timeline positions, so they are not joined to a nonadjacent cached page.

**Return to conversation** stays below the conversation header while this window is open. It restores the previous reading position and keeps the composer draft. Find and Latest also return to the ordinary conversation. Background history refresh does not replace the active location. Failed reads retain the current page; a changed runtime or thread discards a late result. A selected native child uses its own exact thread.

This read starts no inference and adds no history store, global search or cross-turn reconstruction. Shortened text and unavailable source data remain explicit. See [the presentation qualification](../testing/upstream-acceptance-boundaries.md#native-item-navigation-presentation-repair) for the executed fixtures and unmeasured installed-app limits.

### Find conversations for a registered resource

In the existing Resources panel, choose **Related conversations** for a resource. The service queries the native store with that resource's exact existing type and identity key. Use **All**, **Current** or **Archived** and **Next conversations** to read the native result pages.

**Open conversation** navigates only to an exact current local thread. For a hidden archived conversation, a changed binding or an unmanaged owner, **Copy conversation reference** copies the native identity. This lookup does not adopt that conversation. Account labels use retained local bindings; a missing binding stays unknown. Current account processes share one native store, so the catalog query does not need a separate query for every login.

Only registered native associations are searched. Earlier uploads, PDFs and matching filenames do not create new associations. The lookup adds no file scan, retrospective index, association write or deletion authority.

## Terminal model errors and item identity

A native `modelNotFound` result is terminal. Its provider message and typed classification remain available in live results, stored history and a cold read; Decodex does not turn it into a capacity retry. Capacity recovery requires its own exact failed-turn evidence. A changed model or later user request is a separate action.

A native `policyCapacityUnavailable` error remains distinct from overload and persists through cold history. Decodex does not schedule its overload recovery for this error. Native transport retries have their own bounded configuration and do not authorize a Decodex continuation.

Native history also keeps one nonempty item identity when a provider assistant message omits its ID. The source-access and cold-read probes inspect the existing result without another inference request. See [acceptance boundaries](../testing/upstream-acceptance-boundaries.md#terminal-errors-and-external-context) for the exact artifact and transport limits.

## Read state and exact item details

Task preferences shows the native read state for the current root conversation and explicit read/unread actions. Refresh does not acknowledge a result. A mark is bound to the reviewed source and native receipt revision; source drift, an unavailable receipt or a stale revision requires a fresh read rather than an automatic retry. Native child conversations and the Dock's local status are separate.

Expanded tool and file details read the exact native history item through the current `thread/items/read` API. An unavailable read remains an error. This does not replace complete transcript export or add a bulk media loader.

For a generated image, open the activity details to see the path that the execution environment reported. That path can be on another machine. Decodex uses the image data from the call for the preview. **Image available in chat only** means Codex returned the image without a saved file reference.

To use a generated image in a project, tell the Agent which result to keep. You can give a destination such as `assets/hero.png`. The Agent should verify the delivered file and use a new name if the file exists, unless you ask to replace it. The path in the generation details identifies the original image. See [generated image delivery](models-and-settings.md#generated-image-delivery).

For a file move, approval and activity details show **Move destination** once. If Codex also puts the same destination at the end of the diff, Decodex omits that final line from the detail view. It keeps the full diff when the destinations differ or the item has no separate destination. The original history item stays unchanged.

## Automatic conversation titles

Titles are automatic and require no extra action. After the first eligible completed user exchange, the service summarizes the goal in a short title in the user's language. A generated title has at most 36 characters. It describes the topic instead of copying the opening words. The sidebar, conversation browser and Side chat tabs read the same native topic. Agent identity and Work titles do not change.

After seven more completed user exchanges, the service reviews the recent focus against the current title. Details, progress updates and brief tangents keep that title. A sustained change of focus can replace it. Opening saved history and snapshot refresh do not start inference. Existing conversations wait for an eligible completion; this is not a bulk history rename.

The service uses the current account and provider. It selects GPT-5.6-Luna at low effort only if that choice appears in the live OpenAI catalog; otherwise it uses the source model. The bounded prompt contains recent public user and final assistant messages, excluding native tool and reasoning frames. It runs through the isolated ephemeral structured adapter shared with Recap. Native connection-owned routes keep temporary events private, then interrupt or detach the exact temporary turn as required. Private inference does not invalidate foreground questions or reviews. Source history, draft and normal input remain separate.

The native name is authoritative. The service checks the originating source, current settings and native name before publishing through `thread/name/set`, then reads it back. An observed manual rename cancels automatic replacement. Name revisions have a separate guard, so an automatic title update preserves an existing Recap and task settings. An unavailable source, failed inference, malformed result or failed readback keeps the previous title. The next eligible completion can retry. A successful review advances the durable checkpoint even when the title stays the same.

Title observations use the existing resolved inbox journal. They do not wake an Agent or enter transcript pages. Current bindings and their title map share the atomic work snapshot. No new title table, timer, preference or startup migration is required.

The implementation reference is the official [TUI title owner at the original reviewed source 67f0994b](https://github.com/openai/codex/blob/67f0994b532b8740f14b5b738af7b7b2a915b1d6/codex-rs/tui/src/app/thread_title.rs) and its isolated structured-request helper. That source supplies initial title generation; the seven-exchange topic review is Decodex policy. Schemas generated from the selected binary verify the native primitives. This does not imply a dedicated server title-generation API or use `thread/sample` for titles. See [qualification boundaries](../testing/upstream-acceptance-boundaries.md#automatic-conversation-title-qualification).

## Recap and questions

Manual recap is available. Automatic recap is a separate preference and defaults off; it is unrelated to scheduled upstream maintenance. Recap generation uses the native task and exact publication identity. A foreground result does not qualify a long background eligibility timer.

Each automatic title and task recap uses a fresh [temporary Codex thread](../../crates/decodex-codex/src/app_server_client/temporary_structured.rs). Decodex supplies the instructions, conversation excerpts and output format. The model receives no tools or execution environment. It does not inherit instructions from project or home `AGENTS.md` files or configured prompt files. Managed hooks still apply. Ordinary conversations keep their own instructions.

Recaps use read-only access, even when the source conversation is closed. Titles preserve a named custom permission profile and use read-only access for built-in profiles. Before sending excerpts, Decodex checks the permissions and temporary status and requires `isolatedDynamicTools: true` in the native response. If Codex rejects the request or cannot confirm isolation, Decodex keeps the existing title or reports that it could not generate the recap. It does not retry with less restrictive settings.

Asynchronous questions keep explicit answers and Skip. Structured replies use an array with the exact ID of each question. A message can contain several questions. If the question ID exceeds 512 bytes, Decodex quotes the question above the answer in plain text. The separate nonblocking timeout policy can produce an empty answer after its grace period and countdown.

Only your answer can mention a skill or plugin. If the question asks “Use `$prompt`?” and you answer “No”, the quoted name does not select that skill. You can still request another skill by name in your answer.

An exact native `completed`, `interrupted` or `failed` turn receipt retires that turn's pending question cards. For questions first received live, the desktop returns nonblank unsent custom answers to the ordinary composer in question order. Existing composer text stays first. In the active composer, the append is one undoable edit. For an inactive conversation, the text is saved with its own draft. Nothing is sent automatically.

A pending submission is not recovered as a new answer. Replayed historical questions and a current misalignment finding do not trigger this append. If the composer has no room, the answer remains saved and the UI explains how to make room; an existing history refresh can retry restoration. Thread binding, recovery state and bounded identity reads still apply. This does not interpret an unavailable history read as completion.

For parent escalation and exact event receipts, use [Agent coordination](../architecture/chief-coordination.md#native-contributions-and-independent-collaboration).

## Ask about a passage in a Side chat

Select response text and choose **Ask in side chat**, or use the question icon beside a completed response. The icon appears on hover or keyboard focus. Both actions open a temporary Side chat through the same path as **+**.

The new Side chat opens with the selected text or clicked response quoted in its normal message draft. Add a question and send it. Creation does not send the quote. Follow-up questions use the same composer and retain the Side chat's earlier replies. The source conversation keeps its own draft and history.

Ordinary forks and Side chats keep the source provider and pass its current native model, reasoning effort and service tier when reported. This uses the conversation settings rather than its older creation defaults. A fork that explicitly recovers onto another provider uses that target provider's defaults.

A long quote uses a marked, Unicode-safe excerpt within the normal composer limit, with space left for the question. Selection callbacks reject a replaced source. The model inherits the prepared conversation prefix; selecting an earlier passage does not rewind that context to the passage's turn. Later source messages do not automatically enter the Side chat.

The former manual **Ask separately** popover and composer entry are removed. Native `thread/sample` remains available for next-message suggestions below. It obtains one response without running tools, creating a persistent Side chat or adding input to the source.

## Next-message suggestions

With **Settings > Agents > Assistance > Next-message suggestions** enabled, the latest completed answer in the selected independent root conversation can trigger one native suggestion request when the conversation and composer are idle and no suggestion request exists. This also applies after the App restarts, the conversation reopens or its local suggestion state is cleared. The preference defaults on. Turning it off prevents new automatic requests; turning it back on can suggest a follow-up for the current answer. It uses the conversation's model and quota. It does not run tools or send input to the parent conversation.

The current suggestion appears inline in the empty composer and wraps with the same width and line-height rules as normal input. Only a new conversation shows a quote; an existing conversation without a suggestion shows the ordinary message placeholder. Focus the same idle conversation's empty message field and press **Tab** to insert the current suggestion as one undoable edit. Send it separately after review. Other fields, Shift-Tab and a nonempty draft keep normal focus navigation. Text entered while the suggestion is generated stays in place. Clear the current draft before accepting a suggestion. A replaced thread or stale sample cannot supply a new draft.

Existing history and snapshot refreshes observe the new completed answer. Opening saved history, repeated refreshes and failed turns do not trigger generation. Generation can finish while the user edits a draft; it does not replace that draft. Attachments, task references and active voice input also keep the current draft in place. A skipped trigger does not run later when the editor is cleared. Automatic generation does not move the scroll position.

Suggestions use the exact retained native sampling request. Changing the source discards the local suggestion state and permits a new request for the selected source. It does not cancel the parent conversation or resend an uncertain command. A late result cannot supply a draft for a replaced source. An unavailable or failed sample supplies no suggestion. There is no automatic fallback to a tool-enabled prediction fork.

The [retained contract and test identities](../../automations/upstream/retained-contracts.json) record the scoped interface and wire checks. Existing native sampling qualification is reused; these checks do not establish live-provider suggestion quality or installed-app acceptance.

## Explicit prediction capability

The adapter can create one ephemeral prediction fork of a loaded parent, with the native model, provider, environment, context, tools and permissions inherited. Its bounded structured run has a 30-second deadline and exact-thread cleanup; cancellation before inference makes no model request. It does not send to the parent, modify a draft or schedule background predictions. Callers must authorize inherited tool use. The suggestion UI above uses native sampling instead of this tool-enabled fork. This fork must not replace the tool-free recap path.

## Evidence and extension boundary

Verify restart, concurrent edits, failed-message retry and uncertain-message status against the actual app artifact; a historical receipt does not qualify the current installed build. Start code investigation with `agent/prompt_edit.rs`, `agent_prompt_edit.rs`, the draft owners and their focused tests. See [acceptance boundaries](../testing/upstream-acceptance-boundaries.md) and [Agent coordination](../architecture/chief-coordination.md).
