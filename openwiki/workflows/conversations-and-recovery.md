---
type: Reference
title: "Conversation input, history and recovery"
description: "Explicit native branches, same-thread edits, canonical drafts, complete export and uncertain result recovery."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T09:46:59.246Z
sources:
  - id: openwiki-source-57d10841f5fb36da579b15f7
    resource: repo://apps/decodex-client/src/attention.rs
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-87579f563b92dea38decb6e8
    resource: repo://apps/decodex-client/src/client/delivery.rs
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-44aa55887b54590ecc5f8adc
    resource: repo://apps/decodex-client/src/composer/attachments.rs
  - id: openwiki-source-8e0113f8f4f34cf41340ecbe
    resource: repo://apps/decodex-client/src/composer/details.rs
  - id: openwiki-source-1a68a5d329c6103a6cd7f239
    resource: repo://apps/decodex-client/src/composer/details/resources.rs
  - id: openwiki-source-712aec84cbf36be653d4f0ee
    resource: repo://apps/decodex-client/src/composer/suggestions.rs
  - id: openwiki-source-aaad73c239fc171e8ea938fb
    resource: repo://apps/decodex-client/src/composer/voice.rs
  - id: openwiki-source-37558e60946cba6ea26fab51
    resource: repo://apps/decodex-client/src/composer/voice/live.rs
  - id: openwiki-source-7569f1e88ffea82b376e4fbf
    resource: repo://apps/decodex-client/src/composer/welcome.rs
  - id: openwiki-source-089416ff3a3d14ee079fa032
    resource: repo://apps/decodex-client/src/drafts.rs
  - id: openwiki-source-08472d7b1b695e83a9d628fc
    resource: repo://apps/decodex-client/src/drafts/store.rs
  - id: openwiki-source-6cd357ac4689faa2d8166501
    resource: repo://apps/decodex-client/src/islands/status.rs
  - id: openwiki-source-11b45efed81072ca9b970974
    resource: repo://apps/decodex-client/src/menu.rs
  - id: openwiki-source-eb88c17a8448e5b1e983d1fb
    resource: repo://apps/decodex-client/src/prompt.rs
  - id: openwiki-source-64277aeed315f914a96a92a9
    resource: repo://apps/decodex-client/src/prompt/jobs.rs
  - id: openwiki-source-a3724d960bbabd58038454ae
    resource: repo://apps/decodex-client/src/prompt/recovery.rs
  - id: openwiki-source-6b9f815602ec204b34e0bf05
    resource: repo://apps/decodex-client/src/prompt/view.rs
  - id: openwiki-source-a8d72a32f3efb9415d90b4ad
    resource: repo://apps/decodex-client/src/requests/history.rs
  - id: openwiki-source-8ab345a5b0cdaffe7c443df5
    resource: repo://apps/decodex-client/src/requests/history/drafts.rs
  - id: openwiki-source-c39bbbd2617b04dd08293242
    resource: repo://apps/decodex-client/src/requests/recovery.rs
  - id: openwiki-source-9ef8fe10e4ffb3541f221d3c
    resource: repo://apps/decodex-client/src/service/mutation.rs
  - id: openwiki-source-d37bbd710dfcf123ed91af8d
    resource: repo://apps/decodex-client/src/settings/recaps.rs
  - id: openwiki-source-2048a7c98ac2a88b4366b88b
    resource: repo://apps/decodex-client/src/settings/shortcuts.rs
  - id: openwiki-source-ca3614b6b603cc3c5850241e
    resource: repo://apps/decodex-client/src/sidebar.rs
  - id: openwiki-source-abcfa996db5a60002b69a90e
    resource: repo://apps/decodex-client/src/sidebar/actions.rs
  - id: openwiki-source-8e23de0b196b0ddabd529832
    resource: repo://apps/decodex-client/src/sidebar/catalog.rs
  - id: openwiki-source-4e0b0cb63b5a53af88a53255
    resource: repo://apps/decodex-client/src/sidebar/catalog/page.rs
  - id: openwiki-source-05eb595a839994bf42b19d37
    resource: repo://apps/decodex-client/src/sidebar/model.rs
  - id: openwiki-source-490187e3a4dce27c22ea2371
    resource: repo://apps/decodex-client/src/sidebar/receipts.rs
  - id: openwiki-source-388832889562de53e30a3c5e
    resource: repo://apps/decodex-client/src/sidebar/search.rs
  - id: openwiki-source-a4b7524ecc57db986532a03a
    resource: repo://apps/decodex-client/src/sidebar/search/messages.rs
  - id: openwiki-source-35e85a1805673e76fe8570af
    resource: repo://apps/decodex-client/src/tabs.rs
  - id: openwiki-source-13f56920aebe772809cff1b1
    resource: repo://apps/decodex-client/src/tabs/branches.rs
  - id: openwiki-source-b76d5e856dde6839194b9f78
    resource: repo://apps/decodex-client/src/tabs/find.rs
  - id: openwiki-source-633426c21cddfc21a460d82c
    resource: repo://apps/decodex-client/src/tabs/options.rs
  - id: openwiki-source-6783c8d63e108129564421e4
    resource: repo://apps/decodex-client/src/tabs/transcript.rs
  - id: openwiki-source-8e87f3d266951e874ea0e094
    resource: repo://apps/decodex-client/src/timeline.rs
  - id: openwiki-source-50df2bd2763e6d30f1a5eb4b
    resource: repo://apps/decodex-client/src/timeline/delivery.rs
  - id: openwiki-source-a5c30940b519dce06b7f964b
    resource: repo://apps/decodex-client/src/timeline/find.rs
  - id: openwiki-source-6a9ce9ff937109b829e63617
    resource: repo://apps/decodex-client/src/timeline/find/context.rs
  - id: openwiki-source-b032e47ce96e8ebdaa9da888
    resource: repo://apps/decodex-client/src/timeline/metrics.rs
  - id: openwiki-source-adbdf2b821428f511bc84beb
    resource: repo://apps/decodex-client/src/timeline/pages.rs
  - id: openwiki-source-784acef896096825c555f092
    resource: repo://apps/decodex-client/src/timeline/process.rs
  - id: openwiki-source-6cff318b5b56d90e89d4c014
    resource: repo://apps/decodex-client/src/timeline/rich_text.rs
  - id: openwiki-source-1b49fe3b38a760f75a4272d9
    resource: repo://apps/decodex-client/src/timeline/seen.rs
  - id: openwiki-source-added8a8a6668440f9e62256
    resource: repo://apps/decodex-client/src/timeline/tests.rs
  - id: openwiki-source-471604eaa6ea219a765af16a
    resource: repo://apps/decodex-client/src/work.rs
  - id: openwiki-source-9ae6e89df547eb5a4aad9f27
    resource: repo://apps/decodex-client/src/work/list.rs
  - id: openwiki-source-86484951f673922b6bf72d8a
    resource: repo://apps/decodex-client/src/work/overview/inspector.rs
  - id: openwiki-source-8a460625c5629bcdcf173026
    resource: repo://apps/decodex-client/src/work/overview/tasks.rs
  - id: openwiki-source-d3150ae619c8c781abd42785
    resource: repo://apps/decodex-client/src/work/relations/data.rs
  - id: openwiki-source-2b5b6afba37d8ecfcda2a965
    resource: repo://apps/decodex-client/src/work/relations/geometry.rs
  - id: openwiki-source-fe484c91671dfa1f398a9464
    resource: repo://apps/decodex-client/src/work/relations/paint.rs
  - id: openwiki-source-49b48f654b16080350348cbe
    resource: repo://apps/decodex-client/src/work/reply.rs
  - id: openwiki-source-2887e5d94a58be35ae914b0b
    resource: repo://apps/decodex-client/src/work/saved.rs
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-f8d62dec0441d34fc62844d6
    resource: repo://packages/decodex-codex/src/app_server_client.rs
  - id: openwiki-source-7fd09b8381c77167be15c501
    resource: repo://packages/decodex-codex/src/app_server_client/archive.rs
  - id: openwiki-source-4df6311677bb089649fd918e
    resource: repo://packages/decodex-codex/src/app_server_client/history.rs
  - id: openwiki-source-8af328bf6ed82e3f2e90cc5d
    resource: repo://packages/decodex-codex/src/app_server_client/mcp_progress.rs
  - id: openwiki-source-eee4503b4d05bb92cd896323
    resource: repo://packages/decodex-codex/src/app_server_client/prediction.rs
  - id: openwiki-source-02891e5cb8fe59bcce91b6c5
    resource: repo://packages/decodex-codex/src/app_server_client/provider_recovery.rs
  - id: openwiki-source-c872d5bec163a028360d277a
    resource: repo://packages/decodex-codex/src/app_server_client/read_state.rs
  - id: openwiki-source-b222a3d158c2a2ffb66fd870
    resource: repo://packages/decodex-codex/src/app_server_client/search.rs
  - id: openwiki-source-61cfdb6890a10e982b751b98
    resource: repo://packages/decodex-codex/src/app_server_client/server_requests.rs
  - id: openwiki-source-3fea7ff00b34561ada2ea98e
    resource: repo://packages/decodex-codex/src/app_server_client/temporary_events.rs
  - id: openwiki-source-eb659c60e43fcba494df6425
    resource: repo://packages/decodex-codex/src/app_server_client/temporary_structured.rs
  - id: openwiki-source-b5bcd4929a8d240e90c88624
    resource: repo://packages/decodex-codex/src/app_server_client/thread_fork.rs
  - id: openwiki-source-6af9c5ba48e1d77f585e2d57
    resource: repo://packages/decodex-codex/src/app_server_client/transcript.rs
  - id: openwiki-source-fe4494cd0891284dc1011c24
    resource: repo://packages/decodex-codex/src/capability.rs
  - id: openwiki-source-1a9778c49490d97726509b50
    resource: repo://packages/decodex-core/src/conversation.rs
  - id: openwiki-source-8d204639a1f4d9371cab418e
    resource: repo://packages/decodex-database/src/agent_misalignment.rs
  - id: openwiki-source-bc6aad3f328fae3c88405138
    resource: repo://packages/decodex-database/src/agent_questions.rs
  - id: openwiki-source-89883683dc85b2c02d8fcd61
    resource: repo://packages/decodex-database/src/agent_task_references.rs
  - id: openwiki-source-c93d8c85a4323a8b73481f6f
    resource: repo://packages/decodex-database/src/agent_titles.rs
  - id: openwiki-source-4304d15536dcebb2dae21ad5
    resource: repo://packages/decodex-database/src/agent_titles/tests.rs
  - id: openwiki-source-9719f8a03697b4871fbfb430
    resource: repo://packages/decodex-database/src/agent.rs
  - id: openwiki-source-daf7edf6f82b3a3e5e95fab1
    resource: repo://packages/decodex-database/src/agent/archive.rs
  - id: openwiki-source-292c8546dcac70b1b1eff377
    resource: repo://packages/decodex-database/src/agent/collaboration.rs
  - id: openwiki-source-e0054fea7393cfe9b537ab46
    resource: repo://packages/decodex-database/src/agent/deletion.rs
  - id: openwiki-source-2e1bfff8980f4a7dba9730d4
    resource: repo://packages/decodex-database/src/agent/tests/async_turn_end.rs
  - id: openwiki-source-1ab492a90a43cf5ea48d5ea8
    resource: repo://packages/decodex-database/src/agent/tests/input_retry.rs
  - id: openwiki-source-f481660441a21bcc4441f1b8
    resource: repo://packages/decodex-database/src/assistant.rs
  - id: openwiki-source-244559324f893bf10a1de9e1
    resource: repo://packages/decodex-database/src/works.rs
  - id: openwiki-source-a9bbd2a303960f2c3b381540
    resource: repo://packages/decodex-protocol/src/agent_questions.rs
  - id: openwiki-source-c24db80946db14c424cf3bb5
    resource: repo://packages/decodex-protocol/src/agent.rs
  - id: openwiki-source-c1b666f83406859faaeb3ba7
    resource: repo://packages/decodex-protocol/src/client.rs
  - id: openwiki-source-a90280daff1d04ccd5025fd5
    resource: repo://packages/decodex-protocol/src/desktop_drafts.rs
  - id: openwiki-source-cce2a1276a4dc46d6b513802
    resource: repo://packages/decodex-protocol/src/native_agents.rs
  - id: openwiki-source-92db82d67ba8a2a572a6ca0d
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_archive_tests.rs
  - id: openwiki-source-7a3d2f1c48381517e1d78413
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_capacity_tests.rs
  - id: openwiki-source-52ba125d438b8fd5dbd05320
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_fork_tests.rs
  - id: openwiki-source-846b5ef7918f6774295dcdf1
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_misalignment_tests.rs
  - id: openwiki-source-a39781b690f9e947a7409b8d
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_read_state_tests.rs
  - id: openwiki-source-09b33b18ef28bab3f4d38ba1
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_recap_service_tests.rs
  - id: openwiki-source-6a15430927b3c88c788c4a91
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_skills_tests.rs
  - id: openwiki-source-370294b514dce12d0dc0fa80
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_structured_tests.rs
  - id: openwiki-source-32abaefed7234dccfae76625
    resource: repo://packages/decodex-runtime/src/agent_collaboration_detail.rs
  - id: openwiki-source-43efce6c4d81969225e74bcc
    resource: repo://packages/decodex-runtime/src/agent_detail.rs
  - id: openwiki-source-bb5257de7915f0d5811a3668
    resource: repo://packages/decodex-runtime/src/agent_host.rs
  - id: openwiki-source-a970f0f399df52a07be4b3ce
    resource: repo://packages/decodex-runtime/src/agent_message_history.rs
  - id: openwiki-source-85f04c6cef7bfca77198e16c
    resource: repo://packages/decodex-runtime/src/agent_prompt_upload_host.rs
  - id: openwiki-source-704559b70930684b45e1e3e3
    resource: repo://packages/decodex-runtime/src/agent_read_state.rs
  - id: openwiki-source-2b8d05444ebe5329c686ba6c
    resource: repo://packages/decodex-runtime/src/agent_recap.rs
  - id: openwiki-source-67321e4bfc644ae02dd297b1
    resource: repo://packages/decodex-runtime/src/agent_recap/host.rs
  - id: openwiki-source-8f9d4418860499e35f465618
    resource: repo://packages/decodex-runtime/src/agent_titles.rs
  - id: openwiki-source-40705b8cefebf7b5912bbb64
    resource: repo://packages/decodex-runtime/src/agent_titles/host.rs
  - id: openwiki-source-5a73b441f3c369949b518b8c
    resource: repo://packages/decodex-runtime/src/agent_titles/tests.rs
  - id: openwiki-source-ec94e558f2653385f2f092b7
    resource: repo://packages/decodex-runtime/src/agent_transcript.rs
  - id: openwiki-source-9c1e71cd960343076d3103eb
    resource: repo://packages/decodex-runtime/src/agent_visibility.rs
  - id: openwiki-source-b6c7e1ff59c73b0e854405e3
    resource: repo://packages/decodex-runtime/src/agent.rs
  - id: openwiki-source-2e2dec590734f20d8d94ced4
    resource: repo://packages/decodex-runtime/src/agent/activity.rs
  - id: openwiki-source-1980c27cade944e9e6241eea
    resource: repo://packages/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-26ab8ed53baad1a25bfd67c2
    resource: repo://packages/decodex-runtime/src/agent/async_projection.rs
  - id: openwiki-source-92e8cf8eace18b82cd2a9f4f
    resource: repo://packages/decodex-runtime/src/agent/image_generation.rs
  - id: openwiki-source-39ba26066619058a9fb44941
    resource: repo://packages/decodex-runtime/src/agent/managed_tools_tests.rs
  - id: openwiki-source-1c3e78f5cdba8ad344e3d4da
    resource: repo://packages/decodex-runtime/src/agent/managed_tools.rs
  - id: openwiki-source-0845be907e4a64c3c0be5491
    resource: repo://packages/decodex-runtime/src/agent/observations.rs
  - id: openwiki-source-f2b17a23722d01afcad27a24
    resource: repo://packages/decodex-runtime/src/agent/prompt_edit.rs
  - id: openwiki-source-1cf8258ae86c5ba5d40650d5
    resource: repo://packages/decodex-runtime/src/agent/task_history.rs
  - id: openwiki-source-7852069507c4eade9b0cfc0b
    resource: repo://packages/decodex-runtime/src/agent/task_history/scoped.rs
  - id: openwiki-source-2f40077fa28c185c2b3fb95b
    resource: repo://packages/decodex-runtime/src/agent/tests.rs
  - id: openwiki-source-77475126a393d511c232c2ba
    resource: repo://packages/decodex-runtime/src/agent/tests/capacity.rs
  - id: openwiki-source-a6e859a5fb586b9c6b3181cb
    resource: repo://packages/decodex-runtime/src/agent/tests/native_task_references.rs
  - id: openwiki-source-523debe8ca17895c83156a85
    resource: repo://packages/decodex-runtime/src/agent/tests/prompt_edit.rs
  - id: openwiki-source-b9ac4c4832661a9ff874d9a7
    resource: repo://packages/decodex-runtime/src/agent/tests/task_history.rs
  - id: openwiki-source-85392b9524316c004d35e68f
    resource: repo://packages/decodex-runtime/src/agent/tests/work_contract.rs
  - id: openwiki-source-d5fde31a3c7a05d0a48b3efc
    resource: repo://packages/decodex-runtime/src/agent/timeline.rs
  - id: openwiki-source-9d8e3a4b92c7187a0e16eed8
    resource: repo://packages/decodex-runtime/src/agent/timeline/media.rs
  - id: openwiki-source-d9eac90408f9aaa787d812fd
    resource: repo://packages/decodex-runtime/src/agent/timeline/summary.rs
  - id: openwiki-source-f3a862f75e057947c429664e
    resource: repo://packages/decodex-runtime/src/agent/work.rs
  - id: openwiki-source-72909210ef624ec1dd6d5a43
    resource: repo://packages/decodex-runtime/src/agent/work/delivery.rs
  - id: openwiki-source-0b3b2cc522405a962522ba64
    resource: repo://packages/decodex-runtime/src/application_workspace.rs
  - id: openwiki-source-19ebe537abb8a57fe49cf7f7
    resource: repo://packages/decodex-runtime/src/application.rs
  - id: openwiki-source-cb8b151652924907f2965b62
    resource: repo://packages/decodex-runtime/src/native_agents.rs
  - id: openwiki-source-af59331de188e4c4b526e374
    resource: repo://packages/decodex-runtime/src/ragflow.rs
  - id: openwiki-source-b8b7d2511761be36a200bebd
    resource: repo://packages/decodex-runtime/tests/native_qualification/model_errors.py
  - id: openwiki-source-f25f29106711c7be79bedbff
    resource: repo://packages/decodex-runtime/tests/native_qualification/response_identity.py
generated: { by: "codex", at: "2027-01-02T09:46:59.246Z" }
---

# Conversation input, history and recovery

## Owners and normal input

The desktop composer stores editable client drafts. The service accepts a typed command with a stable identity, persists its input and dispatch state, and submits through the retained native Codex connection. Queue acceptance is not proof of provider execution. Thread, turn, account and process identities remain attached to observations and receipts.

Use the chat composer for normal input. It sends each request through the service. Opening a draft, inspecting history or reviewing a fork does not submit text.

A reply to a running conversation uses the active turn ID reported by Codex. If the turn finishes during the check, the service stops that submission. The [pending input rules](../architecture/chief-coordination.md#inbox-and-native-queues) also apply after a restart.

## Persistent Agent and Work context

The built-in [Assistant lifecycle](../decisions/assistant-lifecycle.md) keeps a stable identity across fresh native contexts. Assistant is always available from the sidebar; first use initializes an idle independent Agent without sending a message. It supports delegated independent Agents, teams, wakes and optional RAGFlow Memory. Renewal waits for a safe ordinary-input boundary, records exact native creation and activation receipts, then retains the current editor, loaded history and reading state. The saved draft follows only that Assistant's acknowledged context chain and remains editable, including after restart. Submitted commands and history references retain their original identities. The native context chain remains readable with exact thread, turn and item sources. Unknown creation is reconciled without blind replay. Retiring the old context unsubscribes it and does not run Agent archive cleanup.

Keep typing in **Assistant** to continue the same exchange. To work on a separate question, select **New chat** in the title bar. Select **Assistant** to return to your draft. Look for earlier personal conversations in **Search and commands**. See [the navigation rules](../architecture/desktop-workspace.md#information-hierarchy).

Each user-created Agent has one current native conversation. It can own several Works and act as Project Lead without creating a permanent component manager. Direct work with any Agent keeps that conversation's own input and context. Current Work requirements and authorized Materials are read before assignment, recovery and assessment; a compacted summary alone is not the authority. Different Work records do not create independent native directories or sandboxes within that conversation.

Codex provides native Subagents. Agents use MCP for Work commands. Ordinary input resumes the retained native conversation. The selected Assistant can use the fresh-context lifecycle described above. An old parent identifier cannot grant authority to send input to another persistent Agent or read its private history.

Work Results and command receipts are separate from the conversation's latest reply. Restored pending evidence remains awaiting the owner assessment. A requirement change rejects old completion; a pause stays effective after restart. Native continuation and exact terminal readback remain native-owned, with V1 native wait and qualified V2 idle wake limits in the [acceptance record](../testing/upstream-acceptance-boundaries.md).

### Find an Agent by assignment

In the expanded sidebar, look below the conversation title for the current assignment. In Command-K, search by title, assignment or project. Matches of different types appear in separate groups. A link to an archived conversation previews only the matching ID. **Open read-only** keeps the chat archived. **Unarchive and open** restores it before opening it. If the linked chat is unavailable, other chats stay closed. Combine a status with a topic to narrow the list. A match that depends on status includes it in the preview. Open the **Agents** Dock (Command-J) to inspect a participant. Press Command-B to open **Overview**. Select a waiting task to check its prerequisites and latest available reply.

To ask about part of a reply, select the words and choose **Quote**. The selected passage goes into the current draft and you can type the follow-up below it. No message is sent yet. For a complete answer, select its question in **Chat outline** and use **Quote reply** when available. To come back later, [save the reply](work-review-and-reuse.md#keep-a-response). To start a separate conversation, use [Ask in side chat](#ask-about-a-passage-in-a-side-chat).

For local assignments, Decodex uses the latest confirmed delivery to the current conversation. It skips unconfirmed sends. A later ordinary user prompt clears the earlier assignment from the preview. Peer requests require a matching delivery and current instruction. Native Subagents can show their first native input. A Codex thread preview can therefore differ from the most recent local task.

The list shows up to 120 characters of task text. Decodex omits recognized credentials and can omit the preview to keep the full conversation list within its size limit. Treat ordinary task wording as visible before the chat opens.

## Drafts and uncertain outcomes

A saved draft belongs to its profile, project and conversation. Its contents include the editable text, attachments, references and explicit setup choices. A confirmed continuation of the same Assistant can retain the editor on the next native thread. An unrelated thread cannot inherit the draft.

If the client cannot save the draft before sending, it reports **Message not sent** in that chat and keeps the draft. If another window changed the saved drafts, copy your draft before restarting Decodex. For a storage error, also check the available disk space.

While the client waits for acceptance, the message appears in the conversation. A second submission from the same editor is blocked. A message can wait behind a history operation. The client allows the service to finish its acceptance check before it reports an uncertain outcome. The accepted receipt clears only the matching input. If you have already moved to another chat, its draft stays intact. After acceptance, the message stays visible through the transition from local history to the first native page. Keep the accepted message visible while the connected chat starts or runs. If history stalls when idle or disconnected, release the temporary preview after eight seconds so that recovery actions remain available. It does not send anything again.

If a first send needs attention after you leave, look for **New chat (draft)** in the original project or under **Chats**. For **Not sent**, check the message and choose **Resend** if available, or **Dismiss** to clear that failed message. The client shows **Queued** while the service holds the exact message for this conversation, including when an earlier turn is still active. For **Delivery unconfirmed**, use **Check status**. Sending the text again can create a duplicate.

### Recover a queued follow-up

If Codex pauses for review before it receives your follow-up, the timeline shows **Not sent** and the reason. The message stays visible when you reopen the conversation.

Choose **Review findings**. If you agree, choose **Acknowledge findings and continue**. This resumes only the paused task. When the conversation is idle, choose **Resend** under the follow-up if you still want to send it.

### Reconnect a saved send

A disconnected client keeps its last confirmed snapshot and unsent draft. Wait for the connection to recover. The connection retry wakes the existing reader. It does not resend the message.

An unknown delivery can outlive a connection. The client checks the saved operation when possible. A missing receipt does not establish rejection.

If creation stopped before a native thread was bound, **Try again** can release the original queued input. The service checks the same owner and message and rejects the action if any delivery was already claimed. A turn with an unknown outcome still needs a status check. Startup guidance can appear while the client waits for a macOS prompt.

## Read status

The sidebar can show **Unread** for a visible top-level conversation. Codex supplies the initial status in `thread/list` and sends `thread/readState/changed` for later changes. A pending decision, a running turn or a Work result takes precedence. A Work result has a separate local receipt. Decodex marks a completed reply as read when the focused conversation shows the latest answer at the end of the transcript. It checks the native revision before it writes. A newer result or an explicit unread mark must survive an older view. Background updates, search and archive previews do not acknowledge a reply.

To change the native status, open **Read status** and choose **Mark as read** or **Mark as unread**. The update applies to the revision you reviewed. If a new result arrived in the meantime, check the current status again.

## Native archive changes

Codex owns archive state. A confirmed archive removes every bound archived conversation, including the Assistant, from the active list and graph. The service keeps stored history and original relationships. Active descendants remain visible as independent roots in the active projection. See [archive synchronization](../architecture/chief-coordination.md#archive-synchronization).

The client waits for the initial service snapshot before restoring the draft set. An archived conversation cannot become the active editor through a stale history read.

When you archive the current chat or a refresh confirms its removal, Decodex cancels dictation and keeps the draft with its original work and thread. A failed read or a connection that is still starting does not switch the editor. Live separately checks whether its own conversation was removed or archived. A closed Side chat can return to its source. An unconfirmed delivery keeps its original target for reconciliation.

Archiving retires pending questions for the conversation. Retained editable drafts stay with their original thread. A later restore does not resubmit messages.

After Codex restores the original thread, a positive active-list observation restores its original relationships through the normal background refresh. An application restart is not required. Opening that conversation restores its saved editor under the original work and thread IDs. Native child tabs follow the same complete-list rule and retain their own editor when removed from the active view. Restoration does not replay discarded input or an uncertain command.

## Delete an archived conversation

Delete removes the selected native conversation and the earlier contexts of that chat. Other chats with the same Assistant keep their own history. The service confirms native absence before it purges local message copies, partial output and related conversation state. The desktop clears that conversation's saved drafts and cached history. A failed partial deletion remains visible in Archive for retry with the same native identities.

Keep the native confirmation window long enough for Codex to check references across active and archived histories. A timeout leaves the result uncertain. Read the current state before offering another delete. Local cleanup follows confirmed native deletion.

Deleting a personal chat preserves the [Assistant identity](../decisions/assistant-lifecycle.md), configuration and learned personal Memory. Independently owned Work and Results remain available. Archive itself preserves history; restoring an archive does not resend the input that archive cancelled.

## Branch from the conversation list

Open a managed conversation and use the message actions on the completed turn you want to keep. Check the source before choosing **Fork after turn**.

The fork gets a separate conversation. You can review its draft before sending. Browsing an unmanaged native thread does not grant edit access.

## Continue after a provider change

Changing the default provider applies to new conversations. Native Codex resumes and continues an existing conversation on its saved provider while that provider remains configured and native policy permits it. Ordinary branches and Side chats keep the saved source provider. Decodex uses this native admission result.

A structured provider mismatch or a missing provider can block input. Check the source and current provider names. Restore the saved provider to keep using that thread, or explicitly choose a fork to continue on the current provider.

Select **Fork** to review the destination and the latest completed source turn. Select **Cancel** to keep the original conversation or **Create fork** to open the branch without sending anything.

Wait for the exact source to load. Check an unfinished edit or fork before attempting another one. A change to the conversation or provider invalidates the previous review.

The new branch receives the reviewed history prefix and the ordinary composer draft through the existing branch flow. The next explicit send shares that inherited context with the chosen provider. Unsent source messages are not retried automatically. Ordinary branching and Side chats retain their source provider; changing providers is this separate explicit choice.

The [qualification record](../testing/upstream-acceptance-boundaries.md#provider-recovery-qualification) distinguishes the exact native tests from a user's experience. The [historical refusal rehearsal](../operations/commands-and-validation.md#rehearse-provider-recovery) uses an isolated desktop profile and requires an artifact that emits that refusal; the current saved-provider regressions have separate exact-CLI evidence.

## Filter existing lists by status

Choose **View** → **All tasks** and then **Search and filter tasks** to narrow visible outcomes. A task status describes the outcome. It does not describe whether a conversation is running.

Filtering leaves the underlying records and dispatch state unchanged.

## Edit or branch at an earlier input

If another application is writing to the original thread, **Fork** can prepare a separate conversation after its latest completed turn. The client requires the full source history and preserves the writer’s ownership.

Open the edit control beside the user message. Check the text, images, skills and references. To edit in place, check which replies the edit removes and select **Replace with draft**. You can still review the draft before sending. To keep the original conversation, select **More options…** and choose a branch.

| Choice | Native history | Draft |
| --- | --- | --- |
| **Fork before input** | Keep the history before the selected input | Review the copied input in a separate draft |
| **Fork after turn** | Include the selected completed turn | Copy the current composer draft, attachments and references into an empty destination |
| **Side chat** | Open a temporary native branch at the reviewed source boundary | Open its own composer without sending input. Closing the tab discards the Side chat. |
| **Replace with draft** | Revert the original before the selected input, removing it and all later turns | Keep the edited draft on the original thread |

A branch before the first input is an empty-prefix native fork, not an unrelated replacement conversation. Ordinary branches defer copied Goal continuation. A Side chat starts with an empty transcript and inherits the source context for inference. Its later turns stay in its own transcript. Opening any branch does not send input or start a model turn. Neither a fork nor a same-thread revert undoes workspace file changes.

The desktop saves the exact choice, destination and edited draft before dispatch. The service reserves the operation before one native write and records the returned fork ID. Ordinary forks validate the reviewed prefix. A temporary Side chat uses the verified fork identity on its current connection. If creation acceptance is unknown, retain the draft and read its receipt. The source keeps its normal history and has no branch-draft input fence.

For a before-input branch or same-thread edit, projection refresh and durable draft handback must finish before that destination can accept normal input. Images and skill references stay in the canonical input path. **Send edited message** remains a separate explicit action. While the message is queued, Decodex shows up to 2,000 characters and an ellipsis if it cuts the text. Codex receives the full structured input. Ordinary composer drafts remain independent. Resuming a saved confirmation retains its original choice rather than asking for a new destination.

## Archive or restore a saved Side chat

A saved attached Side chat keeps its original source, Project, role and provider. It has its own transcript and starts without a copy of the source Goal. In the source conversation's header, select the **Conversation settings** gear and open **Side chats**. Choose **Open** to continue a verified active Side chat. The list shows up to 100 recent saved Side chats and tells you when there are more. Use **Refresh** to check their current status.

Use **Side chats** or **Conversation settings** to archive an idle saved Side chat. Open **Archived** and select the matching conversation to restore it.

Archived Side chats can show **From** and the source name when available. Select the thread itself to restore or delete it. Two conversations can have the same name.

## Open Side chats in tabs

When the source is the only visible chat, the header shows its title. Open a Side chat to see tabs for both conversations. A top-level source tab reads **Main**, or **Assistant** for the personal Assistant. A delegated task identifies the recipient by name and by the agent number when available. If the task has no tab strip, its name stays in the conversation header. Use **New temporary side chat** in the header or press Option-Command-S to open a temporary Side chat from the current native context. Decodex opens it without a second confirmation or a message send.

Side chats use their native conversation titles when available. Otherwise they use numbered names such as **Side chat 1** and **Side chat 2**. Active Side chats use the same name on the tab and in the source's **Conversation settings**. Archiving a Side chat preserves its name in **Archived**. For each source, saved chats count in creation order, including archived chats. Temporary Side chats get numbers after the saved ones. Discarding a temporary Side chat leaves saved numbers unchanged.

Each Side chat starts with an empty visible history and the reviewed source prefix in its model context. Later source messages do not automatically enter an existing Side chat. Continue the Side chat with its own composer. Switching tabs restores each conversation's draft and reading position. The strip scrolls horizontally and reveals the selected tab; existing activity indicators and header controls remain available.

Use the header's **Side chats** menu to **Open** an active tab or **Reopen** a hidden saved tab. A temporary tab's close action is **Discard temporary Side chat**. It discards the chat and returns to its source if it was selected. A saved tab's close action is **Hide tab**. The saved Side chat stays available in the header menu.

## Reference another conversation

In a new or existing chat, open **+** and choose **Reference chat…**. Search by title or project. When titles match, check the [number from the Dock](../architecture/desktop-workspace.md) against the sidebar. Select the chat to add it to the draft. Keep typing, add a file or remove the reference before you send. The option appears only when an eligible source and recipient are available.

A manager can read the selected conversation after Codex confirms delivery of your message. A draft or a pending delivery gives no access. The reference covers that conversation only. It does not give the manager access to other tasks in the same team or to a replacement conversation.

### Search across a manager's Work

Ask the manager to find an earlier message, for example an invoice number. It can search its own Work, earlier versions of its own conversations, assigned conversations and delivered references. Another manager's team stays outside that scope. Archived conversations require a separate search.

For paginated history, Decodex first calls `thread/list` with the permitted thread IDs. It asks Codex for the first visible match in each of those conversations with `thread/searchOccurrences`. This avoids a scan of unrelated messages. The native streaming request has no filter for a list of thread IDs. A Work page lists up to 20 matching conversations, most recent first. If a new reply changes the order, the next page skips conversations already checked. Start a new search if the set of permitted conversations changes.

For older or mixed history, Decodex uses `thread/search/stream`. Codex searches the files, including compressed history, and supplies the final page, order and cursor. Decodex filters the results by Work access. An empty page can still have a continuation. Before returning a result, Decodex checks that the conversation still belongs to the same permitted Work. Reading a result does not resume the task or send a message.

`thread/search/partial` reports possible matches. A tool that accepts progress can receive one update after a match in scope. No provisional text, identities or counts enter the tool result. The first update can take time on a large history. If the caller stops the search, the turn ends or the stream reaches its 60-second limit, Decodex sends `thread/search/stream/cancel` with the original request ID on the same connection. Other searches continue. A cancellation acknowledgement only confirms receipt. The original response determines the outcome.

The [Codex protocol](https://github.com/openai/codex/blob/b78f3a1653d39a37b975a8a8c1a0b9e7a6ff1b4e/codex-rs/app-server-protocol/src/protocol/common.rs#L922-L950) defines these experimental methods. For the selected release and its main branch base, see the [package lock](../../codex-runtime.lock.json). Check the schema from the installed binary for the stream, partial notification and cancellation method after an upgrade. [Diagnostics](../operations/commands-and-validation.md#diagnostics-and-macos-packaging) checks a temporary sample separately.

## Finish or cancel an edit

Select **Close** to leave the editor. If the full input matches the original and no operation has started, the client removes the preview. This includes typing a change and then undoing it. If you changed the text or attachments, use **Resume edited draft** to return to your changes. Closing the editor does not send a message.

**Discard draft** removes the exact saved draft when no confirmation, native receipt, pending handback, fork or send exists. Once a native operation may have run, closing the editor retains its identity for recovery. It does not cancel a confirmed history mutation or make an unknown send safe to repeat.

An accepted edited-input send removes its matching draft without creating a recovered archive copy. A completed after-turn branch removes the finished source edit operation; a before-input branch keeps the canonical draft on its new destination until the user sends it. Explicit Fork is the way to preserve the original conversation while continuing elsewhere.

Look for **Review unfinished edit** or **Resume edited draft**. If the original action may have been accepted, use **Check edit status**, **Check fork status** or **Check delivery** before editing again.

## History and rendering

Native history supplies the transcript. If the initial timeline cannot load, Decodex tries saved native items, then a read-only summary of up to 100 recent turns. The summary shows available prompts and final replies. It omits intermediate activity. If all reads fail, history stays unavailable. Pending input and unfinished output can still show their delivery status.

A recovered **Task input** is an instruction from an Agent. For example, a request to check supplies for 30 people explains a reply that five containers are missing. Only a new, identified assignment at the start of a turn qualifies. Older instructions without the native marker and peer wake notifications can be absent. Reading the summary does not resend a request or change the Work.

Current native timeline readers preserve complete selected items through paging. Large approvals, long tool output, unfinished answers, native image references and public reasoning must not become fabricated complete text. Optional math, Mermaid, weather and rich previews keep source access and literal fallback. A historical opaque media reference does not prove the underlying media is currently available.

An active MCP tool can show a message such as **Scanning 12 of 30 partitions** beside its name. Decodex shows the latest message it receives for that call. Some servers send no updates. A message can be skipped or shortened. Wait for the tool result to confirm completion. The message disappears when the call ends or the connection closes. It does not enter saved history or wake the Agent.

### Export a conversation

Open the conversation and choose **File > Export Transcript…**. **Conversation actions** and **Conversation settings** also open the same panel. Choose **Save Markdown…** or **Copy Markdown**. A success message appears in the original chat after a confirmed write. Canceling the save dialog leaves the file unchanged.

For paginated history, Decodex reads the turn headers and one ordered stream of items across turns. This avoids a request for every turn. Codex defers image data. Decodex writes image placeholders and keeps command output. The service sends the Markdown in chunks bound to the source and export token. It then releases the temporary document.

If the complete read fails, the panel can offer a **loaded excerpt**. This includes only the loaded text from the selected native thread. It can omit earlier messages and shorten long entries. A separate label keeps an excerpt from being mistaken for the full conversation.

Codex determines which replies can appear. The same decision applies to exported replies, child replies, Work previews and evidence, question recovery and optional memory imports. A withheld reply cannot supply the text of a result. A reasoning item can contribute its public summary. See [Native answer display](../testing/upstream-acceptance-boundaries.md#native-answer-display).

### Find conversation text

To find a chat by its contents, press Command-K, type a phrase and select **Search chat messages**. Select a match to open the conversation at that message. Search covers visible saved chats, including chats in projects. For an archived chat, use **Archived**. See the [desktop search limits](../architecture/desktop-workspace.md).

Press Command-F in the conversation or open Find in its header. Enter text and use **Previous match** and **Next match**. The options include **Match case** and **Whole words**. Escape closes Find. Its input stays separate from the draft.

Find includes folded activities. Choose **Search earlier activity** for retained matches outside the current window. An unavailable page keeps its cursor for a retry.

### Read items near a known message

When a retained match has an exact native item, inspect its nearby messages. The context reader checks the anchor and scrolls to the match. It keeps a separate cursor in each direction.

Use **Show earlier context** or **Show later context** for adjacent records. A read failure offers **Retry**. Choose **Jump to this item** to find it in the full conversation, or **Return to conversation** to go back to where you were reading.

This read starts no inference and adds no history store, global search or cross-turn reconstruction. Shortened text and unavailable source data remain explicit. See [the presentation qualification](../testing/upstream-acceptance-boundaries.md#native-item-navigation-presentation-repair) for the executed fixtures and unmeasured installed-app limits.

### Find conversations for a registered resource

In the existing Resources panel, choose **Related conversations** for a resource. The service queries the native store with that resource's exact existing type and identity key. Use **All**, **Current** or **Archived** and **Next conversations** to read the native result pages.

**Open conversation** requires a matching local binding. If that binding is unavailable, **Copy thread ID** copies the native reference. An owner lookup does not adopt or restore a conversation.

Only registered native associations are searched. Earlier uploads, PDFs and matching filenames do not create new associations. The lookup adds no file scan, retrospective index, association write or deletion authority.

## Terminal model errors and item identity

A native `modelNotFound` result is terminal. Its provider message and typed classification remain available in live results, stored history and a cold read; Decodex does not turn it into a capacity retry. Capacity recovery requires its own exact failed-turn evidence. A changed model or later user request is a separate action.

A native `policyCapacityUnavailable` error remains distinct from overload and persists through cold history. Decodex does not schedule its overload recovery for this error. Native transport retries have their own bounded configuration and do not authorize a Decodex continuation.

Native history also keeps one nonempty item identity when a provider assistant message omits its ID. The source-access and cold-read probes inspect the existing result without another inference request. See [acceptance boundaries](../testing/upstream-acceptance-boundaries.md#terminal-errors-and-external-context) for the exact artifact and transport limits.

## Read state and exact item details

Open **Conversation settings > Read status** to mark the connected root conversation as read or unread. The service checks the source and revision before applying the change. Read a fresh state after a conflict.

Expanded tool and file details read the exact native history item through the current `thread/items/read` API. An unavailable read remains an error. This does not replace complete transcript export or add a bulk media loader.

For a generated image, open the activity details to see the path that the execution environment reported. That path can be on another machine. Decodex uses the image data from the call for the preview. **Image available in chat only** means Codex returned the image without a saved file reference.

Codex owns image delivery. To keep a generated image in a project, ask for that file directly. Specify its destination and whether an existing file can be replaced. Check the reported path in the result.

For a file move, approval and activity details show **Move destination** once. If Codex also puts the same destination at the end of the diff, Decodex omits that final line from the detail view. It keeps the full diff when the destinations differ or the item has no separate destination. The original history item stays unchanged.

## Automatic conversation titles

Titles are automatic and require no extra action. If an ordinary chat still has a placeholder name, the active directory can show the first line of its native preview. This helps identify the topic without waiting for a title. It does not rename the native thread or start another model call. After the first eligible completed user exchange, the service summarizes the goal in a short title in the user's language. A generated title has at most 36 characters. The title request asks for the subject and omits temporary states such as pending review. This keeps the name useful when the user confirms a version. The sidebar, conversation browser and Side chat tabs read the same native topic. Agent identity and Work titles do not change.

When you replace a message and send it, the next successful reply triggers a fresh automatic title from the remaining conversation. This prevents a removed date or name from guiding the new title. A manual title stays in place.

For ordinary follow-ups, the service reviews the recent focus against the current title after seven more completed user exchanges. Details, progress updates and brief tangents keep that title. A sustained change of focus can replace it. Opening saved history and snapshot refresh do not start inference. Existing conversations wait for an eligible completion; this is not a bulk history rename.

The service uses the current account and provider. It selects GPT-5.6-Luna at low effort only if that choice appears in the live OpenAI catalog; otherwise it uses the source model. The bounded prompt contains recent public user and final assistant messages, excluding native tool and reasoning frames. It runs through the isolated ephemeral structured adapter shared with Recap. Native connection-owned routes keep temporary events private, then interrupt or detach the exact temporary turn as required. Private inference does not invalidate foreground questions or reviews. Source history, draft and normal input remain separate.

The native name is authoritative. The service checks the originating source, current settings and native name before publishing through `thread/name/set`, then reads it back. An observed manual rename cancels automatic replacement. Name revisions have a separate guard, so an automatic title update preserves an existing Recap and task settings. An unavailable source, failed inference, malformed result or failed readback keeps the previous title. The next eligible completion can retry. A successful review advances the durable checkpoint even when the title stays the same.

Title observations use the existing resolved inbox journal. They do not wake an Agent or enter transcript pages. Current bindings and their title map share the atomic work snapshot. No new title table, timer, preference or startup migration is required.

The implementation reference is the official [TUI title owner at the original reviewed source 67f0994b](https://github.com/openai/codex/blob/67f0994b532b8740f14b5b738af7b7b2a915b1d6/codex-rs/tui/src/app/thread_title.rs) and its isolated structured-request helper. That source supplies initial title generation; the seven-exchange topic review is Decodex policy. Schemas generated from the selected binary verify the native primitives. This does not imply a dedicated server title-generation API or use `thread/sample` for titles. See [qualification boundaries](../testing/upstream-acceptance-boundaries.md#automatic-conversation-title-qualification).

## Recap and questions

Manual recap is available. Automatic recap is a separate preference and defaults off; it is unrelated to scheduled upstream maintenance. Recap generation uses the native task and exact publication identity. A foreground result does not qualify a long background eligibility timer.

Each automatic title and task recap uses a fresh [temporary Codex thread](../../packages/decodex-codex/src/app_server_client/temporary_structured.rs). Decodex supplies the instructions, conversation excerpts and output format. The model receives no tools or execution environment. It does not inherit instructions from project or home `AGENTS.md` files or configured prompt files. Managed hooks still apply. Ordinary conversations keep their own instructions.

Recaps use read-only access, even when the source conversation is closed. Titles preserve a named custom permission profile and use read-only access for built-in profiles. Before sending excerpts, Decodex checks the permissions and temporary status and requires `isolatedDynamicTools: true` in the native response. If Codex rejects the request or cannot confirm isolation, Decodex keeps the existing title or reports that it could not generate the recap. It does not retry with less restrictive settings.

For one asynchronous question, select an option to send it immediately. You can also type an answer or select **Skip**.

If Codex asks several questions in one request, the composer shows one at a time. Select an option or type an answer and press **Enter** to go to the next question. Use the arrows to check earlier answers and change them. Each question keeps its own draft. On the last question, check your selection and use **Send answers**. The composer returns to any question that still needs an answer or an explicit skip. If you skip every question, the request closes without a message. Your regular draft returns when the request closes. A question from another task can then appear with **Answer**.

Decodex sends one [ordered reply](../../packages/decodex-protocol/src/agent_questions.rs) for the request. It omits skipped questions and keeps separate requests apart. Each entry includes the question, its original ID and the answer. If all IDs exceed 512 bytes, the reply uses plain text. In a mixed group, an oversized ID is empty. The separate nonblocking timeout policy can produce an empty answer after its grace period and countdown.

In the conversation and archive preview, each question appears above its answer. The client groups only complete public reply data. A quotation in an ordinary message stays as written.

Only your answer can mention a skill or plugin. If the question asks “Use `$prompt`?” and you answer “No”, the quoted name does not select that skill. You can still request another skill by name in your answer.

For questions in another conversation, use [Needs you](../architecture/desktop-workspace.md#decisions-and-deliveries). Clearing a reminder preserves the question. A successful turn can end while a question still needs your reply. The question stays in its chat until you answer, skip or send a different request there. A failed or interrupted turn retires its questions. Closing or archiving the conversation also removes its open actions. Wait while the service recovers incomplete question history.

For parent escalation and exact event receipts, use [Agent coordination](../architecture/chief-coordination.md#native-contributions-and-independent-collaboration).

## Ask about a passage in a Side chat

Select response text and choose **Ask in side chat**, or use the question icon beside a completed response. The icon appears on hover or keyboard focus. Both actions open a temporary Side chat through the same path as **+**.

The new Side chat opens with the selected text or clicked response quoted in its normal message draft. Add a question and send it. Creation does not send the quote. Follow-up questions use the same composer and retain the Side chat's earlier replies. The source conversation keeps its own draft and history.

Ordinary forks and Side chats keep the source provider and pass its current native model, reasoning effort and service tier when reported. This uses the conversation settings rather than its older creation defaults. A fork that explicitly recovers onto another provider uses that target provider's defaults.

A long quote uses a marked, Unicode-safe excerpt within the normal composer limit, with space left for the question. Selection callbacks reject a replaced source. The model inherits the prepared conversation prefix; selecting an earlier passage does not rewind that context to the passage's turn. Later source messages do not automatically enter the Side chat.

The former manual **Ask separately** popover and composer entry are removed. Native `thread/sample` remains available for next-message suggestions below. It obtains one response without running tools, creating a persistent Side chat or adding input to the source.

## Next-message suggestions

**Settings > Agents > Next-message suggestions** is on by default. After a new answer in the selected, idle root conversation, Decodex can ask Codex for one suggestion. This uses quota. Opening a saved chat only checks for a matching native result. A restored draft hides the suggestion until the field is empty. Clearing a draft cannot start a new request. A restart can clear suggestions without changing the answer.

Press **Tab** in the empty composer or select **Use suggestion** to insert a suggested follow-up into the draft. **Refresh suggestion** requests another. If the answer asks you to choose between two alternatives, the client can highlight a unique question and offer two editable replies instead. Select a reply to put it in the draft. You still choose when to send. A selection does not approve a command. The saved response and its copy text stay unchanged. If the usage footer moves under the pointer after a selection, details stay closed until the pointer moves. A deliberate click or keyboard focus still works.

A failed turn, unanswered question or unconfirmed input cannot provide a fresh completed answer. A suggestion cannot replace an edited draft. Attachments, references and voice capture keep it hidden. A reply with a Work action already offers the next step. Decodex skips the extra sample on that reply because the model cannot tell whether the user has taken a local action. While the chat waits for a [Grok result](../architecture/conversation-presentation.md#progressive-disclosure), the composer accepts new messages without suggesting that you ask for the result again.

Match the quoted question once in the visible text of the latest complete answer. Accept a paragraph, heading or list item. Exclude code blocks, block quotes, incomplete previews, empty buttons and duplicate replies. Changing the source discards the local suggestion. A late or ambiguous result must not alter the current draft. Do not replay an uncertain request or fall back to a tool-enabled prediction fork.

The [retained checks](../../automations/upstream/retained-contracts.json) cover the native request and the draft controls. The [earlier desktop checks](https://github.com/acg-box/decodex/blob/a623cb0abfdad0df2157d37588f098d3194535eb/automations/upstream/qualification.json#decodex_validation) include a museum sign in Chinese and a list with a bilingual choice. A model can omit a suggestion. See [external MCP sign-in](../integrations/tools-plugins-and-apps.md#external-mcp-sign-in-on-macos) for the limits of connection isolation.

## Explicit prediction capability

The adapter can create one ephemeral prediction fork of a loaded parent, with the native model, provider, environment, context, tools and permissions inherited. Its bounded structured run has a 30-second deadline and exact-thread cleanup; cancellation before inference makes no model request. It does not send to the parent, modify a draft or schedule background predictions. Callers must authorize inherited tool use. The suggestion UI above uses native sampling instead of this tool-enabled fork. This fork must not replace the tool-free recap path.

## Evidence and extension boundary

Verify restart, concurrent edits, failed-message retry and uncertain-message status against the actual app artifact; a historical receipt does not qualify the current installed build. Start code investigation with `agent/prompt_edit.rs`, `agent_prompt_edit.rs`, the draft owners and their focused tests. See [acceptance boundaries](../testing/upstream-acceptance-boundaries.md) and [Agent coordination](../architecture/chief-coordination.md).
