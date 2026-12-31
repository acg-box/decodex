---
type: Reference
title: "Weekly quota activation"
description: "Weekly quota activation"
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-31T19:49:43.277Z
sources:
  - id: openwiki-source-660e888c9c52a31c6c8dcd72
    resource: repo://apps/decodex-client/src/accounts.rs
  - id: openwiki-source-14c689e3eea99a411cf50ccb
    resource: repo://packages/decodex-database/schema.sql
  - id: openwiki-source-5130c93288c7e1d10efc112f
    resource: repo://packages/decodex-database/src/quota_activation.rs
  - id: openwiki-source-ec527a8554955e883d78f3f0
    resource: repo://packages/decodex-database/src/schema.rs
  - id: openwiki-source-2069ad729d135377ded7d4d3
    resource: repo://packages/decodex-runtime/src/account_api/activation.rs
  - id: openwiki-source-1c19706761b5f3b3a0ceb30f
    resource: repo://packages/decodex-runtime/src/account_launch/activation_policy_native_tests.rs
  - id: openwiki-source-57a242237f457e1201721c6b
    resource: repo://packages/decodex-runtime/src/account_launch/activation_policy.rs
  - id: openwiki-source-215e2b7e6126154674386b68
    resource: repo://packages/decodex-runtime/src/conversation/model_catalog.rs
generated: { by: "codex", at: "2026-12-31T19:49:43.277Z" }
---

# Weekly quota activation

## Purpose and trigger

A weekly provider reset can expire without advancing until the account makes a request. The service can send one small background Responses request to activate that window. This is separate from redeeming a Reset Card. Each enabled account has its own window. Starting an eligible window cannot move a countdown that already runs, synchronize accounts or change the five-hour limit.

Activation can follow either an expired seven-day reset timestamp or a floating reset that keeps moving approximately seven days ahead. The store compares samples at least 30 seconds apart, with a 15-second clock tolerance, to identify a floating window. Percentages do not trigger activation. The account must remain enabled at the observed revision and the `auto_activate_quota` preference must be enabled. Other known quota or observation failures can block sending.

## Ownership and outcome

`AccountApiRuntime::observe_and_activate` reuses the existing credential lock and refresh owner. The short-lived signed Codex process reads the policy and the OpenAI `model/list` catalog with the same account and workspace. Prefer the visible default. If the catalog lists no default, use its first visible model. A fixed model ID can outlive its availability to that account. Ask for low reasoning effort only when the catalog supports it. If discovery fails, send no model request. Shut down the native process before the direct Responses request. SQLite reserves the account/reset attempt before the network effect. Successful and ambiguous attempts remain suppressed for the reserved window. A floating window stays reserved until a real countdown starts, including after a restart. Known rejections have bounded backoff. A missing receipt does not authorize another attempt.

The request is intentionally minimal and non-persistent. It uses subscription quota but stores no prompt/response conversation. After the attempt, read the provider limits again. Only the provider can confirm a new countdown. Different reset times alone do not indicate a failed activation.

## Controls and tests

Use **Settings > Accounts > Auto-activate weekly quota** to change the preference. Changes remain revision-guarded service state. `packages/decodex-database/schema.sql` defines `account_quota_activation`. Startup verifies the current schema. Tests in `packages/decodex-database/src/quota_activation.rs` cover reset progression, duplicate suppression and preference fences. Runtime tests cover the minimal request and outcome classification without spending a real account's quota. The signed Codex 0.181.0-alpha.34 check at `ca3330cf1adbff537f9e28969c3708981d73b88f` covers the account-bound policy and native catalog. Discovery alone does not prove that the next weekly activation will succeed.

See [Reset Cards](reset-cards.md) and [Local database operations](local-database.md).
