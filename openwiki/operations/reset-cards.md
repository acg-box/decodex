---
type: Reference
title: "Reset Card operation"
description: "Account details disclosure, explicit card confirmation, and durable service-owned redemption and recovery."
tags: [decodex, accounts, operations, reset-cards]
sources:
  - id: openwiki-source-fecafeb22abda7dad3877372
    resource: repo://apps/decodex-gpui/src/account_feedback.rs
  - id: openwiki-source-80ec6f0056f9ccae9d3c912e
    resource: repo://apps/decodex-gpui/src/menubar_panel/account.rs
  - id: openwiki-source-494b57dc3d8d67907c8bc8c2
    resource: repo://apps/decodex-gpui/src/menubar_panel/notice.rs
  - id: openwiki-source-9d711254570d577c97c88bbf
    resource: repo://apps/decodex-gpui/src/quota_meter.rs
  - id: openwiki-source-90ad1ff2b8e0557b9e183dea
    resource: repo://apps/decodex-gpui/src/reset_card_journal.rs
  - id: openwiki-source-6d95774294f027cf4ca31b69
    resource: repo://apps/decodex-gpui/src/shell_menubar_accounts.rs
  - id: openwiki-source-4b6e253ef76717138b4dd66e
    resource: repo://apps/decodex-gpui/src/shell_reset_cards.rs
  - id: openwiki-source-1291f5243fa6c9cb52149bda
    resource: repo://apps/decodex-gpui/src/shell.rs
  - id: openwiki-source-6230c010baca677fa60c32c1
    resource: repo://crates/decodex-protocol/src/client.rs
  - id: openwiki-source-d99870a603f95fac1e865fb2
    resource: repo://crates/decodex-runtime/src/account_launch/api_reset_card.rs
  - id: openwiki-source-5adf0ec82b5e2c2f06b583cb
    resource: repo://crates/decodex-runtime/src/account_observation.rs
  - id: openwiki-source-b931569075c8af059aefa4d2
    resource: repo://database/src/reset_cards.rs
generated: { by: "codex", at: "2026-12-08T17:22:34.926Z" }
verified:
  - by: openwiki/0.9.0
    at: 2026-12-08T17:22:34.926Z
---

> Current scope: Reset Card redemption is available in Accounts and the explicit CLI, with durable account-scoped recovery. The embedded schema owns the redemption ledger and separate weekly activation records. The source/release comparison below is a version-bound implementation receipt, not a statement of the currently installed Codex version. Quota refill animation displays confirmed results; it does not redeem a card. See [Weekly activation](quota-activation.md).

# Reset Card operation

Reset Cards are required Decodex functionality. They are not part of the retired
Managed Repository or GitHub effect layers.

## Find and use a card

In Accounts or Menu Bar, click the account summary to open its details. The activity graph and Reset Cards share this disclosure. Expanded reading areas keep the normal cursor. Settings labels the Reset Cards below the chart, and Menu Bar puts them in a compact strip. Multiple accounts can stay open at the same time. Drag the separate handle to change account order. Only the account summary toggles its details.

Each card shows its expiry. On macOS, expiry and quota-reset labels use the system locale, hour-cycle preference and time zone. Single-digit calendar days use a digit-width space so dates keep their columns; the native expiry instant is unchanged. Click a card once to show the confirmation countdown, then click the same card again within five seconds to use it. Confirmation expires without dispatch. The UI checks the exact account, revision, descriptor and current eligibility again before use. A confirmed result can animate the quota fill; the animation itself has no redemption authority.

There is no separate Reset Cards expand button or manual refresh button in the compact account details. Inventory and operation-state reads remain service-backed. The CLI offers `reset-card list`, `use`, and `status`; `use` requires an explicit account revision, descriptor, and request key.

Inventory requests read the daemon cache. If the cache is empty before the first observation starts, the read wakes the existing background observer. The desktop waits up to 20 seconds before warning about an empty cache or a failed status lookup with no known unresolved reset. It retries every two seconds during this period. Changes to the account observation also trigger another read of missing or failed inventory. A confirmed provider observation failure shows a warning beside the Reset Cards. Use of a card stays blocked if its status cannot be verified.

When the Menu Bar opens, it waits for a fresh read before it shows any cached Reset Card availability warning. If a read already in progress returns an availability warning for one of these accounts, the desktop reads that account again before showing the warning. The desktop keeps any cached card and quota information while the read is pending. Warnings about a known unresolved reset or a recovery journal problem are visible immediately.

In Settings, general account feedback appears inline beside its account, with readable text and a severity icon. Menu Bar uses a compact warning popover; click its icon to read it and click outside to close it. Closing presentation does not clear an unresolved operation. See [account presentation](accounts-and-routing.md#account-rows-and-details) and [menu focus and motion](../architecture/desktop-workspace.md#menu-focus-and-account-motion).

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

After a restart, Rust reads pending records for the selected profile and server in the background. It checks the original request key. The same check continues while the menu is closed. A confirmed terminal result retires its exact record. An ambiguous, missing or unavailable result keeps the record for another status read. A definitive pre-send failure or explicit rejection releases a newly recorded intent. Recovery never generates a replacement key or sends the redemption again.

Run `cargo +stable test --locked -p decodex-gpui --bin decodex-gpui shell::reset_cards` for cache warmup, confirmation, account disclosure and journal checks. The test `opening_the_menu_rechecks_cached_warnings_before_showing_them` checks that both cached warnings stay hidden when the menu opens, a late warning from an older read stays hidden, and only a fresh failure shows an availability warning. The test also checks that an unresolved reset stays visible when the menu opens. The journal tests cover locking across processes, damaged records and legacy intents.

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
