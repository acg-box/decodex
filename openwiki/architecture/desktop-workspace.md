---
type: Reference
title: "Desktop workspace and native glass"
description: "Workspace ownership, native menu focus, compositor motion, and consistent status presentation."
tags: [decodex, architecture, desktop, presentation]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-23T04:37:07.176Z
sources:
  - id: openwiki-source-33ae8d32cc179d343274671d
    resource: repo://apps/decodex-cli/src/service.rs
  - id: openwiki-source-d068f53533c6de1d60fc61fd
    resource: repo://apps/decodex-cli/tests/signal_shutdown.rs
  - id: openwiki-source-fecafeb22abda7dad3877372
    resource: repo://apps/decodex-gpui/src/account_feedback.rs
  - id: openwiki-source-7ae74e50dfed52e1206b6e48
    resource: repo://apps/decodex-gpui/src/agent_archive_catalog.rs
  - id: openwiki-source-6512b631b67649d924c16ba3
    resource: repo://apps/decodex-gpui/src/agent_archive.rs
  - id: openwiki-source-bf03f317e64cfefd11f6ea83
    resource: repo://apps/decodex-gpui/src/agent_attached_branches.rs
  - id: openwiki-source-b243cfb8ae3053f8047fdab0
    resource: repo://apps/decodex-gpui/src/agent_capabilities.rs
  - id: openwiki-source-d9c9b48c73ee4a2adc90f01c
    resource: repo://apps/decodex-gpui/src/agent_collaboration_cases.rs
  - id: openwiki-source-3708e6cf9324a8ff1f6c39ae
    resource: repo://apps/decodex-gpui/src/agent_collaboration_tests.rs
  - id: openwiki-source-2a6989c7fa25b9681df71f95
    resource: repo://apps/decodex-gpui/src/agent_collaboration.rs
  - id: openwiki-source-36b7f34eeb55f2eec55e903d
    resource: repo://apps/decodex-gpui/src/agent_command_palette.rs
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
  - id: openwiki-source-1ee22a183019eba898707d3c
    resource: repo://apps/decodex-gpui/src/agent_history_preview_tests.rs
  - id: openwiki-source-7aecb0d94903aac848b2cdfd
    resource: repo://apps/decodex-gpui/src/agent_item_context.rs
  - id: openwiki-source-2ee1164d01a09b38a208f1ac
    resource: repo://apps/decodex-gpui/src/agent_markdown.rs
  - id: openwiki-source-9c68c30b2ff24ddf9a764d74
    resource: repo://apps/decodex-gpui/src/agent_memory.rs
  - id: openwiki-source-1e0b3343cd024646618a1f95
    resource: repo://apps/decodex-gpui/src/agent_native_agents.rs
  - id: openwiki-source-ae2ce5cda718ede63f50be9b
    resource: repo://apps/decodex-gpui/src/agent_native_composer.rs
  - id: openwiki-source-e59b6fade5576eca54cd30f7
    resource: repo://apps/decodex-gpui/src/agent_native_menu.rs
  - id: openwiki-source-3664c9b8790465805ef686fd
    resource: repo://apps/decodex-gpui/src/agent_navigation_actions.rs
  - id: openwiki-source-e1560c230faaa162b9617943
    resource: repo://apps/decodex-gpui/src/agent_navigation_pins.rs
  - id: openwiki-source-c2592b96974e70b72f93f72b
    resource: repo://apps/decodex-gpui/src/agent_navigation_sidebar_tests.rs
  - id: openwiki-source-541c96314da57ad5afa1835e
    resource: repo://apps/decodex-gpui/src/agent_navigation_sidebar.rs
  - id: openwiki-source-c6ac7d6b2fdeb458faab2c3a
    resource: repo://apps/decodex-gpui/src/agent_permissions.rs
  - id: openwiki-source-1b7747f8ae67c32e5670817d
    resource: repo://apps/decodex-gpui/src/agent_portfolio_tests.rs
  - id: openwiki-source-6a1c55b61be8ac251a493046
    resource: repo://apps/decodex-gpui/src/agent_portfolio.rs
  - id: openwiki-source-b2084dffd07b4229957a0f94
    resource: repo://apps/decodex-gpui/src/agent_prompt_edit.rs
  - id: openwiki-source-5a8dc90f0ef71bb0e29946cb
    resource: repo://apps/decodex-gpui/src/agent_reference_reader.rs
  - id: openwiki-source-eaafddc6420cb2e60f559a55
    resource: repo://apps/decodex-gpui/src/agent_relation_layout.rs
  - id: openwiki-source-a94720ef223006f5ecee5f55
    resource: repo://apps/decodex-gpui/src/agent_relation_scopes.rs
  - id: openwiki-source-5da2f5dd568514f1f464d177
    resource: repo://apps/decodex-gpui/src/agent_surface.rs
  - id: openwiki-source-15ee466228bdb01892c9678b
    resource: repo://apps/decodex-gpui/src/agent_text_selection.rs
  - id: openwiki-source-58bb30382c84dbe606626b36
    resource: repo://apps/decodex-gpui/src/agent_thread_registration.rs
  - id: openwiki-source-2fb9e466c6aafdf4f4950bc1
    resource: repo://apps/decodex-gpui/src/agent_timeline_find.rs
  - id: openwiki-source-d57edbe5de23ebee985fc88b
    resource: repo://apps/decodex-gpui/src/agent_timeline_inputs.rs
  - id: openwiki-source-691432bb61082c358b6f9c24
    resource: repo://apps/decodex-gpui/src/agent_timeline.rs
  - id: openwiki-source-51a4755f3c4ddd78511e5c8e
    resource: repo://apps/decodex-gpui/src/agent_tree.rs
  - id: openwiki-source-0d053d4de2f668168f982629
    resource: repo://apps/decodex-gpui/src/agent_usage_evidence.rs
  - id: openwiki-source-32bb36aae256aa57e6e82bd0
    resource: repo://apps/decodex-gpui/src/agent_voice.rs
  - id: openwiki-source-28bed4ab59e05dbf07917451
    resource: repo://apps/decodex-gpui/src/agent_work_board.rs
  - id: openwiki-source-3fa6d6c49e3542409542045b
    resource: repo://apps/decodex-gpui/src/agent_work_browser.rs
  - id: openwiki-source-7131f576ee57d12a847fe177
    resource: repo://apps/decodex-gpui/src/agent_work_progress.rs
  - id: openwiki-source-e269da8230b6d51390181459
    resource: repo://apps/decodex-gpui/src/agent_workspace_size.rs
  - id: openwiki-source-5d032c6be684964aa2c401fa
    resource: repo://apps/decodex-gpui/src/agent_workspace.rs
  - id: openwiki-source-f339a4d1910db63ca305c2df
    resource: repo://apps/decodex-gpui/src/assistant_settings.rs
  - id: openwiki-source-b485e07e98ac03dcff5db641
    resource: repo://apps/decodex-gpui/src/bin/probes/native_workspace.rs
  - id: openwiki-source-ae991159453be2ee0c611ac1
    resource: repo://apps/decodex-gpui/src/bundled_daemon.rs
  - id: openwiki-source-e8596cc5aac62aa16bde932b
    resource: repo://apps/decodex-gpui/src/component_runtime.rs
  - id: openwiki-source-8baa689fd9c859a6d9a120d5
    resource: repo://apps/decodex-gpui/src/frame_trace.rs
  - id: openwiki-source-1049f8499c027376ea1eb74b
    resource: repo://apps/decodex-gpui/src/menu_reset_card_strip.rs
  - id: openwiki-source-e35edd5b1333ca6cac9d3365
    resource: repo://apps/decodex-gpui/src/menubar_panel.rs
  - id: openwiki-source-80ec6f0056f9ccae9d3c912e
    resource: repo://apps/decodex-gpui/src/menubar_panel/account.rs
  - id: openwiki-source-494b57dc3d8d67907c8bc8c2
    resource: repo://apps/decodex-gpui/src/menubar_panel/notice.rs
  - id: openwiki-source-8763063821309f18fc87c39f
    resource: repo://apps/decodex-gpui/src/menubar_panel/rows_disclosure.rs
  - id: openwiki-source-37fcfcc24d9e985b61247eab
    resource: repo://apps/decodex-gpui/src/menubar_panel/rows_summary.rs
  - id: openwiki-source-e562da3de3c1f2b6b787d166
    resource: repo://apps/decodex-gpui/src/menubar_panel/rows.rs
  - id: openwiki-source-fca3688e96d92c09b7ba015f
    resource: repo://apps/decodex-gpui/src/native_material_panel.rs
  - id: openwiki-source-9d711254570d577c97c88bbf
    resource: repo://apps/decodex-gpui/src/quota_meter.rs
  - id: openwiki-source-a2f254020dd8eaabd6366c91
    resource: repo://apps/decodex-gpui/src/session_settings.rs
  - id: openwiki-source-0813b2e35e2133631c0aa4db
    resource: repo://apps/decodex-gpui/src/settings_components.rs
  - id: openwiki-source-de666753614ba03227181179
    resource: repo://apps/decodex-gpui/src/settings_power.rs
  - id: openwiki-source-a16804a567889414868e5d67
    resource: repo://apps/decodex-gpui/src/settings_surface.rs
  - id: openwiki-source-175eb5a6c5aac2391d3a3716
    resource: repo://apps/decodex-gpui/src/settings_themes.rs
  - id: openwiki-source-2dfc8cb7dbdb75c07469c4c3
    resource: repo://apps/decodex-gpui/src/shell_account_activity.rs
  - id: openwiki-source-5afd606185b0f01d8fc4f429
    resource: repo://apps/decodex-gpui/src/shell_diagnostics.rs
  - id: openwiki-source-fd0cf685c94c2b0b4e780d3d
    resource: repo://apps/decodex-gpui/src/shell_overlay.rs
  - id: openwiki-source-4b6e253ef76717138b4dd66e
    resource: repo://apps/decodex-gpui/src/shell_reset_cards.rs
  - id: openwiki-source-2986b39185cca5c00a29ad1d
    resource: repo://apps/decodex-gpui/src/shell_status.rs
  - id: openwiki-source-1291f5243fa6c9cb52149bda
    resource: repo://apps/decodex-gpui/src/shell.rs
  - id: openwiki-source-09b3beef4edae7dd8ae45261
    resource: repo://apps/decodex-gpui/src/status_item_host.rs
  - id: openwiki-source-2f256c95c226c1326d164ad3
    resource: repo://apps/decodex-gpui/src/ui_feedback.rs
  - id: openwiki-source-592957b8edd8a689f738c189
    resource: repo://apps/decodex-gpui/src/ui_frame.rs
  - id: openwiki-source-adab7a75320a305721fdd6d2
    resource: repo://apps/decodex-gpui/src/ui_hover_intent.rs
  - id: openwiki-source-39b5e0e9a125062f8acc2126
    resource: repo://apps/decodex-gpui/src/ui_layout.rs
  - id: openwiki-source-ccd97a4d4ef8dfe9b724e7ce
    resource: repo://apps/decodex-gpui/src/ui_live_activity.rs
  - id: openwiki-source-2316e3cffd10487b54cd63f4
    resource: repo://apps/decodex-gpui/src/ui_material.rs
  - id: openwiki-source-afbf2d30c0979a844373d8e5
    resource: repo://apps/decodex-gpui/src/ui_motion.rs
  - id: openwiki-source-79f9e926ceb3e6b2643c73a5
    resource: repo://apps/decodex-gpui/src/ui_native_popover.rs
  - id: openwiki-source-8f7f43de2b98b69bb43506d7
    resource: repo://apps/decodex-gpui/src/ui_performance_readout.rs
  - id: openwiki-source-8c633c09481985d80c8f42f2
    resource: repo://apps/decodex-gpui/src/ui_performance_tests.rs
  - id: openwiki-source-6d7ff71d731da7268890d765
    resource: repo://apps/decodex-gpui/src/ui_performance.rs
  - id: openwiki-source-546812ff3637690f4a184b89
    resource: repo://apps/decodex-gpui/src/ui_preferences.rs
  - id: openwiki-source-41bad78d71f1e6614f8d340d
    resource: repo://apps/decodex-gpui/src/ui_rail_label.rs
  - id: openwiki-source-1177513e653d081017cef66d
    resource: repo://apps/decodex-gpui/src/ui_scroll.rs
  - id: openwiki-source-570564020f98df7a4d6d0b61
    resource: repo://apps/decodex-gpui/src/ui_theme.rs
  - id: openwiki-source-fa218a67bba67197ecf88d7b
    resource: repo://apps/decodex-gpui/src/ui_viewport_clip.rs
  - id: openwiki-source-e3a073e3cde9638037d0df75
    resource: repo://crates/decodex-codex/src/app_server_client/projects.rs
  - id: openwiki-source-69e9fd7efd8c3cd616184e27
    resource: repo://crates/decodex-components/src/ragflow_service.rs
  - id: openwiki-source-c75093d19a3bc72db5836102
    resource: repo://crates/decodex-runtime/src/agent_host.rs
  - id: openwiki-source-052a4071b057633df77b1e21
    resource: repo://crates/decodex-runtime/src/agent/archive.rs
  - id: openwiki-source-70011510ef70701879e5bebb
    resource: repo://crates/decodex-runtime/src/agent/registration.rs
  - id: openwiki-source-efd01c181e05be3cb110ec94
    resource: repo://crates/decodex-runtime/src/agent/tests/archive.rs
  - id: openwiki-source-8d3e8e016f038e821f68dd0c
    resource: repo://crates/decodex-runtime/src/agent/timeline/media.rs
  - id: openwiki-source-45a6d809f92892872ece99c0
    resource: repo://crates/decodex-runtime/src/agent/timeline/promotions.rs
  - id: openwiki-source-b1dd4c8ab85f342314daa6f1
    resource: repo://crates/decodex-runtime/src/agent/work.rs
  - id: openwiki-source-c29d70b5569f29b7122f2f6b
    resource: repo://crates/decodex-runtime/src/native_agents.rs
  - id: openwiki-source-6085af9603cb7ac0ff3ef1cf
    resource: repo://crates/decodex-runtime/src/work_portfolio.rs
  - id: openwiki-source-58c0167d31c3e40dc89591ab
    resource: repo://database/src/agent_fork.rs
  - id: openwiki-source-e1fc2e0e81623c7dd7ff5417
    resource: repo://database/src/agent_process.rs
  - id: openwiki-source-59d8302bab88a9f804d7d4ce
    resource: repo://database/src/agent_process/tests/restoration.rs
  - id: openwiki-source-3f60f3a3aae45b3e3b355d3e
    resource: repo://database/src/assistant.rs
  - id: openwiki-source-d1279ad243eb550afec4d0e6
    resource: repo://database/src/guardian_settings.rs
  - id: openwiki-source-28af4781ad8d9558410630da
    resource: repo://database/src/works.rs
  - id: openwiki-source-c0eb738b42368debe7ef7545
    resource: repo://database/src/works/commands.rs
  - id: openwiki-source-8fe6f1557e5d45d88b34bd0a
    resource: repo://scripts/macos/generate_workspace_symbols.swift
generated: { by: "codex", at: "2026-12-23T04:37:07.176Z" }
---

# Desktop workspace and native glass

## Information hierarchy

The workspace has three responsibilities. The left sidebar locates conversations and projects. The center keeps the selected conversation and its composer. The right Collaboration panel shows source-backed requests and exchanges across chats. A selected Work does not limit global pending requests to that Work.

The main window can shrink to 480 by 360 points. `PanelLayout` reserves a 360-point reading width and a 40-point navigation rail. It allocates the left navigation before the right panel, regardless of opening order. A right panel that does not fit floats above the center without changing the conversation width. A full left sidebar that does not fit returns to its rail and retains its pinned preference; more space restores its full width. The left hover preview overlaps the right panel without changing the right panel's allocation. Escape or a click in uncovered conversation space dismisses the temporary panels. Width preferences, Graph state and the conversation draft remain with their current owners.

Both side panels use the original workspace_surface and its workspace field color in the main GPUI window. This applies to docked, floating and compact navigation states. Sidebars do not create separate native Liquid Glass hosts. Both content roots share system typography through workspace_panel_content, and content retains its full layout behind the moving edge. Placement controls allocation and dismissal, not the material. Closing and reversing a panel retain its last placement until the surface disappears. An animated width larger than a released layout slot does not change that placement. The input bar, activity islands and menus retain their native materials and settings. Overlay glass style follows Window glass style when no explicit override is saved; explicit Regular and Clear choices remain independent. The left rail and temporary navigation preview keep their full height and bottom Archived footer, including during automatic collapse and restoration. Only an explicitly pinned full navigation panel that must float, and the right floating panel, stop above the complete composer area. The preview can cover the composer, but does not resize or reshape it. Focusing the composer closes the temporary preview and restores its complete controls. The editor, draft and focus ownership stay intact. Sidebar keyboard actions stay in the main workspace. The first Escape dismisses a floating panel before the normal reply-interrupt action. Drag resizing retains the shared screen-coordinate behavior.

With Graph closed, **Work in progress** provides a compact disclosure above the composer. It derives rows from the selected conversation's work subtree and observed native agents, excludes completed and archived work, and opens the existing conversation on selection. It introduces no work records or execution owner. New conversations and conversations without qualifying work omit the strip. The list uses the shared control-row size and disclosure motion, with bounded height and scrolling. Work and Debug activity islands use distinct accent-colored symbols under the shared activity-island sizing contract.

A placement change keeps the same workspace surface. The compact navigation rail remains in the main window. Sidebar reveal geometry comes from that window, and retained sidebar and activity presentation entities use ui_layout::pane to reuse unchanged content there. State, activity animation and hover updates still invalidate the content. Active accessibility uses live semantic geometry. The sidebar owns pointer entry and departure in both expanded and compact states. Entry starts the shared dwell even when the pointer stops without another mouse move. Floating panels exclude covered reading-plane paint and hit targets through the shared Viewport mask. One `PanelFrame` samples the layout slots and visible panel widths for each workspace frame. The sidebar, conversation header and reading-plane mask reuse those positions during opening, closing and reversal. The full-height hover preview sits above the workspace. Its visible edge clips the complete workspace content behind it, including the center fill and composer footer, so the sidebar shows a consistent window backdrop. The native composer clips its material, foreground and pointer region at the same edge during parent prepaint. Attached native surfaces also respect their parent viewport mask. These masks preserve the complete material contours and foreground sizes. Its native content measures at the current parent anchor width; one native material supplies the surface, with no extra GPUI fill or window backdrop. Focused rendering tests cover unchanged content geometry across docked and floating placement, the absence of separate native sidebar glass, interrupted closing, the retained compact rail, and covered controls. Native activity islands still update their glass contour and foreground mask in one Core Animation transaction with implicit actions disabled.

The sidebar has a fixed Assistant entry and independent Chats and Projects sections. Chats contains independent Agents without a Project. Projects group Agents by registered Project identity. Project and conversation rows share a text origin. Attached Side chats stay with their source tabs. Search stays above the directory. Codex conversations and Archived stay below it.

Pin shows the local Codex Pinned section. Both clients use the same native thread IDs and section membership. Decodex reads the section when its window becomes active or the user expands Pin. It reads the list again after a change. Selecting a registered thread opens its Work. Selecting an unregistered thread opens its preview in Codex conversations. Registration requires a separate user action. The fixed Assistant entry and the external preview both offer Pin or Unpin for an existing native thread. A draft can be pinned after it receives a native thread ID.

Select Assistant to open the same personal conversation. Chats offers New chat. A project's New chat uses the same independent Agent creation path with that project selected. A draft retains its text and selected working folder while the user switches sections. The Projects add control opens the folder chooser to register a project.

Archive and Delete use the native Codex thread operations. If another Codex client holds the writer, Decodex reports the refusal and keeps the conversation. After a successful archive, check the native archive and the other client's active list separately. A separate Codex Desktop process can retain a sidebar entry after the native state changes. Its own archive action can remove that entry while the thread still exists.

Search and commands (Command-K) finds chats, projects, archived conversations and Work. Choose Open Assistant, New chat, New chat in project, New project, Codex conversations, Archived conversations or Settings. Return opens the selected result and preserves the composer draft. Selecting a Work opens its owner with scoped evidence.

An 80 ms pointer dwell expands the compact rail temporarily, including when it was collapsed automatically. The temporary preview stays full height. Its moving edge clips only the overlapping part of Collaboration. Uncovered controls stay visible and accept input. When the pointer leaves, the preview starts to close in the same event cycle. The existing width transition retains the leading command and initial positions. Opening a section during a hover does not make the sidebar permanently visible. The explicit sidebar toggle controls persistent visibility and clears the temporary state. Clicking it on a compact rail opens a pinned full panel, floating above the composer when it cannot fit beside the conversation. Settings commands from a detached native popup route through the global action handler to the main Shell, which owns the centered Settings overlay; opening it preserves the selected conversation.

Sidebar content keeps its complete expanded canvas while the outer width opens, closes or reverses. The panel clips that canvas, so titles and trailing controls keep their final geometry instead of squeezing or disappearing at the first closing frame. The compact presentation mounts only after the rail reaches its settled width. The settled compact layout retains project and conversation initials. Empty explanations and project-group spacing apply only while expanded, so the compact rail has no blank rows for empty groups.

The sidebar, Work and Debug activity islands, response-statistics popover and history-rail previews share `ui_motion::HoverIntent`. It waits 80 ms for entry, handles departure after adjacent controls receive their hover events and cancels pending work. Brief crossings do not expand a surface, internal movement does not restart entry, and stale exit events cannot cancel the next hovered target. Explicit clicks, keyboard actions and dismissal keep their immediate behavior; click-pinned surfaces stay open when the pointer leaves. The history marks and their preview form one target. Moving across marks updates the retained card immediately. Ordinary hover ink and contextual row actions retain direct feedback.

Committed pointer intent and explicit surface toggles permit 400 ms of finite motion even while the visible App is inactive. The background-rendering preference is unchanged, and the ordinary policy resumes after the interval. System reduced motion and VoiceOver remain authoritative. This separates animation of a user operation from continuous background activity.

Conversation rows reveal inline Pin or Unpin, Archive, and Delete controls on hover or keyboard focus. Archived rows have only Restore and Delete. Update time uses a short relative value at the far right and fades while actions appear. The owner and full local timestamp are available in a tooltip that stays outside the row and action targets. The compact rail retains category icons and project or conversation initials without time or action space. The first Delete click turns the icon red with the shared confirmation nudge inside its fixed 24-point target; a second click confirms. Leaving the row, pressing Escape or clicking outside cancels. Archive uses native Codex storage and retains history. Conversation deletion uses its exact native source, the existing deletion plan and local draft cleanup; learned personal Memory remains. Deleting an empty canonical Assistant draft clears its input while retaining its identity and configuration. A client-only project draft has no lifecycle symbols before the service records it.

Project headers reveal their delete and new-conversation icons through the same hover and keyboard-focus behavior. **Delete project** uses the same fixed target and two-click nudge confirmation. Its short confirmation hint states that chats and files are kept. It removes the native catalog entry and local directory registration. Active and archived conversation history, independent Work records and local files remain. Active conversations move to **Chats**; archived conversations remain in Archived. The selected conversation and current draft are retained. After a delete request, the native client calls `project/read` with the same Project ID. Local cleanup proceeds when Codex confirms that this ID is absent. Other read errors leave the local registration available for retry.

The Codex conversations and Archived controls open centered overlays in the workspace. The Codex catalog lets a user register an external thread as an independent Agent or give it to an existing Agent. Select **Adopt** on an ordinary Agent to choose a conversation for it to manage. For the personal Assistant, select the conversation first and use **Assign to Agent**. Archived provides Restore and Delete. Both use the existing native catalog and conversation commands. Dismissing an overlay restores focus to the workspace.

Scroll to the end of the Codex conversation list to load the next page. On a wide window, the preview opens beside the list. On a narrow window, select **Conversations** to return to the same list position. Select **Assign to Agent** or **Transfer to Agent** to expand the available choices. The list and preview use the desktop scroll and motion preferences.

Search in **Codex conversations** filters the current account's native catalog by title across pages. Loaded titles, previews and IDs can also match. In an open conversation, press **Command-F** to search native messages and loaded activity. A match in an earlier Assistant context opens the original message with its surrounding items. Use **Return to conversation** to leave this history view.

When a Work Result cites a native item, Decodex verifies its thread, turn and item ID with `thread/items/read` and checks the item type. Media reads use the same operation. Voice references to items outside the current page share one request per turn.

In Archived, the search text, date groups and conversation titles share a left edge. The project name and time use fixed columns on wide rows and align vertically with the row actions. On narrow rows, the title can use two lines. The project name uses the full text column below it. The time and actions remain on the right. The selection box appears in the action group. Bulk selection keeps the existing archive operations.

An idle conversation can be restored or deleted after its original execution process exits. The service verifies the exact local conversation and its native thread. A replacement host can manage a conversation last attached to a dead process from the same account.

Collaboration shows **Needs your input** before the discussion. Pending native requests, unanswered questions and explicit user decisions need a response; a returned result still needs its original assessment and is not automatically accepted. Opening an exchange's details keeps the active conversation and draft. Explicit **Open request**, **Open question** and **Open review** actions lead to the owning conversation, where its native response controls retain authority. The toolbar shows the Collaboration icon with its name in the tooltip. The Graph remains available through its existing control and shortcut, but starts closed.

The Settings sections are General, Accounts, Agents, Appearance, Shortcuts, Components and Diagnostics. They use the same 620-point content column and shared rows. General contains the app version and native Check for updates action; Updates has no separate navigation entry. New conversations uses two setting rows: Permissions shows the selected mode's meaning and opens the shared permission menu, and Speed reuses the existing segmented control with usage for the selected speed. General groups automatic recaps and sleep prevention under Background.

Settings reuse the App's normal body and control typography. Section titles, setting names, values and explanations retain their existing sizes. Ordinary setting names, component names and field labels use normal weight; section titles use medium weight and muted text. Related controls share one quiet surface; rows do not each acquire a separate card. Necessary descriptions remain visible. The permission menu shows all four explanations and the native inheritance rule directly. Native options use one flat list under Context defaults, with one shared-scope description. Assistance contains suggestion and Guardian controls. Model fields place each label above its input. Model verification and Add account actions use the shared filled button. Help text explains a choice, scope, cost, data effect, compatibility limit or recovery action. Self-explanatory controls do not repeat their labels in captions.

The permission picker shares the existing permission rows. Arrow keys cycle through choices. Escape dismisses the picker first. Escape in the surrounding workspace overlay closes it and returns focus to the workspace.

Settings section changes use the shared motion policy. User-triggered disclosures in Accounts, Components, Diagnostics and Tool catalog cache reuse the shared disclosure animation. Closed overlays return focus to the workspace.

Settings and conversation disclosures animate their open proportion. The first opening frame resolves the available width at zero height. During motion, the component measures current content at that width before laying out siblings and clips both prepaint and paint to the revealed bounds. The same flow box includes child margins during measurement and settled layout. It does not reuse a previous frame's content height. Already open details mount at full height. Settled content uses normal layout, so nested size changes do not replay expansion. Completed collapse removes the element from layout, including parent gaps. Measurements do not notify the model. Motion uses the GPUI clock, can reverse from the displayed position and respects reduced motion. Arrival on other workspace destinations changes opacity without moving content or hit targets.

Ordinary preferences use shared group surfaces and one divided-row helper. Accounts uses one surface for its compact list. Each account summary puts the identity and management actions on one line. The applicable quota meters and any credit balance appear below them. Only the summary has the disclosure click target and hand cursor; expanded reading areas keep the ordinary cursor. Not-applicable quota windows are omitted; unknown usage retains its row. Expanded activity keeps two columns of labels and values, with current and best streak together, followed by the daily chart and a separate Reset cards area. Metric labels and values share the quota text size. Labels use muted text. Values use the primary text color and tabular figures. The daily chart uses a subdued accent. Component names, versions and lifecycle actions share one row in a divided list. Version rows retain the complete reported value, including its original prefix, punctuation, build metadata and commit suffix. Receipts and the UI retain the server value directly. Expanded component, MCP and Diagnostics content uses an inset detail surface with distinct headings, values and guidance. Feedback stays with the operation that owns it.

Diagnostics first shows one status line in normal Settings text and three group summaries. An unchecked Codex status does not add a second caption that repeats the visible Run checks action. Necessary connection and recovery information stays in the same text flow or the specific issue notice. Technical details retains every individual result and cached-report warning. A uniform group shows its state once beside the heading; mixed groups keep per-item states. Missing and unchecked results remain explicit. Current summaries do not use stale reports. Native process values use aligned columns with explicit missing-value labels.

Appearance lays out all theme previews in the page's one scroll area. Theme names can wrap, and the gallery does not capture a separate inner scroll. Color scheme help appears when System is selected.

Visual references: [Zed Settings design](https://zed.dev/blog/settings-ui), [Raycast Settings](https://manual.raycast.com/settings) and [Linear preferences](https://linear.app/docs/account-preferences).

Codex prepares automatically in the background at local App startup. Components shows the resulting status without a permanent Verify button or a generic Retry action. An interrupted first download returns to Install. Reinstall is available for an installed private runtime and uses the existing preparation owner. Complete operation errors remain in the expanded details. The App does not repair an external container runtime.

The Agent conversation is the primary workspace. The left sidebar selects the overview and projects. The right Collaboration panel keeps recorded exchanges and pending response requests visible across chats. The bottom Dock presents Agent relationships through its graph or list.

Each independent Agent owns its conversation and composer. Messages go to that conversation, including when another Agent appears first in the overview. Assistant and Project Lead responsibilities do not redirect the input. Native approval controls stay in the selected conversation and retain the exact pending request.

Collaboration groups source-backed exchanges by participant pair and expands their recorded text without switching the active chat or draft. A participant control locates that Agent in the graph. Tool completion alone is not delivery, and a context reference is not a message. Missing reply text remains explicit. Pending user requests retain their existing native controls; this panel does not answer them automatically or create a second question store.

Global shortcuts in `shell.rs` are Command-E for the left sidebar, Command-B for the inspector/agent side, and Command-J for the graph. Window controls stay in the global shell. Settings is a separate presentation with bounded scrolling and shared spacing tokens.

The Graph groups Agents by recorded Project membership. A quiet bottom rail and a stable caption identify that scope. Selecting a Project or one of its Agents highlights the rail and adds upper-corner marks. Tree, Radial and Grouped keep clearance between Projects. Point overview omits small captions. These marks do not move an Agent to another Project or change ownership.

Settings > Agents supplies permission and speed defaults for new independent conversations. The input-bar shield selects the current Agent's native permission mode; speed stays inside the model menu. Existing conversations retain their own settings, and native Subagents follow native inheritance rather than a Decodex broadcast.

Shift-Esc toggles Graph or conversation fullscreen according to the active pane. Pane capture tracks clicks across cached Graph layers, and the native composer forwards actions to the persistent shell. Graph fullscreen preserves both sidebars and their allocation. Conversation fullscreen hides the sidebars and restores their saved visibility and width preferences on exit.

The conversation header groups each source with its open Side chats. Select the **Conversation settings** gear to open the selected conversation's settings. The **+** button and Option-Command-S open a temporary Side chat from the current native context. Switching tabs preserves each conversation's draft and reading position. Closing a temporary Side chat discards it. Closing a saved Side chat hides the tab. See [Side chat tabs](../workflows/conversations-and-recovery.md#open-side-chats-in-tabs).

## Project Work and review details

Work remains available through global command search and its existing detail views. It groups outcomes by Project and can show the same accountable Agent on several rows. The personal Assistant has a fixed identity. Project Lead selection uses an existing Agent. Selected Work evidence stays with the existing Work owner. The conversation, global Collaboration panel and Graph remain available. Guardian observation settings and per-conversation evidence retain their existing owners; Guardian is not a permanent section in the new sidebar.

Expand a Work to read its current requirements, authoritative source, completion criteria, hold reason and resumption condition. Materials open their authorized references. Results show their exact native item or artifact digest. Collaboration Requests show their recipient, issued requirements, scoped Materials, delivery, acceptance, return and assessment. Discuss with owner opens that Agent's conversation. Awaiting Assessment is a derived activity label, not another Work state.

The overview carries headers; selected Work evidence loads separately. Reads are bounded to 100 records per category and disclose additional retained evidence. Large selected records use digest-checked 8 KiB pages with a 32 MiB ceiling. The UI labels cached evidence and offers refresh when the source changed. A missing or stale read does not establish completion.

Pause Work prevents new Decodex contributions and completion. It cannot roll back already-running actions and does not replace native interruption. Work association with a Project does not change the native conversation's working directory or execution permission.

Guardian retains review records for Agents and Projects. Its global **Save review details** switch controls optional bounded observation, not conversation permissions. The selected runtime does not provide exact action Review IDs for private reviewer records, so the UI displays Action association unavailable. It does not infer a link to the latest action. Turning details off stops new records; it does not approve requests or erase retained history.

Only native assistant output and item-free terminal metadata enter retained private records. Raw reasoning frames are excluded. The store retains at most 128 records of 64 KiB each; the snapshot previews the newest 32 and loads the exact selected record on demand. This is not a complete reviewer transcript or proof of a live approval decision.

## List status filters

The existing conversation browser and Work list each offer status filters and **All statuses**. Each view keeps its own selection through the host-local presentation preference owner. Status filtering combines with the existing Project and text search filters. A status that no longer has a matching row remains selected and visible until the user clears it.

Managed conversation labels come from the existing status projection, native child rows keep their reported labels, and Work uses its current business state. Filtering does not change those facts, send a command, move a conversation or clear a draft. Work remains grouped by Project, and exact row opening and selected evidence keep their existing owners. See [the list workflow](../workflows/conversations-and-recovery.md#filter-existing-lists-by-status) and [qualification limits](../testing/upstream-acceptance-boundaries.md#list-status-filter-qualification).

## Read-only evidence views

Agent preferences includes **Memory summary (read-only)** for the current native root conversation. It reads the selected native summary without starting or resuming a conversation. **Refresh** and **Copy** are explicit actions. Empty native memory can mean disabled, missing, unreadable or blank memory. A source or binding change removes the old view. The desktop does not edit, regenerate or interpret the summary as instructions.

**Actual usage** is available in Agent preferences and expanded Work details. The panel shows known whole-turn tokens, recorded duration, coverage counts and bounded exact source examples. Unknown counters stay unknown. Work uses saved turn references across retained requirements; linked turns can contain other activity, and known shared turns are excluded from linked-turn totals. Recorded durations can overlap. Copy usage evidence exports this observed view after an explicit action.

The existing Collaboration panel includes retained question answers and independent contribution cycles. Exact reply delivery and receiving-turn outcome remain distinct from question resolution or Work assessment. Repair cycles preserve their own sources. See [Agent coordination](chief-coordination.md#read-only-collaboration-evidence-and-usage) for the joins and [acceptance boundaries](../testing/upstream-acceptance-boundaries.md#selected-read-only-views) for verification limits.

The source conversation's **Conversation settings > Side chats** lists the newest 100 saved Decodex branch receipts for that source. **Open** uses the existing conversation navigation and preserves the source draft. An uncertain creation stays unconfirmed. Restore an archived branch from **Archived** before reopening it from the source. See [conversation recovery](../workflows/conversations-and-recovery.md#archive-or-restore-a-saved-side-chat).

## Material and focus ownership

`window_material.rs` selects Regular or Clear material. macOS uses native Liquid Glass when supported; the fallback requests GPUI platform blur. Actual transparency depends on platform compositor support. Reduced-transparency preferences and `DECODEX_DISABLE_LIQUID_GLASS` prevent the small native-glass panels.

`native_material_panel.rs` bridges composition only. GPUI still owns UI state, layout and event handlers. The composer is an attached child window created by the main workspace, not another application or service. Settings must not create one. The workspace remains the main window while an attached control can own keyboard focus. See [conversation presentation](conversation-presentation.md#floating-controls-and-motion) for frame ownership and animation policy.

Archived and blocked conversations keep the normal composer geometry with sending disabled and the draft retained. A locked conversation with a readable, currently bound native prompt offers **Fork**. This creates and opens a native branch directly without taking over the original writer. Certain detail/full-screen states omit the composer. Reopening includes a short layout-settling interval; failures fall back to GPUI presentation. Notification placement and opacity belong to the same native-panel composition boundary.

## Menu focus and account motion

The menu-bar controller opens a borderless nonactivating `NSPanel` and makes that panel key immediately. The first interaction therefore reaches the menu without another focus click. The panel cannot become the main window. Opening it must keep the foreground application unchanged and must not reveal a hidden workspace. Do not replace this boundary with application-wide activation.

The GPUI Menu Bar disclosure measures its content and animates the visible row height and the surrounding list together. The native host reserves room for the expanded content while the disclosure is moving and anchors the panel to the status item. The animation can retarget from its displayed height and respects reduced motion.

Keyboard navigation scrolls the account list to show the focused summary or Reset Card. If the summary scrolls out of view, the confirmation above the card identifies the account and the expiry. It leaves the card in place so a second key press confirms the same target. Escape closes an open status explanation first. If no explanation is open, Escape cancels a pending confirmation even after focus moves. In Accounts settings, this cancellation keeps the settings window open.

See [Accounts and routing](../operations/accounts-and-routing.md) and [Reset Cards](../operations/reset-cards.md) for row actions and independent account details.

## Reading and input

A live call remains bound to its original conversation while the user browses another conversation or starts a new one. The background call bar identifies that owner and supplies Return, Mute and End controls. The other conversation keeps its own editor and draft.

Markdown renders native text, code, lists, and links. Text selection and clipboard operations are read-only. One rendered message shares a selection document across its text blocks. This does not create a selection spanning all messages. Copy controls show short success feedback. Duration and abbreviated token counts remain together at the end of each answer; hovering this row shows detailed usage without changing transcript height.

The history rail follows the reading position. Expanding collaboration exchanges preserves the selected chat and draft. A centered jump-to-latest control represents ongoing work while the user reads older messages. Input controls expose attachments, delivery policy, model/effort, microphone, and live voice without moving execution authority into the UI.

## State and errors

Closing a desktop window leaves the local service running. For maintenance, the service handles SIGTERM and SIGINT even when the macOS desktop launcher blocked those signals. The next client can reconnect to the same service identity after restart.

Nonblocking conversation feedback and recovery actions share one band above the composer. A send restriction keeps the normal input bar, locks the editor and centers the shared status inside it. The draft stays saved internally and returns to the editor after recovery; it is not repeated below the error. Errors and quoted passages do not occupy the composer toolbar. Archive status and Unarchive also stay inside the disabled input bar without another notice above it. Parent-managed native chats offer Open parent; Retry is reserved for a failed native connection.

Archive is a normal read-only state. Archived and the short explanation Unarchive to send messages appear inside the disabled input bar, with Unarchive on the right. Read-only notices use a short state followed by one plain sentence about its effect or next action; the explanation wraps when necessary. Background archive-read failures preserve the last confirmed state. A restore failure replaces the ordinary explanation with its actual feedback.

A failed send stays beside its own message in the scrolling transcript, with Not sent and an available Resend action. It does not become a conversation-wide error or a second input panel. App-wide notices go to the notification center; field and operation failures stay beside their owning control.

## Consistent status presentation

GPUI uses the shared `ui_feedback` presentation for account problems and operation notices. Persistent and animated local feedback share a compact inset row, with a quiet tone fill, icon and explicit wording. Text, icons and recovery actions align vertically at the center. Titles and explanations flow together. Login-item and system-sleep recovery buttons stay in the affected feedback row. Account problems appear beside the affected account without requiring a popup. Menu Bar uses a compact status icon. Select it to read the explanation. Closing the popover preserves the underlying condition. A change to the message or removal of the account closes an obsolete popover.

Keep the reset icon in the same position when the number of cards changes, including when no cards remain. Use **Reset** in Menu Bar and **Reset cards** in Accounts. A fixed label and uniform date padding keep the first date in place when the second of two visible cards expires or is used.

After confirmation, show the status inside the selected Reset Card. Keep the same outline, size, padding and date font for one or more cards. The status cannot accept another click. Keep the dates in their original order until the receipt expires. Only the current inventory can enable a card. Reserve the width of the longest status label so the checkmark replaces the spinner at the same point and the text starts in the same column. In a paged menu, reveal the selected status once so the user can still browse. Menu Bar and Accounts share the same scroll behavior. If a new result falls below the visible dates, scroll just enough to show it. Let the user scroll away after it appears. Align a warning icon with the first line of its explanation.

Place nonblocking conversation feedback and recovery in the band above the composer, field and operation failures beside their control, and app-wide events in the notification center. Keep send restrictions and archive status inside the disabled composer. History retry and summary notices reuse the shared inline feedback component. Use the shared status text and button styles. A whole-page startup failure uses the same status row when no workspace is available. Keep the native menu-bar counterpart compact.

The GPUI notification center orders errors before warnings and information when it selects the bell and badge color. Its status rows use the same feedback component. A notification can be dismissed or cleared from that presentation; this does not remove its underlying source condition. Native feedback popovers close without clearing their source. These are separate interactions.

## UI wording and punctuation

Use short, direct action or status labels. Do not add a status sentence below an account to repeat its warning icon. Use an ellipsis only for an ongoing operation such as `Loading activity…`. Use complete sentences and normal punctuation for explanations in notifications, popovers and hover text.

Keep each label about one user need. Account warning popovers state what happened and the useful next action. Do not append storage labels to an error or join unrelated messages with a bullet. Describe what happened and the next useful action in plain language. Keep internal error variant names and credential-refresh mechanics out of user-facing account explanations.

Use **Fork** for conversation actions in lists, locked conversations and provider recovery. Keep source boundaries, destination providers and no-send explanations beside the action; keep the button label short. Use **Side chat** for an attached conversation and **Side chats** for its list. Native protocol identifiers and Git branch terminology keep their existing names.

Fork, Retry and Unarchive use the same bordered `settings_button` base, including height, padding, radius and interaction feedback. Status text wraps within the conversation rail; an inline title and its explanation flow as one text block. Clicking Fork starts creation after source preparation, with no second confirmation or Cancel control. Conversation progress and recovery use the band above the composer. Creation sends no message.

Reserve `arrow.triangle.branch` for Fork. The account switch uses `arrow.left.arrow.right` in Settings and Menu Bar. New local Agent records use `(Fork)` or `(Side chat)` as identity suffixes. Native conversation topics update separately. The source tab is **Main**, or **Assistant** for the built-in Assistant. Eligible conversations use the same **+** button to open a Side chat. Side chat tabs use the current topic, with numbered names until a title is available.

## Verification

The [Assistant lifecycle](../decisions/assistant-lifecycle.md) keeps one personal Agent. First use records its identity atomically. Personal tools and RAGFlow Memory follow this identity. Work retains saved teams, Project Lead selection and pending-context feedback. Source-linked history survives a context transition.

RAGFlow is an optional component with Install, Update, Uninstall and complete installed version readback. A reviewed update uses the exact platform image from the migration review. The image runs its own startup and database migrations against the retained volumes. It shares lifecycle buttons, busy state and inline feedback with the other components. Install checks the running Docker-compatible engine and Compose, then prepares RAGFlow, Infinity and the private account. Missing prerequisites use the shared notice; the App does not install or launch a container runtime. Successful installation opens model setup when no models are saved. Expand RAGFlow and select Set up models or Edit to enter one Base URL, an optional API key, an extraction model ID and an embedding model ID. Both models use that shared OpenAI-compatible connection. Save verifies the choices and initializes dedicated Memory without sending chat content. New Memory connections enable automatic learning from completed Assistant dialogue. The Automatic learning switch can stop future learning; existing saved choices remain unchanged on update.

Navigation fixtures cover pinning without changing the active draft, independent Chat and Project draft reuse, two-click delete cancellation, fixed 28-point spacing, complete available topic rendering, hover expansion from the 40-point rail, immediate close on departure and command selection without chat submission. The hover check verifies fixed leading marks and section disclosure without persistent expansion. A detached-window action test verifies that Settings opens through the main Shell without changing the conversation. Use GPUI tests in `agent_navigation_sidebar_tests.rs`, `agent_command_palette.rs`, `shell.rs`, `agent_workspace_size.rs`, `agent_workspace.rs`, `agent_activity.rs`, `agent_markdown.rs`, `agent_archive.rs` and `settings_surface.rs`. Real macOS acceptance must also check focus, typing, scrolling, panel transitions, and transparency in the signed app. A white or missing automation screenshot alone is not evidence that the user sees a blank window.

The sidebar motion fixture checks intermediate closing and reopening frames, a reversal, fixed command bounds and leading marks, and the settled compact layout. The opt-in `DECODEX_FRAME_TRACE` report records the moving sidebar width beside its content-canvas width. Frame construction and submission timing do not prove GPU completion, display scanout or subjective motion quality.

Shared pointer-intent fixtures cover brief crossings, unchanged dwell during internal movement, close cancellation on reentry, stale exit ordering and explicit cancellation. Sidebar and island fixtures exercise these rules through pointer events, including native-style pointer exit and click pinning. Response-statistics fixtures preserve a preview when the pointer moves between its trigger and details in either callback order.

The disabled idle-overlay fixture checks that repeated renders do not start an interaction-animation window. Closed-state reconciliation must not renew finite user motion as continuous background activity.

The Work portfolio fixtures check Project grouping, scoped evidence, source-bound detail loading, global reviewer controls and explicit limits. The collaboration fixtures check cross-chat visibility, expansion without draft changes, participant location and the distinction between recorded messages, tool completion and context references. These checks do not replace signed-app interaction acceptance.

Check the first and subsequent openings of the menu on macOS. Verify that the foreground app and hidden workspace do not change. Check the top edge of the panel during resizing. The GPUI tests in `menubar_panel/rows.rs` check how adjacent rows move when a disclosure opens or reverses. The `account_feedback` tests check the explanation beside the affected account and the retention of account state.

See [Conversation presentation and motion](conversation-presentation.md), [Agent coordination](chief-coordination.md) and [Commands and validation](../operations/commands-and-validation.md).

## Retained presentation and drafts

The composer preserves current editable input. Submitted messages retain their own delivery state and exact retry payload; there is no recovered-copy manager. Rich Markdown retains math, Mermaid, weather and source-copy presentation without replacing native execution. The embedded MCP HTML viewer is retired. Ordinary tools and native form prompts remain available. See [conversations](../workflows/conversations-and-recovery.md), [tools](../integrations/tools-plugins-and-apps.md) and [acceptance boundaries](../testing/upstream-acceptance-boundaries.md).

Each open desktop window keeps the conversation it selected. When another client saves a draft, reconciliation updates the editors under their conversation IDs. It keeps the current window on its conversation and keeps pending command receipts with their original owner. A cold start can use the saved selection. If the selected chat disappears, normal navigation restores the next editor and its own draft.

The RAGFlow status light distinguishes service installation from Assistant Memory configuration even when collapsed. The saved view aligns the Base URL, model IDs and API key status without showing the key. Edit remains available after Save. The four-field editor places the shared connection above the two model IDs. Empty required values disable Save; explicit submission validates complete input. Editing clears the old editor error. A blank key retains the saved extraction connection key only while its Base URL is unchanged. Collapse retains unsaved input. Cancel discards the draft and error and returns to the saved summary while the component stays expanded. API compatibility, model roles and native-memory consequences remain visible.

Reset Memory first shows an inline confirmation bound to the exact reviewed Memory. Confirming removes only that managed Memory through the native RAGFlow API and initializes an empty replacement with the saved model choices. It retains chat history, model settings, credentials, knowledge selections and service volumes, and preserves the current automatic-learning choice. The replacement starts a new export boundary, so earlier conversations are not replayed. A failed replacement leaves no deleted Memory identity in the private receipt and directs the user to Edit and Save. This is a logical Memory reset, not in-place reindexing or a physical storage-erasure guarantee. The App does not replay old conversations or modify another Memory or an external system.

RAGFlow setup uses the current local service profile and personal Assistant. Profile or runtime changes clear its temporary presentation state while preserving the ordinary chat draft. The component's generated credentials and raw scope IDs are not UI fields. Setup progress and failures use shared inline feedback beside the component. See [Runtime architecture](runtime-architecture.md) for process, storage and native-memory ownership.

Component status lights use the existing component owners and the theme’s semantic success, warning, information, error and muted tones. Ready means Codex is ready, EGM is enabled, or Research is connected with its tools enabled. RAGFlow requires both a responding service API and configured Memory for Ready. Warning marks disabled or incomplete setup, information marks operations, error marks failures or an unavailable service, and muted marks unchecked or absent components. Tooltips and accessibility labels state the meaning. RAGFlow checks its public version API in the background on initial inspection and Components entry, with a three-second limit; passive reads retain the previous light without adding loading rows.

Focused workspace regressions check fixed navigation priority, automatic collapse and restoration, the full-height preview and Archived footer, ordinary sidebar material, stable conversation geometry, interrupted closing, and complete composer controls below pinned floating panels at the 480 by 360 minimum size. Glass-style tests cover inherited window changes and explicit overlay overrides. The display-backed `DECODEX_VISUAL_NATIVE_COMPOSER` probe resizes a real AppKit input bar and toggles the right panel with isolated draft storage. Adding `DECODEX_VISUAL_NATIVE_NAVIGATION` exercises the shared hover entry and departure path. Its trace records viewport, foreground, drawable and mask geometry. These source checks remain separate from installed-app visual acceptance.
