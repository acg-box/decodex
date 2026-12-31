---
type: Reference
title: "Reset Card operation"
description: "Account details disclosure, explicit card confirmation, and durable service-owned redemption and recovery."
tags: [decodex, accounts, operations, reset-cards]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-31T19:49:43.277Z
sources:
  - id: openwiki-source-1c26d6a6c6ca0bf8e6f81960
    resource: repo://apps/decodex-client/examples/workspace.rs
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
  - id: openwiki-source-7eb1f2d80cf296269e624ba4
    resource: repo://apps/decodex-client/src/accounts/cards/receipt.rs
  - id: openwiki-source-206304a6393cfea6baea6483
    resource: repo://apps/decodex-client/src/accounts/cards/strip.rs
  - id: openwiki-source-1beccff93448effe69dc3a47
    resource: repo://apps/decodex-client/src/accounts/journal.rs
  - id: openwiki-source-9b3f5b35f07158742ee02291
    resource: repo://apps/decodex-client/src/accounts/service.rs
  - id: openwiki-source-11b45efed81072ca9b970974
    resource: repo://apps/decodex-client/src/menu.rs
  - id: openwiki-source-0065b7ba52ef388a466ae5a2
    resource: repo://apps/decodex-client/src/settings.rs
  - id: openwiki-source-e15829c84ad282e669ea53fe
    resource: repo://packages/decodex-database/src/reset_cards.rs
  - id: openwiki-source-c1b666f83406859faaeb3ba7
    resource: repo://packages/decodex-protocol/src/client.rs
  - id: openwiki-source-bd265a6114a4e652895641df
    resource: repo://packages/decodex-runtime/src/account_api.rs
  - id: openwiki-source-2069ad729d135377ded7d4d3
    resource: repo://packages/decodex-runtime/src/account_api/activation.rs
  - id: openwiki-source-39f06ed8128df904a8a84a2e
    resource: repo://packages/decodex-runtime/src/account_api/connected.rs
  - id: openwiki-source-eb20e8c63394f3df6c96cfb3
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_quota_tests.rs
  - id: openwiki-source-cb469bf62a924eff4e5b46d8
    resource: repo://packages/decodex-runtime/src/account_launch/api_reset_card.rs
  - id: openwiki-source-e523cd94da9cdd802a8736fa
    resource: repo://packages/decodex-runtime/src/account_observation.rs
generated: { by: "codex", at: "2026-12-26T20:09:52.047Z" }
---

> The service records each redemption separately from [weekly activation](quota-activation.md). The client displays the result and reads the current allowance.

# Reset Card operation

Select a card in Accounts, Menu Bar or the CLI to reset an account’s usage limits. Redemption is permanent.


## Find and use a card

Open the account name in Settings or Menu Bar. The activity graph and dates share this control. You can keep more than one account open. To reorder accounts, drag the separate handle.

1. Find **Reset cards** in Settings or **Reset** in Menu Bar. Check the local expiry or **No expiry**. In a narrow menu, use the arrows or scroll sideways. The first press on a partly visible date brings it into view.
2. Press the date. The same button shows **Confirm** and a five-second countdown. To cancel, press Escape, close the row or wait for the countdown to end.
3. Check the account and the expiry. Press the same button again in the same view before the countdown ends. The client checks the account revision, date and eligibility again before dispatch.

The selected date stays in place. It shows **Using…** during dispatch and **Wait…** while the service checks the request. You do not need to confirm again. Hover over the status to see the expiry. A confirmed reset shows a checkmark and **Used** for 1.2 seconds. The list then shows the current inventory. The quota bars animate only a confirmed increase for the matching request. Reading an old receipt does not repeat the effect.

If the provider refuses the card, the message identifies its expiry and says that no card was used. The date stays disabled until a complete inventory arrives. Other eligible cards remain available. After the message disappears, hover over the disabled date or read its accessible name to check the result. **No reset cards available** requires a complete inventory that reports zero cards.

There is no separate Reset Cards expand button or manual refresh button in the compact account details. Inventory and operation-state reads remain service-backed. The CLI offers `reset-card list`, `use`, and `status`. The `use` command requires an explicit account revision, descriptor, and request key.

Expanding an account requests its inventory and latest operation through the service. Observation changes trigger a refresh. An unresolved prior request can block use even when inventory is available. **Checking reset cards…** can appear while the client checks the inventory. The initial check can retry for up to 20 seconds. An incomplete inventory and an unavailable prior result have separate messages.

If the status is uncertain, check this account before you try another card. Closing the menu does not cancel a submitted request. See [account status](accounts-and-routing.md#account-rows-and-details).

## Ownership and safety

The service owns the operation in SQLite. It holds the account
mutation lock while it validates credentials, revision, and the exact card. It
rejects incomplete inventory, duplicate descriptors, expired cards, and a changed
account or private credit ID. Account health does not depend on an optional Codex
process. No credential refresh or account switch occurs inside a redemption.

For an eligible connection, the service uses the native usage summary to read the available count. It requests details only for a positive count. An incomplete list cannot override that count or authorize a redemption.

The service commits a `sending` barrier before one HTTP POST. Redirects and HTTP
retries are disabled. It passes both the durable request key and the exact private
credit ID to the provider. It never chooses another card when the first fails.

The pinned Codex client can follow HTTP 307 and 308 redirects and send the POST body a second time. Decodex uses its direct account client for the single redemption attempt, even when the inventory came from Codex.

A response with `reset`, `already_redeemed`, `nothing_to_reset`, or `no_credit` is
stored as a receipt. Local completion can resume after a crash without another
provider call. Quota and inventory observations refresh separately. Their failure
does not repeat a successful redemption.

A timeout, lost response, or crash after the send barrier leaves an uncertain
operation. The service does not resend it, and it blocks new redemptions for that
account. Refresh can recover a receipt if the original request finishes later.
An uncertainty that survives service restart stays blocked; do not delete the
ledger or choose another request key to force a retry. This conservative behavior
can require provider-side confirmation before a future recovery feature resolves
it. No automatic recovery spends a card.

Settings and Menu Bar use the same Rust controls and reset client. Before dispatch, the client saves the authority, account, revision, card descriptor and request key. It holds the private journal lock until the service returns an acknowledgement, a rejection, or a transport result. The protocol distinguishes a request that never reached the send step from one that may already have been dispatched.

The existing journal is `~/Library/Application Support/Decodex/reset-card-pending-v1.json`. Its schema is `decodex/reset-card-pending/2`, and it can hold up to 64 saved attempts. The Rust journal validates identities and ownership, detects duplicate targets, and replaces the file atomically. Unknown schemas, inconsistent records and unsafe file permissions block writes. Valid records in a damaged document can still identify the requests to check.

At startup and on account refresh, the client checks pending records for the selected profile and server, even with the rows closed. It checks the original request key. A missing, ambiguous or unavailable result keeps that record. A confirmed terminal result, a rejection or a definite failure before dispatch releases the exact record. Recovery never submits another redemption.

Run `cargo +stable test --locked -p decodex-client --bin decodex-client accounts::` to check journal ownership, overlapping requests and uncertain results. Use isolated fixtures for interaction checks. The workspace example accepts `--accounts --cards --sample-resets`. North Lab simulates a reset and South Lab simulates an unavailable card. Use only an isolated client profile and home directory.

Preserve the operation and its evidence for recovery. Never remove the journal or ledger to force a retry.

## Provider contract and validation boundary

The [selected Codex protocol](https://github.com/openai/codex/blob/2c3aa99b28a441c46d5ccff3deb0e794d7cef93b/codex-rs/app-server-protocol/src/protocol/common.rs#L1550)
exposes `account/rateLimitResetCredit/consume` in the stable schema. See the
[native service checks](../testing/upstream-acceptance-boundaries.md#current-fixed-development-qualification)
for the source and installed binary comparison. Decodex
uses the same backend contract through its existing account API owner so an
explicit account-pool operation does not depend on starting a Codex process.

Ledger tests use fabricated credits, a provider with no HTTP client and temporary SQLite
roots. They exercise exact selection, duplicate requests, response loss, restart,
receipt recovery, current schema validation, and UI refusal states. They must not redeem real
credits or open the user's product database. Mock validation does not claim live
redemption acceptance.

The transport test runs the production account client against a local server. It
checks that the client sends one POST with the selected test card and request key
for each response (HTTP 200, 307, 308 and 503). Only HTTP 200 confirms a reset
in this test.
