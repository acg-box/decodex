---
type: Reference
title: "Weekly quota activation"
description: "Weekly quota activation"
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2026-12-29T16:38:29.001Z
sources:
  - id: openwiki-source-660e888c9c52a31c6c8dcd72
    resource: repo://apps/decodex-client/src/accounts.rs
  - id: openwiki-source-b52eea0658a5f27f944ae338
    resource: repo://crates/decodex-runtime/src/account_api/activation.rs
  - id: openwiki-source-1388029ac41352702c07469f
    resource: repo://crates/decodex-runtime/src/account_launch/activation_policy_native_tests.rs
  - id: openwiki-source-6c8d2efdbf89ccf02451df41
    resource: repo://crates/decodex-runtime/src/account_launch/activation_policy.rs
  - id: openwiki-source-30e52b0ee83f8ef6ee2ae7ef
    resource: repo://crates/decodex-runtime/src/conversation/model_catalog.rs
  - id: openwiki-source-003f00974f49a9f106bbcbea
    resource: repo://database/schema.sql
  - id: openwiki-source-9b561c5dd3054cdff0599fb9
    resource: repo://database/src/quota_activation.rs
  - id: openwiki-source-dc8958560b1230967470835f
    resource: repo://database/src/schema.rs
generated: { by: "codex", at: "2026-12-29T16:38:29.001Z" }
---

# Weekly quota activation

## Purpose and trigger

A weekly provider reset can expire without advancing until the account makes a request. The service can send one small background Responses request to activate that window. This is separate from redeeming a Reset Card. Each enabled account has its own window. Starting an eligible window cannot move a countdown that already runs, synchronize accounts or change the five-hour limit.

Activation can follow either an expired seven-day reset timestamp or a floating reset that keeps moving approximately seven days ahead. The store compares samples at least 30 seconds apart, with a 15-second clock tolerance, to identify a floating window. Percentages do not trigger activation. The account must remain enabled at the observed revision and the `auto_activate_quota` preference must be enabled. Other known quota or observation failures can block sending.

## Ownership and outcome

`AccountApiRuntime::observe_and_activate` reuses the existing credential lock and refresh owner. The short-lived signed Codex process reads the policy and the OpenAI `model/list` catalog with the same account and workspace. Prefer the visible default. If the catalog lists no default, use its first visible model. A fixed model ID can outlive its availability to that account. Ask for low reasoning effort only when the catalog supports it. If discovery fails, send no model request. Shut down the native process before the direct Responses request. SQLite reserves the account/reset attempt before the network effect. Successful and ambiguous attempts remain suppressed for the reserved window. A floating window stays reserved until a real countdown starts, including after a restart. Known rejections have bounded backoff. A missing receipt does not authorize another attempt.

The request is intentionally minimal and non-persistent. It uses subscription quota but stores no prompt/response conversation. After the attempt, read the provider limits again. Only the provider can confirm a new countdown. Different reset times alone do not indicate a failed activation.

## Controls and tests

Use **Settings > Accounts > Auto-activate weekly quota** to change the preference. Changes remain revision-guarded service state. `database/schema.sql` defines `account_quota_activation`. Startup verifies the current schema. Tests in `database/src/quota_activation.rs` cover reset progression, duplicate suppression and preference fences. Runtime tests cover the minimal request and outcome classification without spending a real account's quota. The signed Codex 0.181.0-alpha.34 check at `ca3330cf1adbff537f9e28969c3708981d73b88f` covers the account-bound policy and native catalog. Discovery alone does not prove that the next weekly activation will succeed.

See [Reset Cards](reset-cards.md) and [Local database operations](local-database.md).
