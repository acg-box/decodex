---
type: Reference
title: "Account routing and recovery"
description: "Service-owned account routing, usage credits, quota recovery, and account display in Settings and Menu Bar."
tags: [decodex, accounts, operations, presentation]
sources:
  - id: openwiki-source-96374b161003fb4874b09534
    resource: repo://apps/decodex-cli/src/account.rs
  - id: openwiki-source-230c7c1843682509316cd745
    resource: repo://apps/decodex-cli/tests/account_route_process.rs
  - id: openwiki-source-ea5c495b3334e74cf07d3c18
    resource: repo://apps/decodex-gpui/native/Sources/DecodexNative/MenuCardMaterialView.swift
  - id: openwiki-source-fecafeb22abda7dad3877372
    resource: repo://apps/decodex-gpui/src/account_feedback.rs
  - id: openwiki-source-3731a3f9aaef59e0a19b9956
    resource: repo://apps/decodex-gpui/src/account_profile.rs
  - id: openwiki-source-908a5db3d10ae203eae98753
    resource: repo://apps/decodex-gpui/src/account_profile/observation.rs
  - id: openwiki-source-acf49c93c3e80379f0023c71
    resource: repo://apps/decodex-gpui/src/accounts.rs
  - id: openwiki-source-5da2f5dd568514f1f464d177
    resource: repo://apps/decodex-gpui/src/agent_surface.rs
  - id: openwiki-source-5d032c6be684964aa2c401fa
    resource: repo://apps/decodex-gpui/src/agent_workspace.rs
  - id: openwiki-source-c1d5f763b821a11957a8c33b
    resource: repo://apps/decodex-gpui/src/client_lifecycle.rs
  - id: openwiki-source-f250864583b1a67d7955dbad
    resource: repo://apps/decodex-gpui/src/menubar_controller.rs
  - id: openwiki-source-e35edd5b1333ca6cac9d3365
    resource: repo://apps/decodex-gpui/src/menubar_panel.rs
  - id: openwiki-source-80ec6f0056f9ccae9d3c912e
    resource: repo://apps/decodex-gpui/src/menubar_panel/account.rs
  - id: openwiki-source-82e058ba45a135505b66cd12
    resource: repo://apps/decodex-gpui/src/menubar_panel/controls.rs
  - id: openwiki-source-494b57dc3d8d67907c8bc8c2
    resource: repo://apps/decodex-gpui/src/menubar_panel/notice.rs
  - id: openwiki-source-e2dbe9d7ac8f3e9f641dacbd
    resource: repo://apps/decodex-gpui/src/menubar_panel/overview.rs
  - id: openwiki-source-e562da3de3c1f2b6b787d166
    resource: repo://apps/decodex-gpui/src/menubar_panel/rows.rs
  - id: openwiki-source-d2fc486088ddfaa75d0aaece
    resource: repo://apps/decodex-gpui/src/menubar_panel/usage_chart.rs
  - id: openwiki-source-9d711254570d577c97c88bbf
    resource: repo://apps/decodex-gpui/src/quota_meter.rs
  - id: openwiki-source-a16804a567889414868e5d67
    resource: repo://apps/decodex-gpui/src/settings_surface.rs
  - id: openwiki-source-2dfc8cb7dbdb75c07469c4c3
    resource: repo://apps/decodex-gpui/src/shell_account_activity.rs
  - id: openwiki-source-6d95774294f027cf4ca31b69
    resource: repo://apps/decodex-gpui/src/shell_menubar_accounts.rs
  - id: openwiki-source-4b6e253ef76717138b4dd66e
    resource: repo://apps/decodex-gpui/src/shell_reset_cards.rs
  - id: openwiki-source-1291f5243fa6c9cb52149bda
    resource: repo://apps/decodex-gpui/src/shell.rs
  - id: openwiki-source-09b3beef4edae7dd8ae45261
    resource: repo://apps/decodex-gpui/src/status_item_host.rs
  - id: openwiki-source-fe671b38d0336d4630edcd46
    resource: repo://apps/decodex-gpui/src/ui_disclosure.rs
  - id: openwiki-source-1b1f8653954117c3fd5fc77c
    resource: repo://apps/decodex-gpui/src/ui_palette.rs
  - id: openwiki-source-2ef958201f21653cb495a5a4
    resource: repo://crates/decodex-codex/src/account_api_banner.rs
  - id: openwiki-source-07160a5020b6489730edb024
    resource: repo://crates/decodex-codex/src/account_api.rs
  - id: openwiki-source-73b0f94b6800ed56c9882231
    resource: repo://crates/decodex-core/src/account.rs
  - id: openwiki-source-6300acfa63d649228b90a504
    resource: repo://crates/decodex-protocol/src/account_recovery.rs
  - id: openwiki-source-268229e2b9f21dae93c32513
    resource: repo://crates/decodex-protocol/src/wire.rs
  - id: openwiki-source-b52eea0658a5f27f944ae338
    resource: repo://crates/decodex-runtime/src/account_api/activation.rs
  - id: openwiki-source-7415e92f61bcf0ca4195142c
    resource: repo://crates/decodex-runtime/src/account_import.rs
  - id: openwiki-source-68238f7343c9fc1bd11783f3
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_recap_socket_tests.rs
  - id: openwiki-source-a0063c7b07a1bc990ee9af6c
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process.rs
  - id: openwiki-source-e349a925beef4eced1a93943
    resource: repo://crates/decodex-runtime/src/account_launch/macos_attested_spawn.rs
  - id: openwiki-source-b2869e6da778a74cb6afc667
    resource: repo://crates/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-5adf0ec82b5e2c2f06b583cb
    resource: repo://crates/decodex-runtime/src/account_observation.rs
  - id: openwiki-source-8f628f6d964746bdfc702cb3
    resource: repo://crates/decodex-runtime/src/account_observation/recovery_actions.rs
  - id: openwiki-source-57928e4d9e699a0f6a5fd722
    resource: repo://crates/decodex-runtime/src/account_profile.rs
  - id: openwiki-source-f4724776aade804ebf838e2e
    resource: repo://crates/decodex-runtime/src/account_service.rs
  - id: openwiki-source-6834db450bf046fc2280bad7
    resource: repo://crates/decodex-runtime/src/account_service/deferred_switch.rs
  - id: openwiki-source-e2f4e298ab0a4c683b92158d
    resource: repo://crates/decodex-runtime/src/account_service/personal_access_token.rs
  - id: openwiki-source-ff8abff5a675874c627f1969
    resource: repo://crates/decodex-runtime/src/account_service/tests/plan_scope.rs
  - id: openwiki-source-c75093d19a3bc72db5836102
    resource: repo://crates/decodex-runtime/src/agent_host.rs
  - id: openwiki-source-e32adebfd6d3bf27dc186bad
    resource: repo://crates/decodex-runtime/src/agent/tests/auth_recovery.rs
  - id: openwiki-source-a09c082db4ad1473c4d1e557
    resource: repo://crates/decodex-runtime/src/application.rs
  - id: openwiki-source-bcf46230aacf1bf02db52366
    resource: repo://crates/decodex-runtime/src/bootstrap.rs
  - id: openwiki-source-63bea5f3704fcd7e4b161192
    resource: repo://database/src/account_lifecycle.rs
  - id: openwiki-source-9b561c5dd3054cdff0599fb9
    resource: repo://database/src/quota_activation.rs
  - id: openwiki-source-c149198a5b43c9fffa1c7640
    resource: repo://database/tests/conversation_restart.rs
  - id: openwiki-source-8fe6f1557e5d45d88b34bd0a
    resource: repo://scripts/macos/generate_workspace_symbols.swift
generated: { by: "codex", at: "2026-12-22T19:36:49.167Z" }
verified:
  - by: openwiki/0.11.0
    at: 2026-12-23T04:04:37.532Z
---

# Account routing and recovery

## Service ownership

All verified ChatGPT accounts use the same sign-in and account controls. Decodex accepts OAuth and imported personal access tokens (PATs) across plans, including organization plans. An unknown plan name does not block a verified credential. OAuth can omit the plan. A PAT still requires a valid response from the native identity service.

A change of plan alone does not require another sign-in. Decodex retains a valid refreshed credential. Account identity, actual usage limits, enabled state and native permissions still determine which requests can run. An earlier rejected command can return its saved result when replayed. A new request uses current eligibility.

`AccountService` owns account credentials, automatic selection, and refresh coordination. Decodex selects accounts automatically for new work. It uses available quota and the account order to choose among eligible accounts. At startup, the service clears a manual account selection saved by an earlier release and keeps the configured order.

The Codex account switch changes the shared Codex sign-in. It holds a switch lock and a target account lock. Before writing the sign-in, the service checks the saved credential and live native processes, and verifies that the source has not changed. The command records the result after an exact readback. Clients receive the new account identity without credential values. The switch leaves Decodex's automatic account order and selection policy in place.

Same-account refresh converges on one token lineage. If native Codex rotates first, Decodex can adopt the valid non-older same-account winner instead of writing back a losing token or making another provider refresh. A changed source blocks a pending sign-in switch until the user reviews it. Stored observations are not authorization to redirect unrelated account APIs.

## Switch away from a downgraded or removed account

In Settings or Menu Bar, select the opposing arrows beside the account you want to use. The control is labeled **Switch Codex to this account**. After the plan changes, you can switch to or from the enrolled account. Decodex saves a newer valid sign-in for that account. The selected target must qualify for use.

You can keep using ChatGPT and Codex while the request waits. The service applies it when those apps and the Codex CLI stop using the shared sign-in. If you restart Decodex, the service resumes the waiting request. Select the target's arrows again to cancel a waiting request, or select another eligible account to change the target. Once the service starts applying the request, it must finish before you can change or cancel it.

If Decodex needs you to review the current sign-in, select the target's arrows again. For a shared Codex OAuth sign-in outside Decodex, the confirmation shows the current sign-in and the selected target. Select **Replace sign-in and switch** to replace that local sign-in. Select **Cancel** to keep it. Confirm with ChatGPT and Codex closed. If the sign-in changes before you confirm, select the target again and review the new sign-in.

In the CLI, run `decodex account switch-codex-account --account-id <TARGET> --idempotency-key <KEY>`. If the result is `shared_login_replacement_required`, review `source_label`. Run the same command for the same target with a new idempotency key and `--replace-shared-login <CONFIRMATION>`. Use the `confirmation` value from the result. Other enrolled accounts keep their saved credentials.

## Remove an account after a rejected refresh

Select **Remove account from Decodex** to remove the account and its saved sign-in. You can remove an account after a rejected refresh without signing in again. The service checks the account revision and credential binding, marks that refresh failure as superseded and keeps its original reason. A repeat of the same removal command returns its saved result.

A pending operation or an ambiguous provider result blocks removal. Resolve that operation through its existing recovery flow. The shared Codex sign-in stays in place until you switch accounts.

## Imported ChatGPT personal access tokens

Decodex accepts native ChatGPT personal access token (PAT) credentials through the existing Codex-account import flow or an explicitly selected private credential file. The file format uses `decodex/account-credential-import/2`, provider `chatgpt`, and `personal_access_token`. Do not put a token in a command argument or a documentation example. Plugin setup still belongs to Codex for each account.

The account service obtains the account ID, user ID and plan from the fixed native ChatGPT `whoami` authority. It does not infer these values from an opaque token or accept mixed API-key, OAuth, Bedrock or agent-identity fields. FedRAMP metadata is not supported by this path. PAT records have no invented OAuth refresh token or access-token expiry.

For a retained account process, the exact selected credential is supplied through its private `CODEX_ACCESS_TOKEN` environment. Native `getAuthStatus` must confirm `personalAccessToken` with token output disabled. PAT startup does not use the OAuth JWT login or refresh callback. An explicit account refresh rechecks PAT identity; it does not rotate an OAuth refresh token.

Switching Codex to a PAT account uses the same checks for live native processes, source identity, and readback. It can recognize a previously imported PAT from the local exact credential binding without a network lookup on every observation. Import an unknown PAT in the shared native sign-in before using it to switch accounts. If a token is replaced outside Decodex, import the replacement rather than assuming that an old stored account binding has changed.

## Existing policies

Ordinary model requests and quota activation respect the reviewed native account and workspace/provider policy. Automatic quota activation remains supported. It reserves the observed expired weekly window before its minimal non-persistent request; an ambiguous or completed attempt is not blindly repeated against the same reset window. Reset Card redemption is a separate explicit action with its own durable result.

For every plan, credit and usage actions open personal settings. Decodex does not open administrator billing pages or request credit or usage increases from an organization owner. Unsupported buttons in a provider notice do not suppress model restrictions or fallback information. Decodex rechecks the account, revision and current notice before preparing an action.

A missing peak statistic stays unknown. Keep credential values out of routing feedback and diagnostics.

## Usage credits and startup recovery

An account can use existing credits after the provider confirms that the included allowance is exhausted. The service uses the credit availability flags from the same identity-checked observation. Workspace credit depletion, workspace usage limits and spending controls still block new requests. Decodex displays usage credits separately from the five-hour and weekly allowances and from Reset Cards.

Settings and Menu Bar show one **Credits** row only when the provider reports a positive numeric balance. Decodex rounds the displayed count to the nearest whole credit. A positive balance that rounds to zero appears as `< 1`. The row is absent when the balance is zero, negative, or unavailable.

While Accounts is open in Settings or Menu Bar, the desktop waits for the service’s account observations. It refreshes visible balances without requiring you to expand an account. Ready account controls stay available during this refresh. Starting an account command discards any pending background list read and ignores later results from that read.

The same row includes the approximate US dollar usage value in parentheses. A row can read `Credits 123 (≈ $4.93)`. The estimate uses the full reported balance at $0.04 per credit, based on the paired Codex Standard token rates. The account’s checkout shows the purchase price for its plan and currency. [Codex token rates](https://learn.chatgpt.com/docs/pricing#token-rates) [Buying usage credits](https://help.openai.com/en/articles/12642688-using-credits-for-flexible-usage-in-chatgpt-personal-plans)

If Decodex cannot restore the native Agent connection because of account quota, it distinguishes a confirmed usage limit from usage limits it could not verify. Select **Open Accounts** to check the account. A workspace that already has a confirmed snapshot stays available for reading, and sending pauses. At cold startup, Decodex waits for native archive confirmation before it displays the saved history. The draft stays saved as the service retries the connection. Other connection failures on the opening screen offer **Open Diagnostics**.

The public local socket regression checks that a cold workspace with unverified quota returns the account recovery response without an Agent client or a process binding.

## Account rows and details

The macOS status item opens an independent GPUI window on the desktop app’s main event loop. Rust owns the account rows, actions and keyboard focus. Swift supplies the native Thin Material and Liquid Glass card backgrounds. The menu and Settings share the same Rust account controller, login session and reset-card operations. Opening the menu refreshes account details as needed. Closing it clears displayed email addresses. The menu retains the existing email visibility preference for its next opening. Registering the status item does not load the Swift library. Opening the account panel requests the native card style.

If Decodex is still reading the account list during startup, the first click waits for up to 350 ms. Click the status item again to cancel the opening. A ready list opens immediately. If the read takes longer, the panel shows a loading state. The unavailable message indicates a failed read or connection. When Menu Bar is enabled, a background read prepares the current sign-in highlight for the first opening.

Before the native menu opens, Decodex measures the cards, positions the hidden panel and redraws GPUI with the actual viewport. Cards that fit are visible on the first frame. If the list is taller than the available space, scroll the account list to reach the remaining cards. Tab and Shift-Tab bring the focused control into view. Hover over an account name to see how to show or hide its activity and Reset Cards.

Settings and Menu Bar show controls to switch the Codex sign-in, enable or disable the account in Decodex, or remove the account. When an account requires a new login, its row shows a red warning and actions to sign in or remove the account. The row uses the space normally reserved for usage bars. Drag the handle to reorder accounts or click the summary to toggle details. In Settings, the hand cursor belongs to that summary. Expanded metrics and the chart use the normal cursor, and clicking them keeps the account open.

Each account has independent expanded state. Opening one account does not close another. Details contain the saved activity metrics, usage graph and Reset Cards. Settings uses the shared 200 ms disclosure animation for expansion and collapse. Each moving frame measures current content before placing the next account and clips the visible area. It does not reuse a previous frame's content height. Already open details use their full height on first entry. Do not add a second Reset Cards disclosure or duplicate logout control. The GPUI account hover covers the row.

GPUI places the compact divided list in one shared Settings panel. The header uses a primary Add account action. Each summary aligns the account identity with its controls. The short `5h` and `7d` quota meters appear below the summary, with a **Credits** row when the provider reports a positive balance. Labels, percentages and local reset timestamps retain stable columns. A not-applicable window has no row, matching Menu Bar. Unknown usage retains its row with a placeholder; it does not become a fake zero-percent value. Both views show the local reset date and time and pad single-digit calendar days with a digit-width space. On macOS, Foundation supplies the system hour-cycle preference, locale and time zone for quota reset and Reset Card expiry labels. Quoted locale words stay literal. This changes presentation only; it does not change the native reset instant or quota evidence. Hover over a quota meter to check the percentage remaining and the time when the quota resets. A card date shows its expiry.

Settings and Menu Bar share the usage chart’s blue-gray for affirmative account controls and healthy quota meters. Both views use the same color for their usage charts. Warning and critical quota states retain their own colors.

During sign-in, the toolbar shows **Cancel**. When a link or device code becomes available, the toolbar also shows **Copy link** or **Copy code** and **Open sign-in page**. These actions fit within the minimum window width.

The **Sign in again** control shows a person with a plus sign. **Switch Codex to this account** uses opposing arrows in every state. The current account shows blue-gray arrows on a highlighted background. When a switch is pending, its target gets a lighter background and the current account keeps its highlight. The stronger highlight moves when the service confirms the new sign-in. A missing command response releases the command lock at its deadline. The desktop checks the service for the pending request and current sign-in.

A temporary command lock pauses related account actions. Available controls, reorder handles and Reset Card chips keep their ordinary appearance during the lock. Menu Bar applies press feedback to the selected control and refreshes its owning view.

Expanded activity in Settings uses a two-column grid of labels and values. Total tokens, Daily peak, Streak and Longest task remain separate metrics. Streak combines the current and best values. Labels use muted text. Values use the primary text color and tabular figures at the same text size. The daily chart uses a subdued accent, and Reset cards has its own divided area. Missing metrics stay absent. Activity remains bound to the current account revision.

When Menu Bar is enabled, Decodex starts preparing the overview in the background after the service connects and the account list is ready. It reads saved account profiles with email addresses hidden.

The overview adds the daily token counts from the latest readable profiles in the account pool. A ready total appears on the first frame of the menu. If the initial reads are still in progress, the total can appear the next time the menu opens, so the account rows stay in place as those reads finish. Once the total appears, the overview keeps it visible while usage reloads for the same profile and account pool. A different profile or account pool requires a new total. Open an account to see its own usage. Each chart covers the 36 calendar days through its latest record. A short mark indicates a day with zero or missing usage. Hover over a bar to see its date and exact token count. A profile without daily records has no chart.

Run `cargo +stable test --locked -p decodex-gpui --bin decodex-gpui shell::menubar_panel::` to check the Rust menu. The chart test inspects the bars that GPUI painted in both locations. It also checks the header geometry when data arrives after the menu opens and on the first frame after reopening. The menu tests check that the overview stays in place while the same pool reloads, clears when the pool changes, and keeps the individual chart scales and sparse days.

## Saved activity status

On the first read, the daemon can report that the account observation is pending. The desktop uses any readable saved activity while it waits. A visible account with a pending result is eligible for another cache read after two seconds. The daemon schedules the provider request. Account activity warnings appear when an observation reports a failure.

Cached activity remains readable after a failed refresh. Settings shows the explanation beside the affected account. In Menu Bar, select the status icon to read the explanation. Click outside to close it. This keeps the underlying status. The popover also closes if the message changes or the account disappears.

The icon distinguishes an update in progress from a warning or a sign-in error. If Decodex needs to replace a shared sign-in, the explanation wraps and the actions stay together when there is room. You can still cancel the change.

If no saved activity is available, the loading indicator appears while the read is pending. A failed read replaces the indicator with a warning. A completed profile with no metrics or daily entries leaves no empty activity area. [Reset Cards](reset-cards.md#find-and-use-a-card) have their own status. A pending reset can still need attention after an activity read completes.

The explanation does not change authentication authority. A rejected or ambiguous refresh, unauthorized access, or rejection after refresh requires another login. A busy or temporarily unavailable credential does not by itself establish that the user must log in again. The native row's existing login-recovery state also controls its warning and action group.

For presentation validation, run the GPUI menu, account controller and account disclosure tests. Check a normal account, an unavailable quota window, a cached provider failure, and a rejected refresh. Inspect the signed app to verify account layout, GPUI inline explanations, menu feedback dismissal, first-click focus and independent expanded accounts.

## Retired provider recovery recording

The user removed new AWS/Bedrock provider authentication recovery history recording. `modelProvider/authRecoveryStarted` and `modelProvider/authRecoveryCompleted` no longer create local provider recovery receipts. Existing `auth_recovery` history remains readable after restart. This does not disable native authentication, native retry authority, general login diagnostics or account selection.

The retirement regression checks ignored new notifications, no outgoing work and readable pre-retirement history. It is not a live AWS login test.

## Navigation and evidence

See [account lifecycle authority](../specs/account-lifecycle-authority.md), [login authority](../specs/account-login-authority.md), [weekly activation](quota-activation.md), [Reset Cards](reset-cards.md), and [local database operations](local-database.md).
