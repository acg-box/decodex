---
type: Reference
title: "Reset Card operation"
description: "Account details disclosure, explicit card confirmation, and durable service-owned redemption and recovery."
tags: [decodex, accounts, operations, reset-cards]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-22T09:51:36.151Z
sources:
  - id: openwiki-source-660e888c9c52a31c6c8dcd72
    resource: repo://apps/decodex-client/src/accounts.rs
  - id: openwiki-source-468a746529736fa47323a49d
    resource: repo://apps/decodex-client/src/accounts/activity.rs
  - id: openwiki-source-7c6f8b66f25c1483741cc782
    resource: repo://apps/decodex-client/src/accounts/cards.rs
  - id: openwiki-source-1beccff93448effe69dc3a47
    resource: repo://apps/decodex-client/src/accounts/journal.rs
  - id: openwiki-source-9b3f5b35f07158742ee02291
    resource: repo://apps/decodex-client/src/accounts/service.rs
  - id: openwiki-source-6230c010baca677fa60c32c1
    resource: repo://crates/decodex-protocol/src/client.rs
  - id: openwiki-source-d99870a603f95fac1e865fb2
    resource: repo://crates/decodex-runtime/src/account_launch/api_reset_card.rs
  - id: openwiki-source-5adf0ec82b5e2c2f06b583cb
    resource: repo://crates/decodex-runtime/src/account_observation.rs
  - id: openwiki-source-b931569075c8af059aefa4d2
    resource: repo://database/src/reset_cards.rs
generated: { by: "codex", at: "2026-12-22T09:51:36.151Z" }
---

> Current scope: Reset Card redemption is available in Accounts and the explicit CLI, with durable account-scoped recovery. The embedded schema owns the redemption ledger and separate weekly activation records. The source/release comparison below is a version-bound implementation receipt, not a statement of the currently installed Codex version. Quota refill animation displays confirmed results; it does not redeem a card. See [Weekly activation](quota-activation.md).

# Reset Card operation

Reset Cards are required Decodex functionality. They are not part of the retired
Managed Repository or GitHub effect layers.

## Find and use a card

Select an account name in Settings or Menu Bar to see its activity and Reset Cards. You can open multiple accounts. The drag handle changes account order.

Check the account and local expiry. Select the card once. The same card now shows **Use card** and the seconds left. Press it again in the same panel before the five seconds expire. To cancel, let the countdown expire. The client checks the account revision, card and eligibility again. You cannot undo redemption.

There is no separate Reset Cards expand button or manual refresh button in the compact account details. Inventory and operation-state reads remain service-backed. The CLI offers `reset-card list`, `use`, and `status`. The `use` command requires an explicit account revision, descriptor, and request key.

Expanding an account requests its inventory and latest operation through the service. Observation changes trigger a refresh. An unresolved prior request can block use even when inventory is available. **Checking reset cards…** can appear while the client checks the inventory. The initial check can retry for up to 20 seconds. An incomplete inventory and an unavailable prior result have separate messages.

Check the account details for incomplete inventory and pending operations. Closing a view does not change the service receipt.

## Ownership and safety

The service owns the operation in SQLite. It holds the account
mutation lock while it validates credentials, revision, and the exact card. It
rejects incomplete inventory, duplicate descriptors, expired cards, and a changed
account or private credit ID. Account health does not depend on an optional Codex
process. No credential refresh or account switch occurs inside a redemption.

The service commits a `sending` barrier before one HTTP POST. Redirects and HTTP
retries are disabled. It passes both the durable request key and the exact private
credit ID to the provider. It never chooses another card when the first fails.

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

After a restart, expanding the account reads pending records for the selected profile and server. The client checks the original request key. It keeps the record for missing, ambiguous and unavailable results.

Run `cargo +stable test --locked -p decodex-client --bin decodex-client accounts::` to check journal ownership, overlapping requests and uncertain results. Use isolated fixtures for interaction checks.

The current schema owns pending operations and redemption evidence. Preserve that evidence; never clear it to force another attempt. A retired upgrade chain is not needed for current operation recovery.

## Provider contract and validation boundary

The implementation was compared with official `openai/codex` commit
`a2de8fedcc3abe3cdde09b43515db820fb6b95b5`, including backend-client
`rate_limit_resets.rs` and its tests. The historical `codex-cli 0.155.0-alpha.9.2`
experimental app-server schema also exposes reset-credit consumption. Decodex
uses the same backend contract through its existing account API owner so an
explicit account-pool operation does not depend on starting a Codex process.

Tests use fabricated credits, a provider with no HTTP client, and temporary SQLite
roots. They exercise exact selection, duplicate requests, response loss, restart,
receipt recovery, current schema validation, and UI refusal states. They must not redeem real
credits or open the user's product database. Mock validation does not claim live
redemption acceptance.
