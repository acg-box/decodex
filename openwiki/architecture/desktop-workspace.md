---
type: Reference
title: "Desktop workspace and native glass"
description: "NSH presentation, macOS layout, panel motion, and parity checks for the Decodex desktop."
tags: [decodex, architecture, desktop, presentation]
verified:
  - by: openwiki/0.10.1
    at: 2026-12-21T16:04:59.505Z
sources:
  - id: openwiki-source-33ae8d32cc179d343274671d
    resource: repo://apps/decodex-cli/src/service.rs
  - id: openwiki-source-d068f53533c6de1d60fc61fd
    resource: repo://apps/decodex-cli/tests/signal_shutdown.rs
  - id: openwiki-source-1c26d6a6c6ca0bf8e6f81960
    resource: repo://apps/decodex-client/examples/workspace.rs
  - id: openwiki-source-660e888c9c52a31c6c8dcd72
    resource: repo://apps/decodex-client/src/accounts.rs
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-82eabf80f5f4afad5a926220
    resource: repo://apps/decodex-client/src/main.rs
  - id: openwiki-source-11b45efed81072ca9b970974
    resource: repo://apps/decodex-client/src/menu.rs
  - id: openwiki-source-6b21da5bb6efaf63c2d410b5
    resource: repo://apps/decodex-client/src/motion.rs
  - id: openwiki-source-0065b7ba52ef388a466ae5a2
    resource: repo://apps/decodex-client/src/settings.rs
  - id: openwiki-source-a1a8ee0986fb229c02750b56
    resource: repo://apps/decodex-client/src/settings/appearance.rs
  - id: openwiki-source-5943824c572191e1173db2d0
    resource: repo://apps/decodex-client/src/settings/diagnostics.rs
  - id: openwiki-source-1331fe651a07e4582a41e69c
    resource: repo://apps/decodex-client/src/settings/general.rs
  - id: openwiki-source-ca3614b6b603cc3c5850241e
    resource: repo://apps/decodex-client/src/sidebar.rs
  - id: openwiki-source-917798e768ff58f17ff9484f
    resource: repo://apps/decodex-client/src/sidebar/rail.rs
  - id: openwiki-source-802da11858733f8575cc8ecf
    resource: repo://apps/decodex-client/src/startup.rs
  - id: openwiki-source-633426c21cddfc21a460d82c
    resource: repo://apps/decodex-client/src/tabs/options.rs
  - id: openwiki-source-8e87f3d266951e874ea0e094
    resource: repo://apps/decodex-client/src/timeline.rs
  - id: openwiki-source-f9c6906c95f70fcf230237eb
    resource: repo://apps/decodex-client/src/timeline/pacing.rs
  - id: openwiki-source-6d566beb651dcc5e503d72fd
    resource: repo://apps/decodex-client/src/timeline/reveal.rs
  - id: openwiki-source-cfabe04ed4c32f00297645db
    resource: repo://apps/decodex-client/src/timeline/transition.rs
  - id: openwiki-source-471604eaa6ea219a765af16a
    resource: repo://apps/decodex-client/src/work.rs
  - id: openwiki-source-807d0fa38db9ee1e92814b2f
    resource: repo://apps/decodex-client/src/work/canvas.rs
  - id: openwiki-source-2c3d8796cca8357bf6d0be34
    resource: repo://apps/decodex-client/src/work/exchanges.rs
  - id: openwiki-source-d569fad38b6d7da93f10dc87
    resource: repo://apps/decodex-client/src/workspace.rs
  - id: openwiki-source-c6e0e4cd68ea12207ac54b8a
    resource: repo://apps/decodex-client/src/workspace/panes.rs
  - id: openwiki-source-e3a073e3cde9638037d0df75
    resource: repo://crates/decodex-codex/src/app_server_client/projects.rs
  - id: openwiki-source-69e9fd7efd8c3cd616184e27
    resource: repo://crates/decodex-components/src/ragflow_service.rs
  - id: openwiki-source-052a4071b057633df77b1e21
    resource: repo://crates/decodex-runtime/src/agent/archive.rs
  - id: openwiki-source-e1fc2e0e81623c7dd7ff5417
    resource: repo://database/src/agent_process.rs
  - id: openwiki-source-59d8302bab88a9f804d7d4ce
    resource: repo://database/src/agent_process/tests/restoration.rs
generated: { by: "codex", at: "2026-12-21T16:04:59.505Z" }
---

# Desktop workspace and native glass

The macOS client uses the Rust NSH API and its AppKit backend. One application owns the workspace and the menu bar. See the [client decision and release criteria](../decisions/product-direction.md#client-architecture-and-macos-cutover) before changing a visible surface.

## Information hierarchy

Use Assistant for personal work. Search, Assistant and Automations stay above the scrolling directory. Pinned, Projects and Chats share that directory. Codex conversations and Archived stay below it. Conversation tabs belong to the selected chat.

The right Collaboration panel shows requests and exchanges. Open the owning conversation to reply. The bottom Dock can show dependencies below the current conversation. Inspecting another node in the Dock does not redirect the composer. See [Agent coordination](chief-coordination.md).

## Material and focus ownership

NSH lays out controls and handles interaction. AppKit provides the glass or visual effect behind them. Keep the input on regular adaptive glass when Liquid Glass is selected. Window, overlay and menu bar have separate finish choices. Classic Glass can vary the opacity of the effect behind the window, input or overlay. Keep controls and text at full opacity.

Settings opens above the retained workspace. Its centered panel has a maximum size of 1000 by 720 points. The navigation column is 176 points wide. Keep the labels visible at all window sizes. Activating a category moves keyboard focus to its button. The navigation order is General, Accounts, Agents, Appearance, Shortcuts, Components and Diagnostics. For apps, plugins and MCP servers, open Conversation connections in the selected chat’s settings. The content column is at most 620 points wide. Accounts and Diagnostics keep their titles above the scrolling area. Diagnostics uses the service report for both the results and the copy action. Escape dismisses the active control or dialog. Closing Settings must preserve the selected conversation and draft.

## Reading and input

The main window has a minimum size of 480 by 360 points. Reserve a 40-point rail and a 360-point reading area. Allocate navigation first. Float Collaboration if it cannot fit. Keep the user's pinned preference when the window contracts.

Center the reading column and composer on the window. Clamp them to the available pane with 16-point side insets. The maximum content width is 880 points. In a 1280-point window with 240-point navigation and no inspector, the column starts at 272. With a compact rail it starts at 200. The Dock must leave room for the measured input and pending requests.

## Retained presentation and drafts

Keep rows mounted while the sidebar opens or closes. Each icon or initial has a 28-point slot between two 6-point insets. After an 80 ms hover, a temporary preview covers content without relocating the column. A panel travels for 200 ms with quadratic ease-in and ease-out. Reverse from the displayed edge. Preserve the floating material through the last closing frame. Honor reduced motion.

Use the Smooth scrolling setting in Appearance to animate mouse wheel steps. NSH handles precise trackpad motion. The system setting to reduce motion takes precedence.

Use the timeline for live output and saved history. Reveal new output progressively. Expand a tool at its measured height and keep its header in place. Finish the process disclosure and metrics transition together. Do not animate old messages as new output.

## Menu focus and account motion

Keep the account header visible when the menu bar roster scrolls. Use the [account routing guide](../operations/accounts-and-routing.md) to check changes to account selection. The service owns credentials and command receipts.

## State and errors

The workspace presents selectable connection errors. A failed connection can expose a retry or Codex installation action. Isolate test profiles from the installed app. An explicit profile does not start the bundled helper.

Service behavior still applies to desktop actions. An idle, exactly bound conversation can use a ready host for its account after the old host exits. Project removal verifies absence with the native project read before local cleanup. The service unblocks SIGINT and SIGTERM for orderly shutdown. A managed RAGFlow update pins the platform manifest and retains data volumes when it starts the image with its default entry point.

## Verification

Run the client tests and the [packaging checks](../quickstart.md#build-and-evidence). The temporary workspace example supplies saved and running chats without a real login. Use matching window bounds, appearance, display scale, focus and content for comparison. Check compact, pinned and floating states, a direction change during motion, a growing draft, Settings dismissal and a narrow window. Inspect moving edges in a recording as well as the final frame. This procedure does not certify live Codex, audio or complete visual parity.
