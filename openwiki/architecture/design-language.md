---
type: Architecture
title: Interface geometry and motion
description: Reusable layout, activity-island motion, reading spacing and theme rules for the native Decodex desktop.
tags: [desktop, design, motion, layout]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T04:29:40.265Z
sources:
  - id: openwiki-source-8037e2358a2c4f9b2c722a11
    resource: repo://AGENTS.md
  - id: openwiki-source-660e888c9c52a31c6c8dcd72
    resource: repo://apps/decodex-client/src/accounts.rs
  - id: openwiki-source-7c6f8b66f25c1483741cc782
    resource: repo://apps/decodex-client/src/accounts/cards.rs
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-de14c6c71c4b00022d360313
    resource: repo://apps/decodex-client/src/cloudlet.rs
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-44aa55887b54590ecc5f8adc
    resource: repo://apps/decodex-client/src/composer/attachments.rs
  - id: openwiki-source-85bda217d74cf8d41aad24cc
    resource: repo://apps/decodex-client/src/composer/options.rs
  - id: openwiki-source-712aec84cbf36be653d4f0ee
    resource: repo://apps/decodex-client/src/composer/suggestions.rs
  - id: openwiki-source-b1483c83d4b69a58308453be
    resource: repo://apps/decodex-client/src/composer/usage.rs
  - id: openwiki-source-236c61f91ad89fa0ddf3c611
    resource: repo://apps/decodex-client/src/composer/voice/controls.rs
  - id: openwiki-source-7569f1e88ffea82b376e4fbf
    resource: repo://apps/decodex-client/src/composer/welcome.rs
  - id: openwiki-source-4282baf18968f8dfc97eaa61
    resource: repo://apps/decodex-client/src/islands.rs
  - id: openwiki-source-56274e1a5607c9009f4917f4
    resource: repo://apps/decodex-client/src/islands/geometry.rs
  - id: openwiki-source-0124e22879e455c3b6105a56
    resource: repo://apps/decodex-client/src/islands/performance.rs
  - id: openwiki-source-6cd357ac4689faa2d8166501
    resource: repo://apps/decodex-client/src/islands/status.rs
  - id: openwiki-source-6b21da5bb6efaf63c2d410b5
    resource: repo://apps/decodex-client/src/motion.rs
  - id: openwiki-source-142f8245041ba625eba74f6f
    resource: repo://apps/decodex-client/src/option_keys.rs
  - id: openwiki-source-51a14bd446758b265b124f59
    resource: repo://apps/decodex-client/src/overlay.rs
  - id: openwiki-source-c4be380216954ee5555c7ba3
    resource: repo://apps/decodex-client/src/requests/approvals.rs
  - id: openwiki-source-c39bbbd2617b04dd08293242
    resource: repo://apps/decodex-client/src/requests/recovery.rs
  - id: openwiki-source-e3755e6113e0bf0d940de34a
    resource: repo://apps/decodex-client/src/requests/tests.rs
  - id: openwiki-source-0065b7ba52ef388a466ae5a2
    resource: repo://apps/decodex-client/src/settings.rs
  - id: openwiki-source-db677a1a49d79aa582cd4f1f
    resource: repo://apps/decodex-client/src/settings/agents.rs
  - id: openwiki-source-a1a8ee0986fb229c02750b56
    resource: repo://apps/decodex-client/src/settings/appearance.rs
  - id: openwiki-source-d81805de468792c1733d318c
    resource: repo://apps/decodex-client/src/settings/colors.rs
  - id: openwiki-source-1331fe651a07e4582a41e69c
    resource: repo://apps/decodex-client/src/settings/general.rs
  - id: openwiki-source-d2fed90caed277a60a560b62
    resource: repo://apps/decodex-client/src/settings/overlay_tests.rs
  - id: openwiki-source-7c9a04d7fd7bd2ea43bed14c
    resource: repo://apps/decodex-client/src/settings/reasoning.rs
  - id: openwiki-source-ca3614b6b603cc3c5850241e
    resource: repo://apps/decodex-client/src/sidebar.rs
  - id: openwiki-source-abcfa996db5a60002b69a90e
    resource: repo://apps/decodex-client/src/sidebar/actions.rs
  - id: openwiki-source-8e23de0b196b0ddabd529832
    resource: repo://apps/decodex-client/src/sidebar/catalog.rs
  - id: openwiki-source-4e0b0cb63b5a53af88a53255
    resource: repo://apps/decodex-client/src/sidebar/catalog/page.rs
  - id: openwiki-source-717ca59cd027f7ba791af063
    resource: repo://apps/decodex-client/src/sidebar/layout_tests.rs
  - id: openwiki-source-05eb595a839994bf42b19d37
    resource: repo://apps/decodex-client/src/sidebar/model.rs
  - id: openwiki-source-316542b39c515329c420149e
    resource: repo://apps/decodex-client/src/sidebar/options.rs
  - id: openwiki-source-917798e768ff58f17ff9484f
    resource: repo://apps/decodex-client/src/sidebar/rail.rs
  - id: openwiki-source-388832889562de53e30a3c5e
    resource: repo://apps/decodex-client/src/sidebar/search.rs
  - id: openwiki-source-8e87f3d266951e874ea0e094
    resource: repo://apps/decodex-client/src/timeline.rs
  - id: openwiki-source-3bb4965dc3909b76a20a0abe
    resource: repo://apps/decodex-client/src/timeline/call.rs
  - id: openwiki-source-50df2bd2763e6d30f1a5eb4b
    resource: repo://apps/decodex-client/src/timeline/delivery.rs
  - id: openwiki-source-b032e47ce96e8ebdaa9da888
    resource: repo://apps/decodex-client/src/timeline/metrics.rs
  - id: openwiki-source-94549f01718b469c9a72b323
    resource: repo://apps/decodex-client/src/timeline/rail.rs
  - id: openwiki-source-added8a8a6668440f9e62256
    resource: repo://apps/decodex-client/src/timeline/tests.rs
  - id: openwiki-source-86484951f673922b6bf72d8a
    resource: repo://apps/decodex-client/src/work/overview/inspector.rs
  - id: openwiki-source-69ba46c538946493545e3d8e
    resource: repo://apps/decodex-client/src/work/relations.rs
  - id: openwiki-source-e8019af4119369e103f60e31
    resource: repo://apps/decodex-client/src/work/relations/card.rs
  - id: openwiki-source-966c6f45ebfd665507e5d3e7
    resource: repo://apps/decodex-client/src/work/relations/links.rs
  - id: openwiki-source-fe484c91671dfa1f398a9464
    resource: repo://apps/decodex-client/src/work/relations/paint.rs
  - id: openwiki-source-5d44ed29e7888587b4195dfe
    resource: repo://apps/decodex-client/src/work/relations/routing.rs
  - id: openwiki-source-ff8a789414eb0a20a4031ce6
    resource: repo://apps/decodex-client/src/work/relations/scene.rs
  - id: openwiki-source-6589bddf4c026fe93831a833
    resource: repo://apps/decodex-client/src/work/relations/scopes.rs
  - id: openwiki-source-d569fad38b6d7da93f10dc87
    resource: repo://apps/decodex-client/src/workspace.rs
  - id: openwiki-source-c6e0e4cd68ea12207ac54b8a
    resource: repo://apps/decodex-client/src/workspace/panes.rs
  - id: openwiki-source-ee0868332494b40c48ce44a0
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_context_tests.rs
  - id: openwiki-source-8fe6f1557e5d45d88b34bd0a
    resource: repo://scripts/macos/generate_workspace_symbols.swift
generated: { by: "codex", at: "2027-01-01T06:41:39.431Z" }
---

# Interface geometry and motion

The macOS client uses one NSH window. Keep the title bar, the reading column and the input area stable while content arrives. Test interruption, reversal and keyboard focus with the same care as the resting layout. [Conversation presentation and motion](conversation-presentation.md) covers the live timeline and the composer.

## Activity islands

Use one 28-point-high capsule in the available center of the title bar. The waveform marks chat activity. When frame rate is enabled, a line chart marks the FPS reading in the same capsule. Separate the groups with 9 points of space. The icons distinguish the readings without a divider or a second button.

Show **Idle** at rest. During activity, measure the plural chat label and allow three digits for the [combined rate](conversation-presentation.md#observed-turn-activity) so a change from 99 to 100 tok/s does not resize the capsule. Give the chat count first priority, then the output rate, then FPS. Move readings that do not fit into the details. Stack names and status when space is short. Let the details scroll within the window.

The FPS line covers the last 16 seconds. Each sample compares presented frames with the display refresh rate at that time. A short recording uses only the corresponding part of the time axis. A still window can report **0 FPS**. Show **— FPS** when NSH has no reading. Explain the time range and idle value on hover.

Use one NSH overlay in the current window. Hover for 80 ms to preview both groups. Leaving cancels a pending preview or closes an unpinned preview. Click the header to pin or close the details. Press Escape or click outside to dismiss them. The overlay handles Escape only while open, so it does not also stop a reply. The 240 ms transition starts from the visible frame. Fade departing fields before shrinking and reveal new ones after making room. Reduce Motion uses the destination immediately. Extend the shared layout and checks for a new reading.

Use tabular digits for chat activity, usage and cost. Roll only the digits that change over 260 ms with NSH. Keep the units, separators and unchanged digits still. Give assistive technology the complete current reading. With Reduce Motion, show the new value immediately. Keep frame rate diagnostics free of digit motion so the measurement does not generate extra frames.

## Responsive workspace

The default window is 1280 by 850 points. Its minimum is 480 by 360. The hidden system title bar reserves 40 points. NSH positions the native controls with a 13-point offset on both axes. Keep the history buttons together and preserve space for the title activities.

The panel allocator reserves 360 points for conversation content and uses 8-point gutters. The default side width is 240 points. When both full sidebars cannot fit, use the 40-point navigation rail. If necessary, reduce the overview to a minimum of 160 points. Below 592 points of window width, show the overview as an overlay. These temporary changes preserve the preferred widths. A floating navigation preview keeps the main column in place. Dismiss it when a graph inspector opens.

During resizing the divider follows the pointer without a transition. Keep the navigation divider available until release, even if the drag crosses the threshold for the rail. Other reveals can reverse while in progress. Clip the retained sidebar and preserve its material through the last visible frame. Check both edges at narrow widths and during a rapid reversal. Cover the window during an opening or closing transition. A timer lets the transition finish if macOS suspends frame delivery. Reversing the transition cancels the earlier wait.

## Reading rhythm

Use 12.5-point primary labels, 10.5-point supporting labels and 28-point navigation rows at the default scale. Use 24 points between ordinary messages and 6 points for an attached process. Keep the cloud and activity label centered in the same row. Keep Copy and Ask in side chat visible together when both are available. Put related actions in one row of adjacent 20 by 24 point targets. Use a 24-point square for a single action. Align the edit pencil with the first line of the sent message. Reveal the pencil and the empty bookmark on hover or keyboard focus. Keep a saved bookmark visible in the accent color. Reserve the space so the row stays still. Give each control an accessible name and visible keyboard focus.

Measure the cloud body against the text. The transparent part of the canvas, moving props and particles do not define the center. Apply the 2-point vertical adjustment only to inline indicators. Leave the workspace loader and Dock portraits in their own coordinate systems.

## Composer edges

Keep the outline visible when focus moves to a menu or another window. A light desktop can hide the native highlight. In light mode, draw a one-point edge in the theme text color at 22% opacity. Keep the edge outside layout and hit testing. Do not change the glass or the window tint. Check all four sides with the attachment menu open.

Use the glass outline as the reference. The center of the first attachment preview, the plus and the send button are each 19 points from their adjacent edges. This leaves 7 points outside a 24-point target and 5 points outside the 28-point send button. A single line and the full toolbar use 64 points at the default text size.

Keep Dictate and the primary action flat at rest. In the full toolbar, use adjacent targets of 20 by 24 points and 28 by 28 points. Their centers are 24 points apart. The space inside the controls leaves about 12 points between the visible marks. Keep the primary control in place when its action changes. Use the theme accent for this control. Match the visible size of the system symbols. The short waveform starts a voice chat, a paper plane sends a message, a right arrow advances a question and a solid square stops a response. Share the paper plane with dictation. Keep the standard hover and keyboard focus feedback.

Align the draft, the suggestion and the ends of the divider with the visible plus, about 13 points from the sides. Check visible text against the top and bottom edges. TextKit adds space within each line. The bearings of Chinese characters and Latin letters can differ.

Measure the suggestion and editor in the same NSH grid cell. Anchor the last line to the toolbar as the draft changes height. Keep Tab and Refresh suggestion with the last word. Align the 16-point background with the text top and keep hover inside it. Center two 24-point targets on the background. The controls must keep the 19-point line height when the suggestion wraps.

Use 11-point type on a 16-point line for the model name, reasoning level and three readings. Measure their widths at the same scale so that the permissions button follows the text. Keep the draft at 12.5 points. Use the theme body color for the toolbar text and secondary icons. Muted text can look disabled on glass over a light desktop. Keep the readings on one baseline with a 12-point gap between adjacent values. Keep the context reading at a consistent decimal precision. When the first cost arrives, reveal its measured width and gap over 220 ms. Do not reserve empty space for an unknown cost. The microphone and primary action must stay in place.

Keep files, folders, skills and references above the draft at every width. The header can wrap without moving items into the toolbar when usage changes. Separate the header from the draft with a one-pixel rule. Leave 4 points between items on both axes. Use a 52-point thumbnail for a photo. Open a larger preview on click. Keep Remove separate from the preview. Shorten a file name before hiding either control. Show import progress in the attachment button so it takes no extra row.

Use the same input surface for [requests and decisions](../workflows/approvals-and-native-ownership.md#respond-in-the-composer). Put the short reason on its own line. Put **Command** on the leading edge and the decision buttons on the trailing edge below it. The command can grow into the space between these rows. Keep long text inside its own scroll area so the user can reach the decisions at any scroll position.

## Conversation start

Use one editor from the first question to the last reply. Center the prompt and editor in an empty chat. Let the editor move down when the conversation starts or the Dock opens. Keep the 20-point prompt above the empty chat editor. The personal Assistant asks “What’s next?” Other conversations ask “What would you like to do?” Saved history, a pending input and an incomplete read must take precedence. When a selected folder disappears, show the recovery action before allowing a send.

A held first message stays under **New chat (draft)** in its original project or the Chats group. For a saved conversation with unsent text or attachments, show **Draft** in place of the time when the reader switches away. This helps the reader find unfinished questions without creating another list.

## Navigation and attention

Leave 6 points on all sides of the navigation panel. Leave 2 points between rows and 8 points before and after the scrolling directory. Give search and selected rows a 10-point radius to follow the 16-point panel corners. Start destination labels and project chats 34 points from the panel edge. Start project names and independent chats 14 points from the edge. On collapse, center the initial in the rail without changing the layout of the full title.

Keep **Assistant** and **Automations** above the scrolling directory. Give the current conversation one selected row. Keep regular weight across navigation labels, project names and chat titles, including the first character. Measure the collapsed initial and the rest of the title in the same face to keep them aligned during expansion. Use the selection background and status markers to convey state without changing text width. Put a single **Search** field above the destinations. Show its configured shortcut on the trailing edge. In the compact rail, keep the magnifying glass. In the title bar, place the **New chat** icon after the history controls. Use a 24-point target and show the shortcut on hover. The field gives search room for its hint and keeps similar small symbols apart. Pinned, Projects and Chats expand independently. Each project can also show its conversations. Section headings must keep their focus and menu targets when new content arrives. Keep pin, archive and deletion actions with their row. A compact rail still needs a usable hit target.

Keep the Agents Dock and the right sidebar beside the activity area. Their buttons show the name and shortcut on hover and expose the expanded state to assistive technology. The **Overview** title opens the task list and map. Show **Up next** beside a task record. Keep the animated agents in the Dock when the user opens a task.

Cross-fade the large and small status markers during zoom. Keep visible agent numbers and navigation controls readable. Check that selected names mask the connecting lines. Show only complete lines of text on a resource. When no line fits, use a marker. Hover to read the name and type. Exclude hidden project titles from hit testing and routing.

Use 10-point text for a connection label and an 18-point target height. Move the label and its target together along the route. Leave at least 4 points between the label and the edge of the visible graph. If the full label cannot fit, omit it and keep the route selectable.

A running conversation can use three pulsing dots. A result ready for attention has a distinct marker. The reduced-motion variant stays legible without movement. A long title can reveal its remaining text when the group preference permits it. Keep the complete name accessible.

## Hover content and surfaces

Use the size and shadow for the role of the surface. The difference helps people see which controls belong together. NSH draws the material and shadow. Keep the shadow outside the clipped content.

| Surface | Examples | Corner radius | NSH shadow |
| --- | --- | --- | --- |
| Dialog | Settings, forms, document reader | 22 pt | `shadow_lg` |
| Panel | Search and commands, Reference chat, Notifications, turn details, conversation settings, floating sidebars | 16 pt | `shadow_md` |
| Menu or preview | Sort and model menus, lists of choices, graph and history previews, hints | 12 pt | `shadow_sm` |

Use the panel size for **Search and commands** and **Reference chat**. The command list has an 8 pt inset and an 8 pt selection radius. This keeps the bottom corners concentric without rounding each row into a pill. Click outside the panel or press Escape once to close it, even when the search field contains text. **Search and commands** also closes when the window loses focus. Attach this behavior to the palette so that a menu can transfer focus to the reference picker. NSH handles focus and scrolling.

In **Settings** → **Appearance** → **Materials**, choose **Liquid Glass** under **Overlay material** to show **Overlay style**. **Regular** is the default. **Clear** uses the other native glass style. Both apply to dialogs, panels, menus and previews. Menu bar account cards use the panel geometry and the separate menu bar preferences. A docked sidebar and a collapsed activity indicator have no panel shadow.

When a keyboard shortcut opens a dialog, close the previous popover and pinned details. Otherwise they can cover the new controls. Disable a trigger's hint while its menu is open. If the primary action changes under the pointer, wait for a new hover before showing the new hint. Use the NSH disabled state to clear a previous hint so it cannot return after the pointer leaves. A thin inner outline identifies the focused choice when a selected row shows through the glass. The checkmark identifies the selected choice. In the [model picker](../workflows/models-and-settings.md#choose-reasoning-levels), the checkmark and the macOS selected state follow the same value even when keyboard focus moves.

Use the shared dwell for the history rail, graph node names, reply details, title activities and the temporary sidebar. An NSH hint can follow the pointer or keyboard focus. A click must remain usable without waiting for a preview. Pressing Escape dismisses the active dialog before the underlying workspace handles the key. The permission button keeps its shield and position. Its hint and accessible name identify a saved draft choice.

Keep a control in place when its label changes. The [Reset Card](../operations/reset-cards.md) keeps the date in the layout as the countdown, spinner and checkmark replace it. The hint and accessible name identify the expiry throughout. In Settings, Escape cancels the selection before it closes the panel.

Choose the material separately for the window, input bar, overlays and menu bar. For Liquid Glass, keep the main window transparent. **Clear** lets the native glass sample the desktop directly. An extra backdrop can make Clear opaque in dark mode. **Regular** adds a native sidebar backdrop to diffuse content behind the window. **Window tint** applies the theme canvas color to the material only. The default is 70% to keep text legible over light backgrounds. Keep saved percentages, including 0% for native glass alone. At 100% the theme color covers the glass. Keep text and controls opaque. The input bar uses Regular. Classic Glass retains its own backdrop.

Use the same translucent theme fill for user messages during send, in history and in voice transcripts. Let the [window material](../../apps/decodex-client/src/workspace.rs) show through the [message](../../apps/decodex-client/src/timeline/delivery.rs). A second glass layer on each row would obscure the window tint. Keep the text opaque. Use a stronger fill in presets with lower text contrast. At the default window tint, check for at least 4.5 to 1 contrast over light and dark backgrounds.

## Recovery feedback

Preserve input and provide the next available action. In the isolated stream recovery test the first local stream disconnects. Recovery keeps the original thread and turn, finishes the response and avoids a second input. For a writer conflict, let the user decide when to send again.

## Theme and controls

Use the current palette for the two groups of title-bar buttons. Leave the space behind each group clear. The window already supplies the background. Tint the selected button and show individual hover, press and keyboard focus feedback. Keep the native window controls and the space reserved for them.

Use the same 24-point square targets in the notification header. Keep 4 points between them. This keeps the focus and hover backgrounds square when the symbols have different widths. Give each icon an accessible name and a hover hint. Show the state of **Quiet mode** with a filled symbol and the theme accent.

Show a switch with a neutral track when off and an accent track when on. Move the thumb as well so that color alone does not convey state. In a menu with multiple selections, mark the selected items with checkmarks so that the user can scan the list.

Use the theme's primary fill and matching text for the selected segment. Keep equal widths when the labels fit. If a long label would touch the selection, distribute the space by label width. Track the center of each segment during a drag. Use a standard settings button to open an editor such as **Set up access**. This keeps the action distinct from the saved selection.

Use the current palette and the selected text and code fonts. Verify long labels and user font changes at the actual panel width. A wheel can use smooth interpolation. Trackpad input retains native momentum. A motion preference must not disable the associated action.

## Extend and verify

Compare the same content and appearance at a normal desktop width and at the minimum width. Check a focused and an inactive window, a long conversation, both input modes, a partially revealed sidebar, a live tool group, and the collaboration graph. Repeat with Reduce Motion. Inspect the resting frame and the frames immediately before and after reversal.

See [Desktop workspace](desktop-workspace.md) and [Commands and validation](../operations/commands-and-validation.md).

## Interface writing

- Apply this order to all interface text, including actions, menu items, options,
  tooltips, placeholders, empty states, progress, errors, confirmations and
  accessibility labels.
  First make the meaning easy to understand, then remove ambiguity. Shorten
  the text only while both conditions still hold.
- Use the names people see in the interface. Name the affected item or scope
  when it could refer to more than one thing. Read the hint beside its heading
  and controls. Include only information they do not already provide.
- For feedback, say what happened. Give the next available action when one is
  needed. Distinguish a failed action from an unknown outcome, and a queued
  request from a completed one. Keep consequences such as permanent deletion,
  duplicate sends or quota use explicit when they affect the decision.
- Name the action on confirmation buttons. For optional settings, explain what
  leaving a value blank or restoring a default does when the result is unclear.
  Give visible labels and accessibility labels the same meaning.
- Use explicit labels for values and complete sentences for explanations.
- Put counts, status qualifiers, and keyboard shortcuts in parentheses when they
  qualify a label. Use separate rows for independent details when needed.
- Do not use centered dots as decorative text separators. Preserve user and
  upstream text, mathematical operators, and actual list markers.

## Component and action placement

- In component settings, use the header action for setup, enablement, status
  checks, or opening the component. Place status feedback directly below the
  header. Put update policies after component settings. Use the shared Installation row at the end
  of expanded details for maintenance. Show supported actions in this order.
  Update, Reinstall, Uninstall.
- Follow [Interface geometry and motion](#interface-geometry-and-motion)
  for desktop layout, spacing, type, color, and motion.
- Group related icon buttons in one NSH row. Use 20 by 24 point targets
  with no gap between them. Separate different tasks by 6 points. Standalone copy actions
  use 24-point square targets. Size each title-bar group to its contents.
  Title-bar buttons use 24-point square targets. Place Back and Forward edge
  to edge, 6 points from the sidebar toggle. The trailing controls use a
  4-point gap, including on each side of the divider.
  In the composer, compare the visible space between glyphs, text and the
  edge of the primary button in both the Live and Send states.
  Keep text controls wide enough for their labels and primary controls large enough
  for their artwork.
- Keep Copy response and Ask in side chat visible together in the reply footer
  when both actions are available. Use the shared hover and focus styles.
- Every activity island must use the shared sizing, allocation, transition, and
  material-surface components. Keep feature content separate from geometry.
- Change the shared contract and its focused checks when a new requirement
  needs another variant. Do not add a feature-specific island animation or size
  system.
- Use `motion::HOVER_DELAY` for hover previews. Use an NSH hint or an
  effect-owned timeout. Leaving the target cancels a pending preview.
  An explicit click takes effect immediately.
