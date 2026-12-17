---
type: Architecture
title: Conversation presentation and motion
description: Bounded chat layout, grouped voice history, incremental loading, and adaptive streamed text in the native desktop.
tags: [desktop, conversation, motion]
sources:
  - id: openwiki-source-2fc387fccf8dd1285437f49e
    resource: repo://apps/decodex-gpui/src/agent_activity.rs
  - id: openwiki-source-bf03f317e64cfefd11f6ea83
    resource: repo://apps/decodex-gpui/src/agent_attached_branches.rs
  - id: openwiki-source-95471b6c494ee666fcc3f03a
    resource: repo://apps/decodex-gpui/src/agent_collaboration_context.rs
  - id: openwiki-source-ffd63d0b4dd014a8aaa9145f
    resource: repo://apps/decodex-gpui/src/agent_composer_toolbar.rs
  - id: openwiki-source-48758ba7d154c82885281d2c
    resource: repo://apps/decodex-gpui/src/agent_composer.rs
  - id: openwiki-source-0a61b25348131fe1bb6e1d12
    resource: repo://apps/decodex-gpui/src/agent_context_settings_wire_tests.rs
  - id: openwiki-source-c76550e85b25876b339f9255
    resource: repo://apps/decodex-gpui/src/agent_context_settings.rs
  - id: openwiki-source-a65c3fa1ed74697b3bd42810
    resource: repo://apps/decodex-gpui/src/agent_conversation_metric.rs
  - id: openwiki-source-d56ea7499f2ed784b1b6c970
    resource: repo://apps/decodex-gpui/src/agent_conversation_tab_tests.rs
  - id: openwiki-source-1bf529ea3f1649ac9a28334a
    resource: repo://apps/decodex-gpui/src/agent_conversation_tabs.rs
  - id: openwiki-source-9e6b2fcb5c2b3d17fcfda57b
    resource: repo://apps/decodex-gpui/src/agent_drafts.rs
  - id: openwiki-source-1ee22a183019eba898707d3c
    resource: repo://apps/decodex-gpui/src/agent_history_preview_tests.rs
  - id: openwiki-source-85ab533d66ee904d83d8a21a
    resource: repo://apps/decodex-gpui/src/agent_item_context_tests.rs
  - id: openwiki-source-7aecb0d94903aac848b2cdfd
    resource: repo://apps/decodex-gpui/src/agent_item_context.rs
  - id: openwiki-source-0afccc244c69eb8da96d1fa9
    resource: repo://apps/decodex-gpui/src/agent_link_preview.rs
  - id: openwiki-source-77ad5024b567271a0f618fd7
    resource: repo://apps/decodex-gpui/src/agent_list_branch.rs
  - id: openwiki-source-d010bdbb1b3aa74e508f8e66
    resource: repo://apps/decodex-gpui/src/agent_local_files.rs
  - id: openwiki-source-9cda3120e5cf6c9c303ec1d9
    resource: repo://apps/decodex-gpui/src/agent_markdown_selection_tests.rs
  - id: openwiki-source-2ee1164d01a09b38a208f1ac
    resource: repo://apps/decodex-gpui/src/agent_markdown.rs
  - id: openwiki-source-711411d5917ac189d9d28e37
    resource: repo://apps/decodex-gpui/src/agent_math_tests.rs
  - id: openwiki-source-d69026af05a9b3138e4656f4
    resource: repo://apps/decodex-gpui/src/agent_math.rs
  - id: openwiki-source-c8bd7105020177d668f6f845
    resource: repo://apps/decodex-gpui/src/agent_math/render.rs
  - id: openwiki-source-3cb0fdba7d0304893cb4f3a3
    resource: repo://apps/decodex-gpui/src/agent_math/render/structured.rs
  - id: openwiki-source-bbf48964e1bd60f04ecb7f62
    resource: repo://apps/decodex-gpui/src/agent_mermaid_tests.rs
  - id: openwiki-source-4dfe438694434f1f2e34b2f9
    resource: repo://apps/decodex-gpui/src/agent_mermaid_view.rs
  - id: openwiki-source-b223bcac929a26e81aa4ef37
    resource: repo://apps/decodex-gpui/src/agent_mermaid.rs
  - id: openwiki-source-cdf91143ee7350a723ed596e
    resource: repo://apps/decodex-gpui/src/agent_mermaid/tests.rs
  - id: openwiki-source-ae2ce5cda718ede63f50be9b
    resource: repo://apps/decodex-gpui/src/agent_native_composer.rs
  - id: openwiki-source-541c96314da57ad5afa1835e
    resource: repo://apps/decodex-gpui/src/agent_navigation_sidebar.rs
  - id: openwiki-source-6a1c55b61be8ac251a493046
    resource: repo://apps/decodex-gpui/src/agent_portfolio.rs
  - id: openwiki-source-0eea3c2bab20e4a9d8e3d80a
    resource: repo://apps/decodex-gpui/src/agent_prompt_confirm_wire_tests.rs
  - id: openwiki-source-b2084dffd07b4229957a0f94
    resource: repo://apps/decodex-gpui/src/agent_prompt_edit.rs
  - id: openwiki-source-56b561d7e6dd906d218aa9d1
    resource: repo://apps/decodex-gpui/src/agent_read_state.rs
  - id: openwiki-source-e87ab63c414adb87dcf84dc2
    resource: repo://apps/decodex-gpui/src/agent_report_reader.rs
  - id: openwiki-source-15d320ea458ddf705d950ba9
    resource: repo://apps/decodex-gpui/src/agent_response_metrics.rs
  - id: openwiki-source-9db9edbd5ce47e3b722c8750
    resource: repo://apps/decodex-gpui/src/agent_sample_request.rs
  - id: openwiki-source-296a92a9cefecb19f0fc1f95
    resource: repo://apps/decodex-gpui/src/agent_sample_tests.rs
  - id: openwiki-source-912dbe8f46e7ec6026887bbe
    resource: repo://apps/decodex-gpui/src/agent_sample.rs
  - id: openwiki-source-77f7f96f348908c8779b5df6
    resource: repo://apps/decodex-gpui/src/agent_selectable_text.rs
  - id: openwiki-source-ff9ae5d5274ad341f8658d86
    resource: repo://apps/decodex-gpui/src/agent_side_chat_question_tests.rs
  - id: openwiki-source-012d0a3289dff03dd84a5971
    resource: repo://apps/decodex-gpui/src/agent_side_chat_question.rs
  - id: openwiki-source-5da2f5dd568514f1f464d177
    resource: repo://apps/decodex-gpui/src/agent_surface.rs
  - id: openwiki-source-92ca1d78f1b4ce0789118f6f
    resource: repo://apps/decodex-gpui/src/agent_task_references.rs
  - id: openwiki-source-04e81f339ea9d70e791f5b0e
    resource: repo://apps/decodex-gpui/src/agent_text_link_hover_tests.rs
  - id: openwiki-source-afe7c47e476800002dba8df3
    resource: repo://apps/decodex-gpui/src/agent_text_links.rs
  - id: openwiki-source-4247deee56f626d37a52d5b0
    resource: repo://apps/decodex-gpui/src/agent_text_reveal.rs
  - id: openwiki-source-15ee466228bdb01892c9678b
    resource: repo://apps/decodex-gpui/src/agent_text_selection.rs
  - id: openwiki-source-4afdbd3a615f5f042edb83aa
    resource: repo://apps/decodex-gpui/src/agent_timeline_completion.rs
  - id: openwiki-source-2fb9e466c6aafdf4f4950bc1
    resource: repo://apps/decodex-gpui/src/agent_timeline_find.rs
  - id: openwiki-source-b76859cf2790cc53340f082d
    resource: repo://apps/decodex-gpui/src/agent_timeline_groups.rs
  - id: openwiki-source-d57edbe5de23ebee985fc88b
    resource: repo://apps/decodex-gpui/src/agent_timeline_inputs.rs
  - id: openwiki-source-73d67d21d29d49e7272436e0
    resource: repo://apps/decodex-gpui/src/agent_timeline_render.rs
  - id: openwiki-source-2da3727221b66d60f1a2e9ef
    resource: repo://apps/decodex-gpui/src/agent_timeline_scroll.rs
  - id: openwiki-source-691432bb61082c358b6f9c24
    resource: repo://apps/decodex-gpui/src/agent_timeline.rs
  - id: openwiki-source-40c9c6a55485557343853517
    resource: repo://apps/decodex-gpui/src/agent_usage_estimates.rs
  - id: openwiki-source-32bb36aae256aa57e6e82bd0
    resource: repo://apps/decodex-gpui/src/agent_voice.rs
  - id: openwiki-source-e269da8230b6d51390181459
    resource: repo://apps/decodex-gpui/src/agent_workspace_size.rs
  - id: openwiki-source-5d032c6be684964aa2c401fa
    resource: repo://apps/decodex-gpui/src/agent_workspace.rs
  - id: openwiki-source-b46da522b014c2fee5a538ad
    resource: repo://apps/decodex-gpui/src/composer_hint.rs
  - id: openwiki-source-7a7e7b3407a8222085c2d27e
    resource: repo://apps/decodex-gpui/src/composer_input.rs
  - id: openwiki-source-7b89f5bc6ecd604ca4e97dc2
    resource: repo://apps/decodex-gpui/src/composer_text.rs
  - id: openwiki-source-303e0ddb3b6a519e014a6fd2
    resource: repo://apps/decodex-gpui/src/conversation_divider.rs
  - id: openwiki-source-5e57622ca983ceeaf75882cb
    resource: repo://apps/decodex-gpui/src/local_file_viewer.rs
  - id: openwiki-source-e35edd5b1333ca6cac9d3365
    resource: repo://apps/decodex-gpui/src/menubar_panel.rs
  - id: openwiki-source-99960c1a88801328af37da19
    resource: repo://apps/decodex-gpui/src/native_material_inline.rs
  - id: openwiki-source-fca3688e96d92c09b7ba015f
    resource: repo://apps/decodex-gpui/src/native_material_panel.rs
  - id: openwiki-source-9d711254570d577c97c88bbf
    resource: repo://apps/decodex-gpui/src/quota_meter.rs
  - id: openwiki-source-1291f5243fa6c9cb52149bda
    resource: repo://apps/decodex-gpui/src/shell.rs
  - id: openwiki-source-2f256c95c226c1326d164ad3
    resource: repo://apps/decodex-gpui/src/ui_feedback.rs
  - id: openwiki-source-592957b8edd8a689f738c189
    resource: repo://apps/decodex-gpui/src/ui_frame.rs
  - id: openwiki-source-adab7a75320a305721fdd6d2
    resource: repo://apps/decodex-gpui/src/ui_hover_intent.rs
  - id: openwiki-source-39b5e0e9a125062f8acc2126
    resource: repo://apps/decodex-gpui/src/ui_layout.rs
  - id: openwiki-source-246a7882a46c2cac4571760d
    resource: repo://apps/decodex-gpui/src/ui_loading.rs
  - id: openwiki-source-afbf2d30c0979a844373d8e5
    resource: repo://apps/decodex-gpui/src/ui_motion.rs
  - id: openwiki-source-79f9e926ceb3e6b2643c73a5
    resource: repo://apps/decodex-gpui/src/ui_native_popover.rs
  - id: openwiki-source-6d7ff71d731da7268890d765
    resource: repo://apps/decodex-gpui/src/ui_performance.rs
  - id: openwiki-source-23959670579000a30234423d
    resource: repo://apps/decodex-gpui/src/ui_text_reveal.rs
  - id: openwiki-source-570564020f98df7a4d6d0b61
    resource: repo://apps/decodex-gpui/src/ui_theme.rs
  - id: openwiki-source-c3fab9156f998a4c38613276
    resource: repo://apps/decodex-gpui/src/ui_time.rs
  - id: openwiki-source-b17dbfde5c614f0bffe7770a
    resource: repo://apps/decodex-gpui/src/ui_tooltip.rs
  - id: openwiki-source-8cb8ccb33352e11a3da74500
    resource: repo://apps/decodex-gpui/src/ui_work_metrics.rs
  - id: openwiki-source-343d35c489d39a7a672412a2
    resource: repo://apps/decodex-gpui/src/ui_working.rs
  - id: openwiki-source-d6e2f0d0037f3d6ddcd4f6ac
    resource: repo://apps/decodex-gpui/src/voice_conversation_groups.rs
  - id: openwiki-source-5a4dfc4ce84de6c05c56d3fb
    resource: repo://apps/decodex-gpui/src/voice_history_block.rs
  - id: openwiki-source-651d1fb6c9e49916a916ab51
    resource: repo://Cargo.toml
  - id: openwiki-source-2b08587e9b26e203156110c8
    resource: repo://crates/decodex-codex/src/app_server_client/context_preferences.rs
  - id: openwiki-source-de4d0cc1dfd69783c61c375f
    resource: repo://crates/decodex-codex/src/app_server_client/observed_timing.rs
  - id: openwiki-source-38991dd5f5687970bfc48ba1
    resource: repo://crates/decodex-codex/src/app_server_client/sample.rs
  - id: openwiki-source-787f8ad27b8519fbed2bd039
    resource: repo://crates/decodex-codex/src/app_server_client/thread_fork.rs
  - id: openwiki-source-e61069983d1f80f086a73408
    resource: repo://crates/decodex-codex/src/app_server_client/timeline.rs
  - id: openwiki-source-cdfaf323630b2c19233cce54
    resource: repo://crates/decodex-protocol/src/agent_deliveries.rs
  - id: openwiki-source-eccf08613126ff810078b520
    resource: repo://crates/decodex-protocol/src/agent.rs
  - id: openwiki-source-c01ab8da738707861c64c143
    resource: repo://crates/decodex-protocol/src/desktop_message_delivery.rs
  - id: openwiki-source-f4a9f4bcee102e076f5c5398
    resource: repo://crates/decodex-runtime/src/agent_api_pricing.rs
  - id: openwiki-source-beb7bbfa35b3158fddebcabc
    resource: repo://crates/decodex-runtime/src/agent_api_pricing/estimate.rs
  - id: openwiki-source-c75093d19a3bc72db5836102
    resource: repo://crates/decodex-runtime/src/agent_host.rs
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
  - id: openwiki-source-4a97944ff4c701a054e27291
    resource: repo://crates/decodex-runtime/src/agent/activity.rs
  - id: openwiki-source-a11095ee2d127564345b4574
    resource: repo://crates/decodex-runtime/src/agent/conversation_drafts.rs
  - id: openwiki-source-deaf00afb3b01f66706578c1
    resource: repo://crates/decodex-runtime/src/agent/reasoning.rs
  - id: openwiki-source-283a40a004fda23504fad7e1
    resource: repo://crates/decodex-runtime/src/agent/result_messages.rs
  - id: openwiki-source-0bdc548eba96b09c39e22383
    resource: repo://crates/decodex-runtime/src/agent/tests/result_integrity.rs
  - id: openwiki-source-64d7588c1af50398568a792e
    resource: repo://crates/decodex-runtime/src/agent/timeline.rs
  - id: openwiki-source-6b78c4fcf18e4d7a81d69679
    resource: repo://crates/decodex-runtime/src/agent/timeline/attachments.rs
  - id: openwiki-source-cb57a61e719abcde2e5a7754
    resource: repo://crates/decodex-runtime/src/agent/timeline/media_tests.rs
  - id: openwiki-source-8d3e8e016f038e821f68dd0c
    resource: repo://crates/decodex-runtime/src/agent/timeline/media.rs
  - id: openwiki-source-74145d84eb83d80ec3062595
    resource: repo://crates/decodex-runtime/src/agent/timeline/metrics.rs
  - id: openwiki-source-fa6695c69a9206b199c05f9e
    resource: repo://crates/decodex-runtime/src/agent/timeline/saved.rs
  - id: openwiki-source-6562720c98c2ba4130b0d2af
    resource: repo://crates/decodex-runtime/src/application_deliveries.rs
  - id: openwiki-source-82bb214209944301d2efacfb
    resource: repo://database/src/agent_titles.rs
  - id: openwiki-source-f580db3132c852bedbf0155b
    resource: repo://database/src/agent_voice_presentation.rs
  - id: openwiki-source-6197a876b2effbe992b1e2ec
    resource: repo://database/src/agent.rs
  - id: openwiki-source-c9f290c212ee80724ccf643a
    resource: repo://database/src/agent/drafts.rs
generated: { by: "codex", at: "2026-12-17T04:37:25.875Z" }
verified:
  - by: openwiki/0.9.0
    at: 2026-12-17T04:37:25.875Z
---


# Conversation presentation and motion

The transcript is the primary reading surface. Intermediate work, response statistics and controls support it without replacing the final answer. The UI derives these views from recorded events; collapsing a group does not delete its evidence.

## Native answer display

The runtime applies the native answer display decision through one text projection. An absent moderation record, legacy output explicitly marked unmoderated, or a version 1 `show` decision retains the answer text. A restricted or unsupported decision produces empty text. Timeline history, Recap input and retained completion evidence use this projection.

A completed native message can replace text already received through streaming with empty text. Streaming deltas can arrive before the final native decision. Codex owns that decision; Decodex applies it to the existing message views. The implementation is in `agent_message_history::assistant_text`, `agent::observe_live_text` and `agent::result_messages`. See the [acceptance boundaries](../testing/upstream-acceptance-boundaries.md) for the regression and native fixture scope.

## Progressive disclosure

`agent_timeline_groups` folds process items after a completed turn has a nonempty final answer. An explicit final phase or a legacy absent phase is accepted. Reasoning, plans, commentary and tool activity remain available through the steps disclosure. Failed and interrupted turns can also fold their process records while retaining their final message and terminal status. Attachments and interactive items remain outside the group.

The runtime groups public reasoning summary parts by native thread, turn and item. Native completion replaces the partial summary with the completed parts.

The step count is the number of retained process records in that disclosure, including deduplicated observed activities. The last displayed final answer is outside this count. If a worker resumes without another user input, a superseded answer can become part of the process before the latest answer. The count describes visible process records; it is not a model-call count or a plan-progress total. A complete response with a loaded prompt and no process records has a known count of zero, without an empty process disclosure. An incomplete or unavailable response has an unknown count. Active work uses its exact owning prompt, including worker wakes and repeated input within a native turn.

Retain every completed native turn in its response ownership, even when that turn has no saved process item. Independently observed activity from that turn must contribute to the response before its count can be zero.

During execution, records stay in source order. Late command completions retain their original turn. Streaming text and its saved record use the same process gap, so native acknowledgement does not move a step. Completion waits for the visible answer to settle before it folds the process. Reopening the disclosure retains the recorded steps.

Known successful and failed commands use compact check and cross symbols with semantic theme colors. A missing exit result, including native exit code `-1`, uses a neutral operation icon and an unavailable-result tooltip. It does not imply success or failure.

Interleaved user input remains in source order. A native turn can contain several user messages, including steering input; grouping uses the native turn identity rather than assuming that each input starts another turn. The disclosure shows a count of earlier messages and lets the reader inspect the underlying process.

Ordinary replies and Live records share one compact response footer with Time, Input, Output and Spend. Hover or click opens the same deferred, window-anchored details overlay. Copy and Side chat controls remain separate actions in the shared footer. An em dash indicates a missing value. The details identify missing token receipts and show the available spending explanation. Recorded zero remains zero. Spend uses the common USD formatter, an approximation mark for estimates and a trailing plus sign for incomplete coverage.

The runtime adds ordinary reply spend to the exact completed native turn, using its recorded model, admitted speed and token receipts with the shared official API price catalog. Repeated cumulative counters are deduplicated, and cached input uses its applicable rate. Current model settings do not reprice an earlier turn. Read-side enrichment checks source ownership and keeps optional pricing below the existing wire bound. See [conversation cost estimates](../workflows/models-and-settings.md#conversation-cost-estimates) for rates and coverage limits.

A completed response has an **Ask in side chat** question action on hover or keyboard focus. Selected response text offers the same action. Each action opens a native Side chat and adds the referenced passage to its ordinary, unsent draft. The source keeps its own draft. Selection callbacks reject a replaced source. A long passage uses a marked excerpt within the normal composer limit. The user can add a question, send it, and continue the discussion in that Side chat. See [questions about a passage](../workflows/conversations-and-recovery.md#ask-about-a-passage-in-a-side-chat).

A collapsed command row shows the number of native-retained output lines when that count is available. Opening the output removes the count label. The count excludes command text and discarded output; it does not claim terminal wrapping or recovery of truncated bytes.

The composer shows conversation cost beside **Context**. Native dollars take priority. If native dollars are unavailable, the service can calculate an API-equivalent text-token estimate from recorded requests and official prices. An estimate uses `≈ $`; a trailing `+` marks incomplete coverage. Hover identifies the basis and price-check date. A missing estimate remains `$—`, not zero. The source-bound read refreshes after an idle conversation update without polling an unchanged idle conversation. See [usage estimates](../workflows/models-and-settings.md#conversation-cost-estimates) for price caching and coverage limits.

The composer and credit estimates use the same two-decimal dollar format. An amount between zero and one cent shows `< $0.01`. Zero shows `$0.00`. The composer's hover explanation retains the precise amount.

Use the [shared hover policy](design-language.md#hover-content-and-surfaces) for conversation controls. Icon-only actions keep their names and shortcuts. Unsent inputs keep the failure reason. Cost hints retain precise dollars and pricing inputs as short labelled lines. Visible model, reasoning, Mute, Unmute, End and Cancel labels do not need another hover explanation.

### Observed turn activity

The response details can show observed model output, context compaction, tool activity, automatic review and blocking user requests. The native transport records the start and end of these activities with a monotonic clock. It combines overlapping intervals within each category. Categories can overlap each other, so their values do not add up to the turn duration. Model output is the visible output or reasoning item lifetime; it is not the full inference time.

The service saves a completed observation with the exact Work, thread and turn identities. Timeline reads use those identities to retrieve it. A historical activity can also use a valid native item duration or an exact saved activity duration when available. Missing turn starts, unmatched boundaries, overflow and unavailable measurements stay **Unknown**. A measured zero stays zero. Full inference, runtime overhead and other unobserved time remain unknown; these partial observations are not a complete native critical path.

## Loading and retained content

A first conversation read reserves a centered reading surface. Its shape is deliberately neutral: history has not arrived, so the placeholder does not invent message bubbles or text lengths. Compact loading feedback uses a status role and respects reduced motion. Existing content can remain readable during refresh instead of repeatedly replacing the page with a loading state.

The shared work and loading components use the approved Decodex cloud mark. The welcome view uses the same mark for its entrance. Menu Bar uses the GPUI loading component. The existing loading delays and retained-content transitions still apply. Working text changes color without moving. Reduced motion keeps the mark and text static.

## Find in retained history

Use **Cmd-F** or the conversation header's search control. Find includes text inside folded activity and the retained live reply. It temporarily opens the current matching process, wait or voice group and leaves manual disclosure state unchanged. The current matched native text revision stays readable through live refresh and resize.

**Previous**, **Next** and Enter move between matching records. Escape closes Find. The query owns Enter while it is open, so repeated Enter does not send the message draft. A blue edge and a matching excerpt identify the current record. The count includes matched records from loaded activity and native message search. Find merges them by identity.

Use **Search earlier activity** to extend the loaded timeline. Use **More matches** to request the next page of native message results. Shortened output and unavailable full tool output are not completely searched. Summary-only history does not offer a complete-search claim. See [conversation recovery](../workflows/conversations-and-recovery.md) and `retained_desktop_feedback.find` in the [contract catalog](../../automations/upstream/retained-contracts.json).

## Locate a known native item

Choose **Show in conversation** in an existing tool detail to locate its exact native item. A loaded item scrolls into view and its process group opens temporarily without another history query. Ordinary messages have no nearby-history button.

For an unloaded item, the main transcript displays a bounded same-turn native history window through the existing item reader. **Earlier messages** and **Later messages** replace that window through native cursors. A fixed **Return to conversation** action stays below the conversation header and restores the earlier reading position. The composer draft stays intact. Failed page reads retain the current window.

Item pages have no canonical timeline ordinals. They remain separate from the cached ordinary page and use exact thread, turn and item identities for presentation anchors. Background history refresh does not replace an active location. Find and Latest return to the ordinary conversation. See [history navigation](../workflows/conversations-and-recovery.md#read-items-near-a-known-message).

## Side chat tabs

The conversation header contains the source conversation and its open Side chats. The source tab is **Assistant** for the personal Assistant and **Main** for other conversations. A Side chat tab uses its confirmed native conversation title, also used by the conversation browser. Until a topic is available, it uses **Side chat 1**, **Side chat 2** and so on. The sidebar uses the source conversation title, so Main does not repeat it. Each tab shows the existing activity state. The tab strip scrolls horizontally and brings the selected tab into view. The adjacent **+** action opens a temporary Side chat from the selected conversation. Creation needs no second confirmation and sends no message.

A Side chat uses the existing native attached fork. Its visible history starts empty, while its model context includes the reviewed source prefix. Later messages in the source do not automatically enter the Side chat. Each conversation keeps its own draft and history position through the existing workspace navigation.

Ordinary forks and Side chats pass the source conversation's current native model, reasoning effort and service tier when reported. This prevents creation defaults from replacing a model that the user changed. An explicit provider-recovery fork uses the target provider defaults. Native Codex still owns model admission and execution.

Only confirmed native attachments with matching source, target and runtime identities belong to the tab family. A local parent link is a lookup hint, not evidence of an attachment. The workspace owns this attachment cache independently of the prompt editor and clears it when the relevant source or runtime changes. Current-family Side chats do not also appear as duplicate sidebar rows.

Choose **Discard temporary Side chat** to close a temporary branch. For a saved Side chat, **Hide tab** preserves the conversation. Use **Side chats > Reopen** in the header to show it again.

## Automatic conversation topics

The service summarizes the first completed user exchange into a short title in the user's language. It checks the title after seven more completed user exchanges. A detail, progress update or brief tangent keeps the current title. A sustained change of focus can produce a new title. Generated titles have at most 36 characters.

The same topic serves the sidebar, conversation browser and Side chat tab. Agent names and Work titles keep their existing owners. Native manual renames take priority. A failed or cancelled title review keeps the previous title and does not block input. See [automatic titles](../workflows/conversations-and-recovery.md#automatic-conversation-titles) for native ownership and recovery.

## Conversation layout

Use the shared [interface geometry and motion](design-language.md) when you add a floating activity or change conversation spacing. The source tokens and components are the implementation authority.

The composer and ordinary transcript share an 880-point maximum width with 16-point side insets. Narrow windows use the available width. User messages remain narrower and right-aligned. The history rail and composer use the same animated inset so their content edges stay aligned when the rail opens or closes. Native child-agent conversations use the same width tokens.

The composer sits over the bottom of the conversation. Its measured height supplies bottom padding to the scroll content, so the final rows can move above the composer. The editor grows to six lines, then scrolls its text internally. The action row starts 3 points below the editor's final visible line box. The toolbar starts 8 points from the left. The primary button has 15-point right and bottom insets. Selection highlights follow the glyph positions on each wrapped row. In the conversation that owns the call, Live replaces the text editor slot with a compact waveform. Other conversations retain their own text editors. A background call bar identifies the owner and provides Return, Mute and End controls.

Attachment and task-reference chips align with the left text edge and use the shared 28-point height. The toolbar groups attachment, model and permissions controls on the left. Context and cost sit beside the microphone and send controls on the right. Related buttons use a 4-point gap on one row. The gap from Dictate to the primary action is 8 points. The usage readouts use an 8-point gap from each other and from the adjacent buttons. The toolbar measures the space that the conversation gives it. It hides Context and cost first and then replaces the model label with a button icon. Compact buttons retain targets of at least 24 points. If the targets cannot fit on one row, model, permissions and dictation wrap above the attachment and primary actions. The attachment and primary actions retain their respective bottom edges on opposite sides when both fit.

The next-message suggestion wraps across the full text width. The **Tab** and refresh buttons share a muted 16-point-high background, 6 points after the last word. A short divider separates the two 24-point-square click targets. When space is tight, a trailing part of the suggestion can wrap with the controls. Both controls stay outside the editable draft and disappear when the user types or the suggestion is unavailable. Clicking **Tab** or pressing the Tab key accepts the suggestion as an unsent, undoable draft. Clearing that draft restores the cached suggestion. A new turn or a change to the conversation source invalidates it.

The refresh button makes one native sampling request and asks for a different follow-up from the previous suggestion. The native sample keeps the source conversation's model and reasoning settings. It does not send a chat message. The previous suggestion stays visible while generation runs. Both controls are disabled during generation, and the refresh icon shows progress. A completed sample replaces the preview. If generation fails, the previous suggestion remains available for acceptance or another explicit retry.

The history rail highlights every measured exchange that intersects the reading viewport above the composer. Several short exchanges can therefore have highlighted marks at the same time. A long answer keeps its mark highlighted after its prompt has scrolled above the viewport. Scrolling and resizing update this visible range; a retained navigation target does not limit the highlight to one mark.

The **Jump to latest message** control uses the shared `MaterialSurface` and the **Overlay material** and **Overlay glass style** preferences. It is 28 points high and expands from a circle to a 56-point capsule while work is active. The shared opacity value applies to the native material and foreground together. It keeps the existing click, Enter, Space and wheel-scroll actions. The native surface hides when its fade completes, when the workspace is connecting or browsing, and when the user leaves the Agent destination. Do not add a fixed background color behind this control.

History hover previews keep a 320-point width. Questions occupy at most two lines and answers occupy at most three, both left-aligned in the same full-width text column. Input and replies use the same normal theme body color, font size, weight and line height. Both excerpts remain more prominent than metadata. A shared 0.5-point menu-separator hairline sits inside the existing 10-point gap between the excerpts. It uses the shared theme ink and adds no layout height. A missing reply has no divider. Navigation excerpts retain at most 180 characters, with an ellipsis when more text exists. The preview has no message-direction marks, message bubble or speaker headings. Short text and missing answers release unused space.

The metadata footer uses one caption-height row with five equal-width columns in this order: relative age, elapsed duration, process steps, input tokens and output tokens. Separate the final excerpt and this row by 8 points through `ui_theme::METRIC_GROUP_GAP`. Do not add a second divider. Center each symbol-value group within its column and keep every column present. Missing data shows **—**. The footprint value is the bare step count, including **0**; active work shows **…**. Unknown counts, running processes and terminal failures retain their explanations. Data length and availability must not change the column widths or move adjacent metrics. Model-call counts are absent from this preview. Token counters cover the exact turn, including its model calls. They are not the thread total or the final message's text length. Local records retain the recorded assistant turn usage; native records use the matching completed turn boundary. Billing remains outside this preview.

`agent_conversation_metric.rs` owns compact metric symbols and the symbol-value gap. `ui_time` owns relative ages and elapsed-duration formats. `ui_theme::metric_text` and `metric_ink` supply the shared caption typography and base ink for these metrics and sidebar times. Native response footers and Timeline previews render the same `Metric` elements. Duration keeps the response clock; input and output use fixed vector up/down symbols. Symbols do not change with the selected text font. Relative age uses a history clock, steps use the footprints symbol, and explicit response status uses a neutral circle plus its text. Symbols and values inherit the same ink. The shared base color is muted theme text at 85% opacity. An interactive response footer retains its existing hover behavior for the complete row. Unknown native response metrics remain distinct from recorded zero. Missing preview metrics keep their symbol and an em dash in the same column. Changes to a compact metric's symbol or format belong in this shared module.

The preview uses a footprint and a bare number to keep the row compact. The main process header and accessibility name keep the full **N steps** or **1 step** label. Ordinary recorded counts add no hint. Unknown counts, running processes and terminal failures retain their explanations. One shared column renderer distributes the complete row into five equal parts. The former independent Steps width reservation is removed, so zero, unknown and active states do not change neighboring allocations. The body uses the shared 12-point compact text and 18-point line height; metrics use the shared 10.5-point caption and 14-point line height with normal weight. A response retains the exact input index that owns it. `history_processes` projects this owner, the final index and count together, including known zero responses; previews use this projection instead of requiring the final native turn to match the input turn. Worker wakes therefore retain their original prompt, process count and latest reply, and late activity cannot move a count to a later prompt. Duration, usage and terminal status follow the response's last native endpoint, matching the ordinary response footer. The prompt retains its own age. The preview does not invent an aggregate duration or usage for several native turns.

The footer uses `ui_time` for the same relative age as navigation. Both use 10.5-point normal caption text, a 14-point line height, tabular digits and muted theme ink at 85% opacity. Conversation and Work durations use the same formatter: seconds omit an unnecessary `.0`, and durations of at least one day use days and remaining hours, such as `5d 3h`. A missing duration remains an em dash, while a recorded zero is `0s`. Do not repeat the complete date and time. Saved local inputs retain their creation time. Native inputs use the exact turn's reported start, with provider duration for that turn. Native step counts reuse the loaded response groups and their deduplicated observed activity. A plain, complete response shows zero; missing process data retains the unknown placeholder. Failed and interrupted status stays available through the process tooltip, while a matching active response shows the ellipsis. Ordinary completion adds no success symbol.

The preview uses `Popover::hover_preview` with the complete tick group as its anchor and a fixed 320-point width. It follows the shared [hover placement contract](design-language.md#hover-content-and-surfaces): keep an 8-point gap from the trigger, fit the available area and avoid covering the trigger. The first presentation uses the measured final size. Later height changes use the shared 200 ms interruptible `Tween`; a reversal starts from the current height. Keep the trigger anchor stable when the selected excerpt changes. Text retains its measured size and is clipped by the changing frame. Reduced motion resolves the target directly. Native and GPUI presentations share this placement and height policy.

The tick group and preview retain one `ui_motion::HoverIntent` owner. Entry uses the shared 80 ms delay. Leaving closes the preview immediately. Brief crossings cancel entry. Moving across adjacent marks updates the same preview without another delay or arrival animation. Hover does not move or resize the transcript. Clicking a mark still navigates immediately and cancels pending preview work. Focused rendering checks cover long English and Chinese text, identical question and answer text, short content, single-row metadata bounds, repeated direction changes, brief departures and dismissal.

The mixed-timeline reader accepts camelCase and snake_case fields on native turn-start and turn-completion rows. It maps turn ID, start time, completion time and duration to the retained boundary fields before it validates the page. Runtime projection converts known Unix seconds to microseconds and preserves missing timestamps. The saved-item path reads start time and duration from exact native turn headers without resuming the thread. The [acceptance boundaries](../testing/upstream-acceptance-boundaries.md) link to qualification for the current runtime pin.

Ordinary messages use a 24-point reading gap. A completed process header and its answer form one reading group, with a 6-point gap. The working indicator uses the 24-point footer row, with a 4-point gap above the row and 24 points below it. The composer contributes 8 points of the lower gap. When the status row closes, the normal message-to-composer gap remains.

Work and Debug activity islands share size tiers and a 240 ms transition. Their contents use a fixed inline canvas in workspace coordinates. A foreground mask sits beside the glass material instead of inside its resizing content holder. The material contour and foreground mask change together; the text is not resized with the contour. Values keep one identity and follow a defined position. Labels follow their corresponding values and fade in only when the full field fits without overlap. Transparent space outside the current contour does not capture mouse input.

## Empty editors and saved conversations

Opening a new Chat or Project conversation creates a local desktop draft for an independent Agent. An empty editor does not appear in the conversation list. The first submitted message saves the conversation and its input in one transaction. The transaction also records the Project for a Project conversation. The built-in Assistant identity remains available without an empty conversation row.

The first Live call from a local draft reserves the native ownership needed to accept speech. This recovery record is not published as conversation history until content arrives. Closure removes an unused reservation only after local checks and native history confirm that it is empty. A native turn retains the conversation and records the observed content without replaying input. Existing conversations, active work and received transcripts keep their ownership. Internal reservation and publication receipts do not appear as transcript messages.

## Voice history and pagination

Each complete Live call has one expandable record. Its disclosure reuses `conversation_divider`, including the native **N steps** leading chevron and short fading separator. The shared Section variant uses 12.5-point semibold primary text and a 24-point row; the Process variant retains its shared 11-point muted caption and 20-point row. The control changes text ink on hover; it has no filled hover row or waveform symbol. The transcript uses the ordinary right-aligned user bubbles and left-aligned assistant text. It has no extra card fill or side inset. Call occurrences remain distinct even when a session ID is reused. Task handoffs within an active call and an overlapping final transcript tail join that call's record. Internal handoff instructions do not become spoken messages. Ordinary typed messages stay outside the record. Saved local voice receipts with the same session ID stay together when task output or typed messages occur between them.

A folded call shows a source preview below its disclosure. It uses the first nonempty user utterance, or the first available speech when no user utterance exists. Markdown is converted to plain text, whitespace is normalized, and the preview retains at most 160 characters with an ellipsis when shortened. It preserves the spoken wording and language. A short acknowledgement such as **Mm-hmm.** stays as the acknowledgement. The preview is computed directly from the loaded transcript. History reads do not generate or persist a call summary, and legacy generated overview metadata is ignored. See [call previews](../integrations/subscription-voice.md#call-previews).

Opening a call replaces the preview with its complete loaded transcript. The shared 6-point process-content gap separates the divider from either the preview or the first transcript turn. Speaker turns retain the ordinary 24-point reading gap, and the final visible text uses the normal response footer gap. The preview is absent while the full transcript is open.

The call reuses the normal Time, Input, Output and Spend metrics, hover details and copy footer in both disclosure states. Its duration measures local authorization through closure. Spend is estimated from this elapsed interval at the published desktop Voice rate of $0.05 per minute, checked on November 14, 2026. The detail text identifies the elapsed-time basis and separate backend model work. Input and output retain their shared unknown-value presentation because the installed call projection has no independent token receipts. Task-turn usage, thread totals and transcript character counts do not fill those fields. **Copy voice transcript** copies the complete recorded speaker text in either disclosure state. When native Side chat creation is available, the same footer also offers **Ask in side chat** for the recorded transcript. It uses the ordinary source guard and stages a quoted, unsent draft. A four-turn interaction fixture checks copying while folded and retaining every displayed turn after expansion.

When a host exposes saved task items without native voice boundaries, closed local receipts provide one record per exact call session. This source replaces retired captions. An internal transcript-tail handoff is omitted only when the saved transcript already covers its spoken text. An uncovered tail stays readable. Native pages with a complete voice occurrence retain their canonical group. Earlier history retains the ordinary page limits described below.

Ended calls with no transcript are hidden from history and its navigation rail, including failed calls. Pending empty calls can retain a compact status. Ending local media also discards blank retained captions, even when history has not loaded. A completed call uses its closing boundary for both the disclosure identity and the outer history anchor. Loading earlier records therefore preserves an already-expanded call. See [Live voice persistence](../integrations/subscription-voice.md#live-voice) for removal of empty local call records.

The first native page requests up to 30 records. Earlier pages request up to 15 and can retry smaller sizes when a page is too dense. Records are not conversation rounds: grouping and hidden items affect how many rows appear. Automatic prefetch waits for anchor restoration. It can fill an underfilled viewport; once content fills the viewport, further prefetch requires upward-scroll intent.

Submitted input has message delivery state separate from the current editor. A positively unsent message offers **Resend**. An unconfirmed message offers a status read, not another send. Resending keeps the original operation and does not replace later text in the input bar. No saved-copy counter or profile-snapshot manager appears in the conversation.

An unsent input uses the normal right-aligned user bubble at the end of the transcript. Its full text wraps and scrolls with the conversation; it is not pinned above the input bar. One compact row below it aligns **Not sent** and, when available, **Resend**. Hover over the status to inspect the reason. There is no separate error panel, disclosure header, copy action or dismiss action. Archived conversations do not show retry accessories.

Saved edit recovery and history refresh/source controls live in Details. Failed input remains an ordinary message in the transcript. Active editing and unresolved-operation notices use the chat flow. Fork progress and recovery for a disabled conversation use the feedback band above its composer. There is no permanent list of saved drafts. See [conversation recovery](../workflows/conversations-and-recovery.md) for edit and Fork ownership.

After a native provider mismatch, a read-only notice above the composer identifies the original and current providers. **Fork** creates and opens the branch directly after the existing source preparation. There is no second confirmation or Cancel control. Progress and recovery use the same feedback band. Creation sends no message and retains the original draft. Ordinary branches and Side chats keep their source provider.

## Prose links and formulas

HTTP and HTTPS URLs in prose are clickable in messages, question titles, approval explanations, MCP descriptions and feedback. Link ranges preserve the complete destination, including Unicode paths and balanced parentheses. Code spans and blocks stay literal; explicit Markdown links keep their authored destinations. Selecting text does not open a link.

Selectable text shows a hand pointer over an actionable link. Ordinary text, empty space and unsupported destinations keep the text cursor. Hover and click use the current shaped text positions. Each paint recomputes the hover target, so reflow and scrolling do not retain an old link position. Drag selection and copy keep their existing behavior.

The bounded Unicode math renderer supports aligned equations, boxed models, grouped scripts, parenthesized matrices, display annotations and inline zero. `\widetilde` puts an accent above one grapheme. In display math, `\underbrace{expression}_{label}` shows a brace and label below a single-line expression. Unsupported notation and layouts that exceed the available width retain their TeX source. Conversion is limited to 4,096 input bytes, 16 rows and 256 columns, with a shared parser-depth limit. Copy retains the original source.

## Open a local file

Click a file link or a local image label in a reply, or select a cited file. In Work, use **Open file** or **Play file** under Materials or Results. Right-click a local link in a reply and choose **Show in Finder** to locate it without opening it. Selecting text does not open a file.

Decodex reads Markdown and plain text in the document reader. On macOS, Preview opens supported images and PDFs. Audio, video, Office documents and CSV files use a recognized default application. The player determines which codecs it can play. If the handoff fails or the format has no approved viewer, Decodex asks Finder to locate the file.

A Markdown destination can be an absolute path or a local file URL. The parser decodes escaped names once and removes source line and column numbers from plain link paths. A linked thumbnail follows its enclosing link. An image without a label shows the filename. Raw Work paths keep their original characters.

External opening requires an explicit action. The background check rejects executable files, symbolic links, Finder aliases and nonlocal volumes. Image validation accepts files up to 50 MiB. Decodex checks file identity again before sending the file reference to the viewer. This action is separate from the inline preview of a native attachment.

## Generated image attachments

The runtime keeps a generated image attachment when the native item contains a `fileId`. It uses the existing Stored attachment description and does not copy that identity into public history fields. A file reference takes precedence over a transitional `result`, including nonempty stale bytes.

The media reader currently supports inline generated image bytes. It reports file references as unsupported. It does not interpret `savedPath` as a service-host file because that path can belong to another execution environment. The regression tests cover file-only and transitional records, inline bytes, and same-named host paths. These checks do not establish live image generation or desktop visual acceptance.

For supported local media, the runtime uses the path from the exact native item. It checks the size of the opened regular file and caps the read before decoding.

## Conversation read status

**Conversation settings** shows the native read receipt for an eligible root conversation. Reading history or refreshing the receipt does not acknowledge a result. Mark as read and Mark as unread submit the displayed revision with a source-bound review token. A replaced source discards the observation; a rejected or uncertain write refreshes status without replay. Missing receipts remain unavailable. Native read state stays separate from Dock handoff and attention state.

## Context defaults

The Context defaults panel exposes background compaction and retention of marked client tool outputs. The panel reads the native effective project default and the saved user value. Its On and Off actions write the same native configuration file that manual config edits use. An override remains visible as a different effective project default.

These defaults apply to new conversations. Saving them does not restart a loaded conversation or claim that an in-progress task has switched behavior. An unconfirmed save triggers a fresh read and requires another explicit choice before a new write. See [Runtime architecture](runtime-architecture.md#context-defaults) for the configuration keys and native limits.

## Floating controls and motion

Lazy shared popovers use one native material host per parent window when that host is available. The host places and focuses its content outside the transcript layout. The GPUI fallback moves and fades the complete surface by four points, with its background, shadow and content together. Ordinary menu arrival keeps its resolved height and does not fade primitives separately. Hover preview height changes use the shared transition described above.

Transient native popovers measure new content before placement. Ordinary menus use that final height immediately. An already visible hover preview uses the measured height as its transition target; it does not make an extra placement with a stale measurement.

Presentation entities request GPUI animation frames while application policy permits animation. Keyboard focus does not set the cadence of sibling windows. Native glass surfaces have their own host integration. Transcript expansion must not recreate or change the composer's material.

Window and input-bar materials are independent preferences. Dark Liquid Glass uses shared surface opacity across color themes; Decodex does not add an opaque Graph or composer cover. Thin retains its separate matte palette. AppKit adapts the native input bar. A change of material preserves editor focus.

Streamed model output, dictation and Live captions share a grapheme-safe text reveal. Model output uses an adaptive reserve across network gaps, with a 300–700 ms receive horizon. Completion limits the remaining reveal deadline to 160 ms. Dictation and Live captions keep a 120 ms response horizon. Corrections replace the visible prefix without replay. Reduced motion reveals current text directly. These are presentation policies, not transport-latency or microphone-readiness guarantees.

While a rich response streams, an unfinished Markdown link keeps its label visible and holds back the destination. A closing parenthesis, a newline or finalization restores normal source rendering. Code and stored response text are unaffected.

## Mermaid diagrams

The pinned Ondine compiler owns Mermaid syntax and layout. Decodex adapts its SVG theme and rasterizes the result through GPUI. The desktop integration suite includes 33 diagram-family fixtures and examples with stadium nodes, Unicode labels and authored line breaks. The retired local parser and its 40-cell label limit do not define the current renderer.

Desktop options disable image resources and interactive links. Compilation limits edges and SVG output, and the desktop rejects an excessive decoded canvas before font parsing or image allocation. These limits bound diagram preparation; they do not measure whole-frame performance.

Preparation runs in the background. An application cache keyed by source and selected color scheme retains at most 64 images within a 64 MiB byte budget. Virtualized rows can reuse a prepared image. A small geometry record preserves row height while an evicted image is restored. A change to the diagram source or color scheme selects new state; later prose in the same reply does not invalidate an unchanged diagram.

Incomplete fences and failed compilation retain the literal source. Wide diagrams scroll without wrapping or changing image geometry. Copy Mermaid source preserves the original tags, quotes and line endings. The GPUI regression tests cover source copy, a narrow viewport, row culling and cache restoration. These tests are distinct from installed-app scrolling or frame-rate acceptance.

## Change and verify

The [Assistant lifecycle](../decisions/assistant-lifecycle.md) keeps one chat across fresh native contexts. The desktop retains the editable unsent draft, loaded history and reading state during a confirmed successor binding. A draft follows only the same Assistant's recorded native lineage, including after restart. Submitted commands and history references keep their exact native identities. History pages carry stable logical positions and exact native source threads; older rows remain read-only. Pagination cursors follow the recorded context chain. Side chats remain separate branches with inherited context.

Use the grouping tests for turn boundaries, explicit final answers and interleaved input. Use an actual desktop session for alignment, tool-detail expansion, floating-surface clipping, scrolling and reduced motion. Compilation and event tests do not establish visual smoothness.

See [Desktop workspace](desktop-workspace.md), [Conversations and recovery](../workflows/conversations-and-recovery.md) and [Commands and validation](../operations/commands-and-validation.md).
