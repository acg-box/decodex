---
type: Reference
title: "Desktop workspace and native glass"
description: "NSH presentation, macOS layout, panel motion, and parity checks for the Decodex desktop."
tags: [decodex, architecture, desktop, presentation]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T08:57:47.943Z
sources:
  - id: openwiki-source-33ae8d32cc179d343274671d
    resource: repo://apps/decodex-cli/src/service.rs
  - id: openwiki-source-d068f53533c6de1d60fc61fd
    resource: repo://apps/decodex-cli/tests/signal_shutdown.rs
  - id: openwiki-source-1c26d6a6c6ca0bf8e6f81960
    resource: repo://apps/decodex-client/examples/workspace.rs
  - id: openwiki-source-660e888c9c52a31c6c8dcd72
    resource: repo://apps/decodex-client/src/accounts.rs
  - id: openwiki-source-7c6f8b66f25c1483741cc782
    resource: repo://apps/decodex-client/src/accounts/cards.rs
  - id: openwiki-source-206304a6393cfea6baea6483
    resource: repo://apps/decodex-client/src/accounts/cards/strip.rs
  - id: openwiki-source-57d10841f5fb36da579b15f7
    resource: repo://apps/decodex-client/src/attention.rs
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-83ec449c0e162568cb3c7a59
    resource: repo://apps/decodex-client/src/cloudlet/motion.rs
  - id: openwiki-source-b98e10ae5c2d9259a73a5f92
    resource: repo://apps/decodex-client/src/cloudlet/portrait.rs
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-44aa55887b54590ecc5f8adc
    resource: repo://apps/decodex-client/src/composer/attachments.rs
  - id: openwiki-source-02d3ae9f81df3d07c13f659c
    resource: repo://apps/decodex-client/src/composer/creation_defaults.rs
  - id: openwiki-source-85bda217d74cf8d41aad24cc
    resource: repo://apps/decodex-client/src/composer/options.rs
  - id: openwiki-source-a90e716cf31a48de270bbf04
    resource: repo://apps/decodex-client/src/composer/typeahead.rs
  - id: openwiki-source-7569f1e88ffea82b376e4fbf
    resource: repo://apps/decodex-client/src/composer/welcome.rs
  - id: openwiki-source-089416ff3a3d14ee079fa032
    resource: repo://apps/decodex-client/src/drafts.rs
  - id: openwiki-source-a303e583deb226f4fb761e85
    resource: repo://apps/decodex-client/src/islands/progress.rs
  - id: openwiki-source-6cd357ac4689faa2d8166501
    resource: repo://apps/decodex-client/src/islands/status.rs
  - id: openwiki-source-759b817b68ad8f0d1eb964b7
    resource: repo://apps/decodex-client/src/islands/status/delivery.rs
  - id: openwiki-source-350ef4e07d325550f8ed30ac
    resource: repo://apps/decodex-client/src/islands/work.rs
  - id: openwiki-source-82eabf80f5f4afad5a926220
    resource: repo://apps/decodex-client/src/main.rs
  - id: openwiki-source-11b45efed81072ca9b970974
    resource: repo://apps/decodex-client/src/menu.rs
  - id: openwiki-source-f21273b83aef6dc615d7972b
    resource: repo://apps/decodex-client/src/menu/status_item.rs
  - id: openwiki-source-6b21da5bb6efaf63c2d410b5
    resource: repo://apps/decodex-client/src/motion.rs
  - id: openwiki-source-66b800d93c5373e8e2dd2b23
    resource: repo://apps/decodex-client/src/requests.rs
  - id: openwiki-source-0065b7ba52ef388a466ae5a2
    resource: repo://apps/decodex-client/src/settings.rs
  - id: openwiki-source-db677a1a49d79aa582cd4f1f
    resource: repo://apps/decodex-client/src/settings/agents.rs
  - id: openwiki-source-a1a8ee0986fb229c02750b56
    resource: repo://apps/decodex-client/src/settings/appearance.rs
  - id: openwiki-source-5943824c572191e1173db2d0
    resource: repo://apps/decodex-client/src/settings/diagnostics.rs
  - id: openwiki-source-1331fe651a07e4582a41e69c
    resource: repo://apps/decodex-client/src/settings/general.rs
  - id: openwiki-source-ca3614b6b603cc3c5850241e
    resource: repo://apps/decodex-client/src/sidebar.rs
  - id: openwiki-source-abcfa996db5a60002b69a90e
    resource: repo://apps/decodex-client/src/sidebar/actions.rs
  - id: openwiki-source-05eb595a839994bf42b19d37
    resource: repo://apps/decodex-client/src/sidebar/model.rs
  - id: openwiki-source-917798e768ff58f17ff9484f
    resource: repo://apps/decodex-client/src/sidebar/rail.rs
  - id: openwiki-source-388832889562de53e30a3c5e
    resource: repo://apps/decodex-client/src/sidebar/search.rs
  - id: openwiki-source-a4b7524ecc57db986532a03a
    resource: repo://apps/decodex-client/src/sidebar/search/messages.rs
  - id: openwiki-source-802da11858733f8575cc8ecf
    resource: repo://apps/decodex-client/src/startup.rs
  - id: openwiki-source-35e85a1805673e76fe8570af
    resource: repo://apps/decodex-client/src/tabs.rs
  - id: openwiki-source-b612240c578d83d4a35efbc3
    resource: repo://apps/decodex-client/src/tabs/edits.rs
  - id: openwiki-source-b76d5e856dde6839194b9f78
    resource: repo://apps/decodex-client/src/tabs/find.rs
  - id: openwiki-source-633426c21cddfc21a460d82c
    resource: repo://apps/decodex-client/src/tabs/options.rs
  - id: openwiki-source-6783c8d63e108129564421e4
    resource: repo://apps/decodex-client/src/tabs/transcript.rs
  - id: openwiki-source-8e87f3d266951e874ea0e094
    resource: repo://apps/decodex-client/src/timeline.rs
  - id: openwiki-source-f9c6906c95f70fcf230237eb
    resource: repo://apps/decodex-client/src/timeline/pacing.rs
  - id: openwiki-source-adbdf2b821428f511bc84beb
    resource: repo://apps/decodex-client/src/timeline/pages.rs
  - id: openwiki-source-6d566beb651dcc5e503d72fd
    resource: repo://apps/decodex-client/src/timeline/reveal.rs
  - id: openwiki-source-cfabe04ed4c32f00297645db
    resource: repo://apps/decodex-client/src/timeline/transition.rs
  - id: openwiki-source-471604eaa6ea219a765af16a
    resource: repo://apps/decodex-client/src/work.rs
  - id: openwiki-source-158b4da4b910f6b084cab207
    resource: repo://apps/decodex-client/src/work/drafts.rs
  - id: openwiki-source-7c62754dd8954a85c75c4d47
    resource: repo://apps/decodex-client/src/work/evidence.rs
  - id: openwiki-source-2c3d8796cca8357bf6d0be34
    resource: repo://apps/decodex-client/src/work/exchanges.rs
  - id: openwiki-source-e4a47fe3dc5e0a337002a867
    resource: repo://apps/decodex-client/src/work/feedback.rs
  - id: openwiki-source-28aeae6362f62ed0a6720dbe
    resource: repo://apps/decodex-client/src/work/files.rs
  - id: openwiki-source-8811e47b715d35f9ee4cea9d
    resource: repo://apps/decodex-client/src/work/inputs.rs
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
  - id: openwiki-source-7846d0d33dc64e48f7eae691
    resource: repo://apps/decodex-client/src/work/overview/flow.rs
  - id: openwiki-source-23291ec1d6fd44bed7d670fd
    resource: repo://apps/decodex-client/src/work/overview/flow/layout.rs
  - id: openwiki-source-86484951f673922b6bf72d8a
    resource: repo://apps/decodex-client/src/work/overview/inspector.rs
  - id: openwiki-source-2707db6496b2eb13039d5a41
    resource: repo://apps/decodex-client/src/work/overview/plans.rs
  - id: openwiki-source-8a460625c5629bcdcf173026
    resource: repo://apps/decodex-client/src/work/overview/tasks.rs
  - id: openwiki-source-6de6a0e6f206034e40aaa90f
    resource: repo://apps/decodex-client/src/work/overview/tests.rs
  - id: openwiki-source-856cc38e5af1c91d769074b2
    resource: repo://apps/decodex-client/src/work/projects.rs
  - id: openwiki-source-69ba46c538946493545e3d8e
    resource: repo://apps/decodex-client/src/work/relations.rs
  - id: openwiki-source-e8019af4119369e103f60e31
    resource: repo://apps/decodex-client/src/work/relations/card.rs
  - id: openwiki-source-efd36d51d8ea105486b0b857
    resource: repo://apps/decodex-client/src/work/relations/controls.rs
  - id: openwiki-source-d3150ae619c8c781abd42785
    resource: repo://apps/decodex-client/src/work/relations/data.rs
  - id: openwiki-source-966c6f45ebfd665507e5d3e7
    resource: repo://apps/decodex-client/src/work/relations/links.rs
  - id: openwiki-source-fe484c91671dfa1f398a9464
    resource: repo://apps/decodex-client/src/work/relations/paint.rs
  - id: openwiki-source-64e4d277e427e27f51ec8bd2
    resource: repo://apps/decodex-client/src/work/relations/paint/animation.rs
  - id: openwiki-source-199e00786e2c26fc264555d2
    resource: repo://apps/decodex-client/src/work/relations/paint/connections.rs
  - id: openwiki-source-5d44ed29e7888587b4195dfe
    resource: repo://apps/decodex-client/src/work/relations/routing.rs
  - id: openwiki-source-ff8a789414eb0a20a4031ce6
    resource: repo://apps/decodex-client/src/work/relations/scene.rs
  - id: openwiki-source-b4ed5751d63cafcaf979a896
    resource: repo://apps/decodex-client/src/work/relations/scene/tests.rs
  - id: openwiki-source-db2c9154b87902c3676d646d
    resource: repo://apps/decodex-client/src/work/relations/usage.rs
  - id: openwiki-source-49b48f654b16080350348cbe
    resource: repo://apps/decodex-client/src/work/reply.rs
  - id: openwiki-source-d4e968c1024860db46d0974a
    resource: repo://apps/decodex-client/src/work/review.rs
  - id: openwiki-source-d569fad38b6d7da93f10dc87
    resource: repo://apps/decodex-client/src/workspace.rs
  - id: openwiki-source-efbd36cf173e77c20577450e
    resource: repo://apps/decodex-client/src/workspace/benchmark/scenario.rs
  - id: openwiki-source-c6e0e4cd68ea12207ac54b8a
    resource: repo://apps/decodex-client/src/workspace/panes.rs
  - id: openwiki-source-73f595b823cac4a4e385d430
    resource: repo://apps/decodex-client/tests/display_channel.rs
  - id: openwiki-source-dd3d9c6f06aeda0d6934e766
    resource: repo://apps/decodex-components/src/ragflow_service.rs
  - id: openwiki-source-090c30130d4bfcb9a9ac4da2
    resource: repo://build-support/crossbeam-channel/src/lib.rs
  - id: openwiki-source-16e6e7418602542c69565bde
    resource: repo://Cargo.lock
  - id: openwiki-source-651d1fb6c9e49916a916ab51
    resource: repo://Cargo.toml
  - id: openwiki-source-1c2ecfac0f433f6e46166af8
    resource: repo://packages/decodex-codex/src/app_server_client/projects.rs
  - id: openwiki-source-754d0a08f4f12589ecd28830
    resource: repo://packages/decodex-core/src/work/overview.rs
  - id: openwiki-source-27c380ffa96297c997395f7f
    resource: repo://packages/decodex-database/src/agent_process.rs
  - id: openwiki-source-acb133cd8b5926d77e886f41
    resource: repo://packages/decodex-database/src/agent_process/tests/restoration.rs
  - id: openwiki-source-f972ffa27e4fac2eb6855b7b
    resource: repo://packages/decodex-database/src/works/tests/plans.rs
  - id: openwiki-source-907d15be833b4734e666df7b
    resource: repo://packages/decodex-runtime/src/agent/archive.rs
  - id: openwiki-source-af469946de62b479b7907c3f
    resource: repo://packages/decodex-runtime/src/application_deliveries.rs
  - id: openwiki-source-4d3e4443ee68cc3e0edfd151
    resource: repo://scripts/macos/benchmark.py
generated: { by: "codex", at: "2027-01-02T08:57:47.943Z" }
---

# Desktop workspace and native glass

The macOS client uses the Rust NSH API and its AppKit backend. One application owns the workspace and the menu bar. See the [client decision and release criteria](../decisions/product-direction.md#client-architecture-and-macos-cutover) before changing a visible surface.

## Information hierarchy

Open [Assistant](../decisions/assistant-lifecycle.md#start-with-the-assistant-and-continue-in-place) for personal requests. **Automations** remains available below it. Select **Search** above the Assistant to open **Search and commands**. The compact rail shows its magnifying glass. The compose icon for **New chat** stays in the title bar. Pinned, Projects and Chats share the scrolling directory. Keep the Assistant in its own row, including when its underlying conversation has a title or a pin. Codex conversations and Archived stay below it. A single conversation shows its title. Side chats add tabs when you open them.

Two chats can have the same title. To help you select the correct one, the sidebar, search results, single chat header and reference picker show the existing Dock number before each matching title. For example, you can select **A2 Museum visit**. The number is a display aid. It does not change the native title or the reference. The number disappears when the title is unique again.

To give the current agent responsibility for an existing Codex chat, select **Conversation settings → Assign a Codex chat to this agent…**. The action appears only for eligible agents. For a read-only reference, select **+ → Reference chat…** in the draft.

Use Command-K to search titles and commands. Select **Search chat messages** to look for words in the saved messages of available chats. Typing a query keeps the search local until you select that action. Message search includes available personal, independent and project conversations. Find earlier personal conversations by title. The Assistant symbol identifies personal chats in the results. Selecting a result opens that conversation in **Assistant**. Search the archive separately. The client checks up to 24 conversations at a time with at most four native reads in flight. It shows one match per chat. Codex returns matches in time order. The preview and the opening position use the last matching message in the first page. This favors revisions without reading every page of every chat. Search older chats or retry incomplete reads as needed.

Press Command-B to open the right sidebar. In a chat, **Overview** shows work that needs your attention, agent activity, cited files and a **Chat outline** when available. Select a file to inspect its actions. The reader opens the file only when you request it. Select an outline entry to jump to that exchange. The highlighted question determines which reply you can quote or save. The arrows change the outline page without moving the conversation.

Open the **Overview** title menu for **All tasks**, **Task map** or **Project tasks** when you have a project. You can also use **View → All tasks** or Command-K. Select a task in the list to inspect it in the open sidebar. If the sidebar is closed, the same action opens the full record. A preview lets you check a result without leaving chat. Open the record for its full evidence or history. If only one comparison is due, its form opens directly. Select **Show original evidence** to check the earlier finding.

In Assistant and a new chat outside a project, **Chat activity** includes up to three recent unread chats after the active items. Open a chat directly from the row. The client uses the existing Codex read state and keeps questions in **Needs you**. Omit a chat from **Active chats** while its question is visible, even when the agent can continue working. Use the chat title for a provisional agent so the notification and the chat list identify the same conversation. Keep a collaborator’s chosen name. **Replied** requires a completed turn with a reply in the recent delivery records. The same records identify a failure or interruption. If no result is available, **Unread** describes only the Codex read state. In the expanded chat list, **Reply** or **Review** replaces the time when input is pending.

In Assistant, the overview covers the local user’s tasks. In a project, it follows the project. A child conversation uses its manager or parent to find the scope. Other chats use their owner. Changing the project filter in the task list resets the selection and page. The user’s global view grants no extra access to the Assistant.

### Decisions and deliveries

**Needs you** shows the next request for each chat, task questions, input checks and due reviews. Select a chat request to open its original conversation. A blocking request takes priority. For one current task question, select the row in the sidebar or the bell, or select **Answer task question** in the owner chat. **Your answer** has a separate draft. [Choose whether to continue the task](../workflows/work-review-and-reuse.md#start-with-a-goal). The original chat draft returns after submission. **Back to draft** or Escape keeps an unfinished answer while you work in this session. If the chat already needs a response or a task has several open questions, use the task record. Select **Review plan** to read the proposal before you save or start it.

If the current scope omits decisions, use **All pending**. The bell also offers **View all pending items**. This opens the sidebar in a chat. In the task list it clears the project, search and status filters for that visit. The saved filter stays intact. The count stops at **99+**.

**Completed** shows up to three accepted results per page. Use **Show all** for the rest. Select a result for the evidence, limits and dependencies. An incomplete record cannot rule out a dependency. **Awaiting assessment**, **Waiting** and **Agent activity** have separate sections. A completed turn alone cannot add a delivery.

The bell shows requests before status updates. The icon keeps the highest alert level. The trash button clears visible reminders and leaves requests open. The × on a row dismisses that reminder. The × in the header closes the panel. Account and connection errors remain selectable.

The bell counts visible notifications. **View all pending items** shows the outstanding total even after you clear notifications. Hover over the link or use accessibility help to check how many items have no reminder. At **99+**, the link omits the exact difference. For example, a restored question about the tide station can require a reply without producing a new reminder. See the [local check](../operations/commands-and-validation.md#check-decisions-and-notifications).

Select the slashed bell to turn **Quiet mode** on or off. You can also use **Settings → General → Notifications**. A slash on the title-bar bell means that Quiet mode is on. It hides optional reminders and keeps approvals, blocking requests and errors visible. During typing or text composition, the client holds new optional reminders until composition ends and editing has paused for 1.5 seconds. Only current items appear. See the [attention policy](../decisions/product-direction.md#protect-the-users-attention).

### Agents and the task map

Press Command-J for **Agents**. The Dock shows animated agents, even when you have saved goals. Select one to inspect it without changing your chat. Select a native agent in the task list above the composer to open its graph at 100% zoom. This centers the agent once. Subsequent pans and zooms stay under your control. Double-click a conversation node or choose **Open conversation** to switch chats. A task without tabs shows its agent number and name in the conversation header when the number is available. Drag an actor to move it. Drag empty space to pan.

Open **Overview → Task map** to see required inputs, parallel tasks and independent goals. If there are no dependencies between the visible tasks, the map says so. It warns when links extend beyond the view. References appear in details and cannot block a task. The map uses vertical space in narrow windows. On a shared map, a card gives the project name priority over the date.

Use the title menu to switch between **List** and **Map** without moving the toolbar. Search opens the list. Escape returns to the previous view. Both views keep expanded groups on the same page. The list also keeps the reading position. A saved plan has its own map. **Assigned** confirms an assignment. Use **Agent activity** to check execution. A prerequisite or pause can still delay it.

A dotted line in **Links** shows an unfinished prerequisite. The arrow points to the task that needs it. Select a connection to inspect its direction and records. Open **Agent messages** for requests and exchanges. **No exchanges yet** applies to that list. Use **Show latest reply** to read a child’s latest answer separately from its earlier messages. See [Agent coordination](chief-coordination.md).

Use **Frame agents** to fit the graph. Switching between Tree, Radial and Grouped fits the agents into the Dock and restores any positions you set in that layout and view. Select an agent and use **Reset zoom to 100%** to center it. **Frame agents** returns to the whole graph. Both actions use the main canvas. In a narrow Dock, open **Graph options** for layout choices. **Show legend** adds a key below the graph. Connections, agents and the legend use the current appearance. Select a label or the nearest visible line to inspect a connection. A label takes priority over a line that crosses it.

Usage is hidden by default. Open **Graph options** to show one recorded metric. A metric without samples is disabled. An agent with no measurement has no counter. The share bar appears only when at least two agents have positive token counts or durations and there is room for it.

The activity indicator uses the current Codex thread total. If the total is missing, it can use a recorded total from a turn in that thread. It excludes entries from a previous Assistant thread. When agents are active and no generation rate is available, the indicator shows the active count. The sidebar keeps the running indicator while an approved Grok contribution is pending. See [chat activity](conversation-presentation.md#progressive-disclosure).

Show **Agent tasks** above the composer when more than one child task is open or one child needs attention or must wait. A single running child already has a step in the conversation. With two running children, the count gives an overview. Expand it to see the assignments. A pending request in this conversation takes priority and uses the input area.

Command-J reopens the split Dock. The Agents graph keeps your zoom and manual placements. The task disclosure above the composer returns to its previous state when the Dock closes. Its height changes with the Dock so the conversation can keep its position during the transition. When the expanded Dock covers the conversation, assistive technologies skip the covered controls and keep the composer accessible.

### Dock drawing and animation

Use the measured viewport and the fitted zoom for the first frame. A large team can open directly as dots. Starting with full portraits would allocate drawing surfaces for a transition the user did not request.

For a stationary camera, NSH retains the parts of each visible portrait. Body and hand movement use translations. A blink redraws the eyes. The [portrait](../../apps/decodex-client/src/cloudlet/portrait.rs) keeps the particle clock fixed when the particles are still. The body, hands and eyes keep their own motion. During continuous zoom, layout motion or a change between dots and portraits, one canvas draws the moving actors. Two display frames without a zoom change end the continuous zoom state. Both paths use the same artwork and actor clocks.

Panning translates a retained view. The client adds a 128-point drawing margin only on an axis that moves. It replaces the view when the camera leaves that area or the zoom or viewport changes. Check small pans, a long drag, zoom reversal and layout changes with the same agents. See [Interface geometry and motion](design-language.md#navigation-and-attention) for caption checks.

### Display timing under load

NSH requests the next display frame for active motion. The engine can receive a frame late if its message queue yields the CPU before it waits. On macOS, the [channel adapter](../../build-support/crossbeam-channel/src/lib.rs) uses Crossbeam `Select` on the same unbounded receiver for blocking waits, including waits with a deadline. NSH still owns the display clock and the animation curves.

The [Cargo patch](../../Cargo.toml) applies to the workspace. Keep the registry patch for `crossbeam-utils` at one exact version. A range can match several registry releases and stop `cargo update` before it resolves other dependencies. Check its consumers when dependencies change. Remove it when the upstream wait no longer yields under load. Run the [channel tests](../../apps/decodex-client/tests/display_channel.rs) and compare callback delays under the same CPU load before removal.

## Material and focus ownership

NSH lays out controls and handles interaction. AppKit provides glass and other visual effects. The main window lets AppKit sample the desktop under Liquid Glass. See [window glass and tint](design-language.md#hover-content-and-surfaces) for the difference between Clear and Regular. The title-bar buttons share the window background. Only the individual buttons show interaction feedback and selection. The input bar uses regular Liquid Glass. The window, [overlays](design-language.md#hover-content-and-surfaces) and menu bar have independent style choices. Use [Appearance > Materials](../workflows/models-and-settings.md#find-the-retained-switches) to set the window tint. Classic Glass can vary the opacity of the effect behind the window, input bar or overlay. Keep controls and text at full opacity.

Settings opens above the retained workspace. Its centered panel has a maximum size of 1000 by 720 points. At normal text size, the navigation column is 176 points wide. It can grow with the font scale, up to 36% of the window width. Keep the labels visible at all window sizes. Activating a category moves keyboard focus to its button. The navigation order is General, Accounts, Models, Agents, Appearance, Shortcuts, Components and Diagnostics. See [model settings](../workflows/models-and-settings.md) for Codex defaults and Grok choices. For apps, plugins and MCP servers, open Conversation connections in the selected chat’s settings. The content column is at most 620 points wide. Accounts and Diagnostics keep their titles above the scrolling area. Diagnostics uses the service report for both the results and the copy action. Escape dismisses the active control or dialog. Closing Settings must preserve the selected conversation and draft.

## Reading and input

The main window has a minimum size of 480 by 360 points. Reserve a 360-point reading area. If the two sidebars cannot fit beside it, navigation temporarily uses the 40-point rail. The overview can narrow to 160 points before it floats. Closing the overview or widening the window restores the preferred layout.

At a width of 854 points, open the Dock and Overview in a chat. Keep the graph, composer and sidebar visible together. Repeat with **Task map** and the right sidebar. At 872 points both full sidebars fit. Check a drag across this boundary and release it before checking the final position. See [Interface geometry and motion](design-language.md).

Center the reading column and composer on the window. Clamp them to the available pane with 16-point side insets. The maximum content width is 880 points. In a 1280-point window with 240-point navigation and no inspector, the column starts at 272. With a compact rail it starts at 200. The Dock must leave room for the measured input and pending requests.

The task list and Command-K use the same service query. Command-K groups matches by destination and can find a task beyond the current page. Select a match for its evidence. For manual setup, choose **New task…** in the task title menu or search for it. Select a question in **Chat outline** to **Quote reply** or **Save as task…** when available. In a record, use **Task actions → Add dependency…** to choose a prerequisite or a reference. See [Review and reuse Work](../workflows/work-review-and-reuse.md).

Use NSH file dialogs for a single file or folder and for transcript export. A message can include both files and folders in one selection. The composer presents an AppKit open panel on the NSH window for this case. Cancel preserves the draft. When the same draft is still active, the composer requests keyboard focus again after either selection or cancellation. Verify [attachment layout](design-language.md#composer-edges) before and after resizing.

## Retained presentation and drafts

Keep rows mounted while the sidebar opens or closes. Each icon or initial has a 28-point slot between two 6-point insets. After an 80 ms hover, a temporary preview covers content without relocating the column. Opening the graph inspector dismisses the preview. A panel travels for 200 ms with quadratic ease-in and ease-out. Reverse from the displayed edge. Preserve the floating material through the last closing frame. Honor reduced motion.

Use the Smooth scrolling setting in Appearance to animate mouse wheel steps. NSH handles precise trackpad motion. The system setting to reduce motion takes precedence.

Use the timeline for live output and saved history. Reveal new output progressively. Expand a tool at its measured height and keep its header in place. Finish the process disclosure and metrics transition together. Do not animate old messages as new output.

Choose a local Markdown or text link to read it above the conversation. The reader accepts UTF-8 text up to 2 MiB. Select text to copy it. If the file is missing, restore it and choose **Try again**. Escape returns to the conversation. See [Open a local file](conversation-presentation.md#open-a-local-file).

Work forms keep unfinished text in memory for the current service session, goal, requirements and form. Return to resume a decision or comparison. A successful receipt clears the submitted text only if it is unchanged. Check the evidence again before confirming. Switching service sessions or quitting the app ends this recovery.

Command-K opens a search field above the retained workspace. The field stays in place as the results change the height of the dialog. Keep the chat draft with its originating conversation or project. When a search shortcut fires, route typing to the new search field. If the native editor still has focus during the transition, use its original selection to separate the search text from the draft. Do not save the search text as a draft. Check a selection next to an emoji, an empty draft and immediate typing after Command-K or Command-F. With a query in Command-K, press Escape once. Check that the palette closes and the original draft stays intact.

Choose **Settings → Agents → Conversations → Default permissions** to change the starting permission for a blank chat or an idle Assistant with no native thread. The shield reflects the new setting immediately. A choice in the composer belongs to that draft, even before you type. The hint identifies it as a draft choice. Changing the default leaves that choice and active native conversations intact.

## Menu focus and account motion

AppKit loads the 22-point template for the menu bar. NSH fits tray icons into 18 points, which reduces the size of this artwork. Only the status item and its context menu need this AppKit integration. NSH owns the account popup and navigation.

The Native Shell 0.12 reopen handler shows the workspace. Close the main window, then reopen the app from the Dock. Only the workspace should appear. In the account popup, each glass card casts its own shadow. Keep the transparent window shadow off. A second shadow traces the card edges and leaves dark lines across the gaps on light backgrounds.

Keep the account header visible when the menu bar roster scrolls. Use the [account routing guide](../operations/accounts-and-routing.md) to check changes to account selection. The service owns credentials and command receipts.

Open the account summary to see its activity and [Reset Cards](../operations/reset-cards.md). Settings can wrap the dates. Menu Bar keeps them in a single row and adds paging controls only on overflow. A partly visible card scrolls into view on the first press. The selected card keeps its position until its result is visible.

## State and errors

Feedback for the current conversation appears above its message field. You can select and copy the message. Changing conversations clears that feedback. If a command fails after you switch, the error goes to the bell so it cannot replace a message in the new conversation.

Open the bell to copy a connection error or retry. Before the first workspace loads, the opening screen also offers **Retry** or **Install Codex App Server**. For a usage limit, see [Account routing and recovery](../operations/accounts-and-routing.md). Isolate test profiles from the installed app. An explicit profile does not start the bundled helper.

Service behavior still applies to desktop actions. An idle, exactly bound conversation can use a ready host for its account after the old host exits. Project removal verifies absence with the native project read before local cleanup. The service unblocks SIGINT and SIGTERM for orderly shutdown. A managed RAGFlow update pins the platform manifest and retains data volumes when it starts the image with its default entry point.

## Verification

Use the [Mac performance comparison](../operations/commands-and-validation.md#compare-mac-client-performance) to track scroll response, CPU time and memory with the same saved conversation.

Run the client tests and the [packaging checks](../quickstart.md#build-and-evidence). The temporary workspace example supplies saved and running chats without a real login. Use its `--steps` option to compare activity during a turn and after reload. Use `--reports` for document reading and `--team --exchanges` for multiple records on one relationship. Use matching window bounds, appearance, display scale, focus and content for comparison. Check compact, pinned and floating states, a direction change during motion, a growing draft, a search during editing, Settings dismissal and a narrow window. Inspect moving edges in a recording as well as the final frame. This procedure does not certify live Codex, audio or complete visual parity.
