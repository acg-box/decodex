---
type: Reference
title: "Account routing and recovery"
description: "Service-owned account routing, usage credits, quota recovery, and account display in Settings and Menu Bar."
tags: [decodex, accounts, operations, presentation]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T09:46:59.246Z
sources:
  - id: openwiki-source-96374b161003fb4874b09534
    resource: repo://apps/decodex-cli/src/account.rs
  - id: openwiki-source-230c7c1843682509316cd745
    resource: repo://apps/decodex-cli/tests/account_route_process.rs
  - id: openwiki-source-e60f916cc1f3591e038453b0
    resource: repo://apps/decodex-client/examples/workspace/accounts.rs
  - id: openwiki-source-660e888c9c52a31c6c8dcd72
    resource: repo://apps/decodex-client/src/accounts.rs
  - id: openwiki-source-468a746529736fa47323a49d
    resource: repo://apps/decodex-client/src/accounts/activity.rs
  - id: openwiki-source-7c6f8b66f25c1483741cc782
    resource: repo://apps/decodex-client/src/accounts/cards.rs
  - id: openwiki-source-0de043f8223c2edf42e7974b
    resource: repo://apps/decodex-client/src/accounts/cards/checks.rs
  - id: openwiki-source-82b21b1ee61c8eb3377d290e
    resource: repo://apps/decodex-client/src/accounts/login.rs
  - id: openwiki-source-569a5d2604fd265bfe517a5e
    resource: repo://apps/decodex-client/src/accounts/notice.rs
  - id: openwiki-source-2760869f4e75b8fc39e5c59a
    resource: repo://apps/decodex-client/src/accounts/notice/tests.rs
  - id: openwiki-source-9b3f5b35f07158742ee02291
    resource: repo://apps/decodex-client/src/accounts/service.rs
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-87579f563b92dea38decb6e8
    resource: repo://apps/decodex-client/src/client/delivery.rs
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-7569f1e88ffea82b376e4fbf
    resource: repo://apps/decodex-client/src/composer/welcome.rs
  - id: openwiki-source-3825fc1430007785a51e9de5
    resource: repo://apps/decodex-client/src/feedback.rs
  - id: openwiki-source-6cd357ac4689faa2d8166501
    resource: repo://apps/decodex-client/src/islands/status.rs
  - id: openwiki-source-11b45efed81072ca9b970974
    resource: repo://apps/decodex-client/src/menu.rs
  - id: openwiki-source-c30500a5d892c38cf45a897b
    resource: repo://apps/decodex-client/src/menu/activity.rs
  - id: openwiki-source-f21273b83aef6dc615d7972b
    resource: repo://apps/decodex-client/src/menu/status_item.rs
  - id: openwiki-source-3b9c0cb292d18736307c4d76
    resource: repo://apps/decodex-client/src/service/actor.rs
  - id: openwiki-source-1331fe651a07e4582a41e69c
    resource: repo://apps/decodex-client/src/settings/general.rs
  - id: openwiki-source-3fefe234b7f5f5178979b504
    resource: repo://apps/decodex-client/src/settings/models.rs
  - id: openwiki-source-2048a7c98ac2a88b4366b88b
    resource: repo://apps/decodex-client/src/settings/shortcuts.rs
  - id: openwiki-source-802da11858733f8575cc8ecf
    resource: repo://apps/decodex-client/src/startup.rs
  - id: openwiki-source-d7b4a15d4832915e49a83c04
    resource: repo://packages/decodex-codex/src/account_api_banner.rs
  - id: openwiki-source-75be8f107ffe66ce86865ead
    resource: repo://packages/decodex-codex/src/account_api.rs
  - id: openwiki-source-94e24e6b4954f052b01bfc27
    resource: repo://packages/decodex-core/src/account.rs
  - id: openwiki-source-4ea65c0033d3469b75f5e187
    resource: repo://packages/decodex-database/src/account_lifecycle.rs
  - id: openwiki-source-5130c93288c7e1d10efc112f
    resource: repo://packages/decodex-database/src/quota_activation.rs
  - id: openwiki-source-cf8f87cedf59e1b494eca97a
    resource: repo://packages/decodex-database/tests/conversation_restart.rs
  - id: openwiki-source-6762d82b40ac34190716476b
    resource: repo://packages/decodex-protocol/src/account_recovery.rs
  - id: openwiki-source-5bf626b6c0ea6d600f479b57
    resource: repo://packages/decodex-protocol/src/wire.rs
  - id: openwiki-source-bd265a6114a4e652895641df
    resource: repo://packages/decodex-runtime/src/account_api.rs
  - id: openwiki-source-2069ad729d135377ded7d4d3
    resource: repo://packages/decodex-runtime/src/account_api/activation.rs
  - id: openwiki-source-39f06ed8128df904a8a84a2e
    resource: repo://packages/decodex-runtime/src/account_api/connected.rs
  - id: openwiki-source-a4b30099bab60f22d8c49dc7
    resource: repo://packages/decodex-runtime/src/account_import.rs
  - id: openwiki-source-4cadae0f1318f6ecf538a884
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_account_rotation_tests.rs
  - id: openwiki-source-902f6eae15f09da01e66b067
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_recap_socket_tests.rs
  - id: openwiki-source-cfda33d9352074a99f6b8a99
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process.rs
  - id: openwiki-source-d6be7453b4f3b48e5bb3a159
    resource: repo://packages/decodex-runtime/src/account_launch/macos_attested_spawn.rs
  - id: openwiki-source-a804148f1c5e5f7fb42b9a60
    resource: repo://packages/decodex-runtime/src/account_launch/process_refresh_tests.rs
  - id: openwiki-source-a0ce3a835c15c1381f204d11
    resource: repo://packages/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-e523cd94da9cdd802a8736fa
    resource: repo://packages/decodex-runtime/src/account_observation.rs
  - id: openwiki-source-654ff93ae5f7ed3c4de28dca
    resource: repo://packages/decodex-runtime/src/account_observation/recovery_actions.rs
  - id: openwiki-source-fbc12350eba748bf2f78d224
    resource: repo://packages/decodex-runtime/src/account_service.rs
  - id: openwiki-source-a70432b2af3bceedf0a277c7
    resource: repo://packages/decodex-runtime/src/account_service/deferred_switch.rs
  - id: openwiki-source-1ed63d2d40979b51b31bce1f
    resource: repo://packages/decodex-runtime/src/account_service/personal_access_token.rs
  - id: openwiki-source-0842c807492dcc4cacd19138
    resource: repo://packages/decodex-runtime/src/account_service/tests/plan_scope.rs
  - id: openwiki-source-bb5257de7915f0d5811a3668
    resource: repo://packages/decodex-runtime/src/agent_host.rs
  - id: openwiki-source-29f4cda1fb00d446787d29b4
    resource: repo://packages/decodex-runtime/src/agent/grok.rs
  - id: openwiki-source-bdfe890816e2b13b8abd9ba5
    resource: repo://packages/decodex-runtime/src/agent/grok/acp.rs
  - id: openwiki-source-f9314012799bb1b041f5f117
    resource: repo://packages/decodex-runtime/src/agent/grok/cli.rs
  - id: openwiki-source-cf50185633c9a86a70525e0c
    resource: repo://packages/decodex-runtime/src/agent/tests/auth_recovery.rs
  - id: openwiki-source-19ebe537abb8a57fe49cf7f7
    resource: repo://packages/decodex-runtime/src/application.rs
  - id: openwiki-source-8dbf7a388d72f9dd8f089d79
    resource: repo://packages/decodex-runtime/src/bootstrap.rs
  - id: openwiki-source-f90f1100d3a4298852157117
    resource: repo://packages/decodex-runtime/src/conversation.rs
  - id: openwiki-source-16b41f5a82b1013da6e75392
    resource: repo://packages/decodex-runtime/src/shared_auth_coordinator.rs
generated: { by: "codex", at: "2027-01-02T09:46:59.246Z" }
---

# Account routing and recovery

## Service ownership

All verified ChatGPT accounts use the same sign-in and account controls. Decodex accepts OAuth and imported personal access tokens (PATs) across plans, including organization plans. An unknown plan name does not block a verified credential. OAuth can omit the plan. A PAT still requires a valid response from the native identity service.

A change of plan alone does not require another sign-in. Decodex retains a valid refreshed credential. Account identity, actual usage limits, enabled state and native permissions still determine which requests can run. An earlier rejected command can return its saved result when replayed. A new request uses current eligibility.

`AccountService` owns account credentials, automatic selection, and refresh coordination. Decodex selects accounts automatically for new work. It uses available quota and the account order to choose among eligible accounts. At startup, the service clears a manual account selection saved by an earlier release and keeps the configured order.

For an OAuth child process, Decodex passes the selected account to Codex once through `account/login/start`. The pinned [Codex protocol](https://github.com/openai/codex/blob/2c3aa99b28a441c46d5ccff3deb0e794d7cef93b/codex-rs/app-server-protocol/src/protocol/v2/account.rs#L100-L111) marks `chatgptAuthTokens` as internal. The process adapter keeps that wire format private. A bound child rejects a different provider account at login or refresh. A PAT child cannot enter this OAuth flow. Check both login and refresh with the signed component after an upgrade.

If you decline a **Codex MCP Credentials** prompt, check the [external MCP sign-in](../integrations/tools-plugins-and-apps.md#external-mcp-sign-in-on-macos) before changing accounts. An MCP connection and a Decodex account have separate authorization.

On macOS, **Settings → Accounts** also shows the local Grok Build sign-in. The signed CLI owns sign-in and the Ultra subscription. Use **Refresh Grok usage** for the weekly balance and reset time when available. Grok stays outside ChatGPT account selection. A [Grok contribution](../decisions/assistant-lifecycle.md#ask-grok-for-a-contribution) requires a new weekly usage check before the prompt. If a status check times out, refresh the balance. A timeout does not mean you used all your quota.

The Codex account switch changes the shared Codex sign-in. It holds a switch lock and a target account lock. Before writing the sign-in, the service checks the saved credential and live native processes, and verifies that the source has not changed. The command records the result after an exact readback. Clients receive the new account identity without credential values. The switch leaves Decodex's automatic account order and selection policy in place.

Same-account refresh converges on one token lineage. If native Codex rotates first, Decodex can adopt the valid non-older same-account winner instead of writing back a losing token or making another provider refresh. A changed source blocks a pending sign-in switch until the user reviews it. Stored observations are not authorization to redirect unrelated account APIs.

## Switch away from a downgraded or removed account

In Settings or Menu Bar, select the opposing arrows beside the account you want to use. The control is labeled **Switch Codex to this account**. After the plan changes, you can switch to or from the enrolled account. Decodex saves a newer valid sign-in for that account. The selected target must qualify for use.

You can keep using ChatGPT and Codex while the request waits. The service applies it when those apps and the Codex CLI stop using the shared sign-in. If you restart Decodex, the service resumes the waiting request. Select the target's arrows again to cancel a waiting request, or select another eligible account to change the target. Once the service starts applying the request, it must finish before you can change or cancel it.

If Decodex needs you to review the current sign-in, select the target's arrows again. For a shared Codex OAuth sign-in outside Decodex, the confirmation shows the current sign-in and the selected target. Select **Replace sign-in and switch** to replace that local sign-in. Select **Cancel** to keep it. Confirm with ChatGPT and Codex closed. If the sign-in changes before you confirm, select the target again and review the new sign-in.

In the CLI, run `decodex account switch-codex-account --account-id <TARGET> --idempotency-key <KEY>`. If the result is `shared_login_replacement_required`, review `source_label`. Run the same command for the same target with a new idempotency key and `--replace-shared-login <CONFIRMATION>`. Use the `confirmation` value from the result. Other enrolled accounts keep their saved credentials.

## Remove an account after a rejected refresh

Select **Remove account from Decodex**. Check the account name in the confirmation. Select **Remove account** to delete that account and its saved sign-in from Decodex, or select **Cancel** to keep them. You can remove an account after a rejected refresh without signing in again. The service checks the account revision and credential binding, marks that refresh failure as superseded and keeps its original reason. A repeat of the same removal command returns its saved result.

A pending operation or an ambiguous provider result blocks removal. Resolve that operation through its existing recovery flow. The shared Codex sign-in stays in place until you switch accounts.

## Imported ChatGPT personal access tokens

Decodex accepts native ChatGPT personal access token (PAT) credentials through the existing Codex-account import flow or an explicitly selected private credential file. The file format uses `decodex/account-credential-import/2`, provider `chatgpt`, and `personal_access_token`. Do not put a token in a command argument or a documentation example. Plugin setup still belongs to Codex for each account.

The account service obtains the account ID, user ID and plan from the fixed native ChatGPT `whoami` authority. It does not infer these values from an opaque token or accept mixed API-key, OAuth, Bedrock or agent-identity fields. FedRAMP metadata is not supported by this path. PAT records have no invented OAuth refresh token or access-token expiry.

For a retained account process, the exact selected credential is supplied through its private `CODEX_ACCESS_TOKEN` environment. Native `getAuthStatus` must confirm `personalAccessToken` with token output disabled. PAT startup does not use the OAuth JWT login or refresh callback. An explicit account refresh rechecks PAT identity; it does not rotate an OAuth refresh token.

Switching Codex to a PAT account uses the same checks for live native processes, source identity, and readback. It can recognize a previously imported PAT from the local exact credential binding without a network lookup on every observation. Import an unknown PAT in the shared native sign-in before using it to switch accounts. If a token is replaced outside Decodex, import the replacement rather than assuming that an old stored account binding has changed.

## Existing policies

Disabling the account that owns the shared Agent connection pauses new dispatches. The service waits for active work, voice and dictation to finish before it uses the existing handoff to select an enabled account. This keeps the draft model list usable without interrupting a turn or changing the shared Codex sign-in. If no eligible account remains, enable one in **Accounts**. The same notification wakes recovery.

Ordinary model requests and quota activation respect the reviewed native account and workspace/provider policy. Automatic quota activation remains supported. It reserves the observed expired weekly window before its minimal non-persistent request; an ambiguous or completed attempt is not blindly repeated against the same reset window. Reset Card redemption is a separate explicit action with its own durable result.

For every plan, credit and usage actions open personal settings. Decodex does not open administrator billing pages or request credit or usage increases from an organization owner. Unsupported buttons in a provider notice do not suppress model restrictions or fallback information. Decodex rechecks the account, revision and current notice before preparing an action.

A missing peak statistic stays unknown. Keep credential values out of routing feedback and diagnostics.

## Usage refresh

The daemon checks usage for each account. Settings and Menu Bar share the result. An account is active when a ready Codex process uses it or it matches the shared Codex sign-in. The daemon checks activity locally at least every 15 seconds during normal operation. A local activity check by itself makes no provider request.

For an existing Codex connection, the daemon first checks the account, user, credential and revision. It calls `account/rateLimits/read` only for a match. A connection change invalidates the read. The daemon can use the account API directly when there is no eligible connection or no usable native summary. If Codex reports an ambiguous internal error on the summary, the daemon checks the HTTP status once. Only a confirmed 401 can trigger an authorization retry. A native `account/rateLimits/updated` event can request a fresh check after at least five seconds. Its payload cannot replace a verified account observation.

For active accounts, follow the Codex terminal client's `rate_limit_refresh_interval`. Use the higher **percentage used** in the current five-hour and seven-day windows. Ignore expired windows. Decodex has no separate model-specific quota window.

| Usage | Wait after the last check finishes |
| --- | --- |
| Below 75% or unknown | 60 seconds |
| 75% to below 90% | 30 seconds |
| 90% to below 99% | 15 seconds |
| 99% or more | 5 seconds |

Decodex waits **120 seconds** for an inactive account at any usage level. This reduces background requests and leaves time to retry before the five-minute routing limit. For example, an account with 8% of its weekly allowance left and 50% of its five-hour allowance left uses a 15-second interval while active. It uses 120 seconds while inactive.

A failure or timeout also starts a new wait. Checks for one account cannot overlap. Startup, sign-in and reset actions can request an earlier check. Repeated requests during a check share one follow-up. Routine checks less than a minute after a detail read skip profile and Reset Card detail requests. Authentication recovery can require a full read.

See the [daemon schedule](../../packages/decodex-runtime/src/account_observation.rs), [account activity and routing rules](../../packages/decodex-runtime/src/account_service.rs), [model catalog](../workflows/models-and-settings.md#model-catalog-and-startup) and [upgrade checks](../testing/upstream-acceptance-boundaries.md#usage-and-model-refresh).

## Usage credits and startup recovery

An account can use existing credits after the provider confirms that the included allowance is exhausted. The service uses the credit availability flags from the same identity-checked observation. Workspace credit depletion, workspace usage limits and spending controls still block new requests. Decodex displays usage credits separately from the five-hour and weekly allowances and from Reset Cards.

Settings and Menu Bar show one **Credits** row only when the provider reports a positive numeric balance. Both show `<1` for a balance below one credit so that a fraction never appears as a full credit. At one credit or more, Decodex rounds the displayed count to the nearest whole credit. The row is absent when the balance is zero, negative, or unavailable.

While Accounts is open in Settings or Menu Bar, the desktop waits for the service’s account observations. It refreshes visible balances without requiring you to expand an account. Ready account controls stay available during this refresh. Starting an account command discards any pending background list read and ignores later results from that read.

The same row includes the approximate US dollar usage value in parentheses. A row can read `Credits 123 (≈ $4.93)`. The estimate uses the full reported balance at $0.04 per credit, based on the paired Codex Standard token rates. The account’s checkout shows the purchase price for its plan and currency. [Codex token rates](https://learn.chatgpt.com/docs/pricing#token-rates) [Buying usage credits](https://help.openai.com/en/articles/12642688-using-credits-for-flexible-usage-in-chatgpt-personal-plans)

If an account limit prevents reconnection, or if Decodex cannot verify the limit, open the bell. Select **Accounts** under **Usage limits**. The message distinguishes a confirmed limit from a failed check. It appears only in Accounts while that page is open. It clears when the workspace recovers.

You can still read the last confirmed workspace. At cold startup, Decodex waits for native archive confirmation before it shows saved history. If you try to send during an outage, the draft stays in the editor. Review it and send it yourself after recovery. For a connection failure before the first workspace loads, select **Retry** or **Install Codex App Server** on the opening screen.

The public local socket regression checks that a cold workspace with unverified quota returns the account recovery response without an Agent client or a process binding.

## Account rows and details

The macOS status item opens an NSH popup in the desktop process. Settings and Menu Bar use the same account controller, sign-in sessions, quota meters and Reset Card operations. Account cards use the selected native material.

If Decodex is still reading the account list during startup, the first click waits for up to 350 ms. Click the status item again to cancel the opening. A ready list opens immediately. If the read takes longer, the panel shows a loading state. The unavailable message indicates a failed read or connection. When Menu Bar is enabled, a background read prepares the current sign-in highlight for the first opening.

The popup uses the visible display area below the status item. The toolbar stays available when you scroll a long account list.

Use the controls beside each account to switch the Codex sign-in, change availability in Decodex or remove the account. If the account itself needs a new sign-in, a warning replaces the quota meters. Select **Sign in again** or **Remove account from Decodex**. To reorder accounts, drag the handle or focus it and press Option-Up or Option-Down.

Select the account name to show or hide activity and Reset Cards. You can keep several accounts open. Selecting a metric or the chart keeps the account open.

The meters can use a newer reading from the card inventory for the same account and revision. A pending or unconfirmed reset stays with the account when you close its details. See [Reset Cards](reset-cards.md) for confirmation and recovery.

The **5h** and **7d** meters show the remaining allowance. A dash indicates unknown usage. A window that does not apply has no row. The **Credits** row appears for a positive numeric balance. Settings and Menu Bar size the time column for the longest local reset date in the list. If the row is too narrow, the date moves below the meter. The label, bar and percentage stay together.

Foundation formats quota resets and card expiry dates with the macOS locale, time zone and hour cycle. The meter measures and draws the dates with the same font and tabular digits. Single-digit days have no extra padding. The bar can shrink to keep the full date on one line.

Settings and Menu Bar share the usage chart’s blue-gray for affirmative account controls and healthy quota meters. Both views use the same color for their usage charts. Warning and critical quota states retain their own colors.

During sign-in, the toolbar shows **Cancel**. When a link or device code becomes available, the toolbar also shows **Copy link** or **Copy code** and **Open sign-in page**. These actions fit within the minimum window width.

The **Sign in again** control shows a person with a plus sign. **Switch Codex to this account** uses opposing arrows in every state. The current account shows blue-gray arrows on a highlighted background. When a switch is pending, its target gets a lighter background and the current account keeps its highlight. The stronger highlight moves when the service confirms the new sign-in. The open menu reads the pending request first, then the current sign-in and account revisions together. It ignores replies from earlier reads. A missing command response releases the command lock at its deadline. The desktop checks the service for the pending request and current sign-in.

A temporary command lock pauses related account actions. Wait for the server result before starting another change.

Open an account to see **Total tokens**, **Daily peak**, **Streak** and **Longest task** when available. Streak combines the current and best values. The columns can wrap in a narrow window. An account with daily records also shows a usage chart. Missing metrics stay absent. Activity must match the account and its current revision.

When Menu Bar is enabled, Decodex prepares the overview after the service connects. It reads saved account profiles with email addresses hidden by default.

The overview adds the daily token counts from the latest readable profiles in the account pool. A ready total appears on the first frame of the menu. If the initial reads are still in progress, the total can appear the next time the menu opens, so the account rows stay in place as those reads finish. Once the total appears, the overview keeps it visible while usage reloads for the same profile and account pool. A different profile or account pool requires a new total. Open an account to see its own usage. Each chart covers the 36 calendar days through its latest record. A short mark indicates a day with zero or missing usage. Hover over a bar to see its date and exact token count. A profile without daily records has no chart.

Run `cargo +stable test --locked -p decodex-client --bin decodex-client menu::`. Verify popup sizing, placement on each display, sparse usage days and changes to the account pool. Select **Show in menu bar** in General settings. Click the cloud to open the account summary. Click it again to close the summary. Right-click or Control-click the cloud to open the shortcut menu. Select **Accounts…** to open account settings. Turn the status item off and on. Check that only one cloud appears.

## Saved activity status

The daemon schedules the first observation. While the desktop waits, it uses readable saved activity. If an expanded account has no saved activity, it can show a loading indicator. A pending observation or a changed account is eligible for another cache read after two seconds. After a temporary failure, retain saved activity only for the same account and revision. Use **Refresh activity for all accounts** to retry through the same observation loop. The retry does not sign in or enable a disabled account.

If a refresh fails, you can still read saved activity. In Settings, select and copy the message beside the account. In Menu Bar, hover over or select **Account status**. The explanation closes when the message changes or clears. An operation without a matching account uses the toolbar. While Settings shows Accounts, the notification list omits the same account notices.

A switch that needs review shows the available action. Check the current Codex sign-in before confirming replacement.

If only the activity refresh needs authentication, select **Sign in again** beside that account. The client sends the account ID and revision to the existing login service. The account keeps its local controls and quota meters. A rejected or ambiguous refresh, unauthorized access or rejection after refresh can require a new sign-in. A busy credential or a temporary provider failure alone does not.

Use the workspace example with `--accounts --activity-errors --cards` in an isolated profile. North Lab shows saved activity after a refresh failure. South Lab offers **Sign in again**. Check the quotas, account controls and dates at the minimum window width. Check the signed app separately with a normal account, an unavailable quota window and a rejected refresh.

## Retired provider recovery recording

The user removed new AWS/Bedrock provider authentication recovery history recording. `modelProvider/authRecoveryStarted` and `modelProvider/authRecoveryCompleted` no longer create local provider recovery receipts. Existing `auth_recovery` history remains readable after restart. This does not disable native authentication, native retry authority, general login diagnostics or account selection.

The retirement regression checks ignored new notifications, no outgoing work and readable pre-retirement history. It is not a live AWS login test.

## Navigation and evidence

See [account lifecycle authority](../specifications/account-lifecycle-authority.md), [login authority](../specifications/account-login-authority.md), [weekly activation](quota-activation.md), [Reset Cards](reset-cards.md), and [local database operations](local-database.md).
