---
type: Reference
title: "Account lifecycle authority"
description: "Service-owned account effects, synchronous routing and exact credential refresh convergence."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-01T06:41:39.431Z
sources:
  - id: openwiki-source-230c7c1843682509316cd745
    resource: repo://apps/decodex-cli/tests/account_route_process.rs
  - id: openwiki-source-9b3f5b35f07158742ee02291
    resource: repo://apps/decodex-client/src/accounts/service.rs
  - id: openwiki-source-4ea65c0033d3469b75f5e187
    resource: repo://packages/decodex-database/src/account_lifecycle.rs
  - id: openwiki-source-ec527a8554955e883d78f3f0
    resource: repo://packages/decodex-database/src/schema.rs
  - id: openwiki-source-c1b666f83406859faaeb3ba7
    resource: repo://packages/decodex-protocol/src/client.rs
  - id: openwiki-source-5bf626b6c0ea6d600f479b57
    resource: repo://packages/decodex-protocol/src/wire.rs
  - id: openwiki-source-ffda95a6f9f235745a78f003
    resource: repo://packages/decodex-runtime/src/account_launch/process_refresh_native_tests.rs
  - id: openwiki-source-fbc12350eba748bf2f78d224
    resource: repo://packages/decodex-runtime/src/account_service.rs
  - id: openwiki-source-a70432b2af3bceedf0a277c7
    resource: repo://packages/decodex-runtime/src/account_service/deferred_switch.rs
  - id: openwiki-source-c6ba540373e6645de7a56c7c
    resource: repo://packages/decodex-runtime/src/account_service/tests/credential_identity.rs
  - id: openwiki-source-19ebe537abb8a57fe49cf7f7
    resource: repo://packages/decodex-runtime/src/application.rs
  - id: openwiki-source-973364d9a37fc84f231cc623
    resource: repo://packages/decodex-runtime/src/auth_projection.rs
  - id: openwiki-source-f90f1100d3a4298852157117
    resource: repo://packages/decodex-runtime/src/conversation.rs
  - id: openwiki-source-16b41f5a82b1013da6e75392
    resource: repo://packages/decodex-runtime/src/shared_auth_coordinator.rs
generated: { by: "codex", at: "2027-01-01T06:41:39.431Z" }
---

# Account lifecycle authority

## Owners

`AccountService` is the sole coordinator for durable account lifecycle and credential effects. SQLite owns account records, revisions, operation journals, credential records and routing control. Secret-bearing values stay inside zeroizing service adapters. The NSH client, menu bar and CLI receive bounded results without credential values.

Login enrollment and reauthentication enter through the singleton login manager and install through AccountService. Account profile and quota observations are distinct from authentication readiness. A missing five-hour window, an unknown observation and an exhausted window are different facts.

## Change the shared Codex sign-in

Send `SwitchCodexAccount` with the target ID to change the shared sign-in. This leaves automatic account selection for new Decodex conversations intact. The service rejects the legacy `RouteAccount` command. It serializes switches and locks the target before it reads the account revision. For an enrolled source, the service can save a valid native credential successor even after the source plan changes. It uses the existing refresh journal and credential store for this write.

If the shared OAuth sign-in belongs to a removed or unknown account, the command returns `shared_login_replacement_required` with a display label and confirmation. OAuth files with tokens and no `auth_mode` use the same check. A second command can send `replace_shared_login` with that confirmation and a new idempotency key. The digest binds the shared file version to the target ID and target revision. The service stores both command results through its existing receipt mechanism.

A workspace ID alone cannot identify a person. A different known user in the same workspace has an independent sign-in. The service can refresh the enrolled user separately. Switching away from the other user requires a new replacement confirmation. If the identity is missing and credentials conflict, the service leaves the sign-in unchanged.

The service checks for a live native credential owner and verifies the exact shared file version before a cross-account switch. The service replaces the sign-in only if the shared file still matches. It reads the result back before it records success. A conflicting owner or a changed file stops the switch. Other saved credentials stay intact.

Use `DeferCodexAccountSwitch` to wait for the shared sign-in to become idle. A deferred switch can survive a restart. Cancellation must match both the account and the request ID.

Desktop controllers accept only results matching generation, server identity, protocol, command and idempotency key. An unmatched or lost result cannot become success merely because the account row looks changed.

## Refresh convergence

Passive observation requires two matching file samples and the exact credential of one known account. The service samples the file after a successful write. A verified exact read also contributes a sample, including when the target was already current. A change requires another matching sample. This lets an open menu show a confirmed switch without waiting for a second opening. Passive observation never imports an unfamiliar credential.

Decodex mirrors a refreshed credential only while the shared source still matches. If Codex has already saved a valid successor for that user, Decodex can adopt it without another provider request. A credential older than the stored one cannot replace it.

A generation-bound refresh callback may return a registry successor only for the same provider, a strictly newer credential, a non-older account revision and the exact process binding in `Starting` or `Ready`. A process in `Stopping` cannot receive the successor. Invalid or uncertain bindings fail closed. Credentials and raw auth responses must not be logged or sent through UI projections.

## Recovery and controls

Enable/disable, order, selection, logout and manual recovery are service-owned operations. A restart preserves the operation record. After a timeout, check the original operation before you consider a new attempt. Shared sign-in changes, ordinary conversation account continuity, Agent account rotation, Reset Card redemption and weekly activation have different state owners and must not be conflated.

An explicit logout can recover from a refresh that was rejected by the provider or from access rejected after refresh. It reuses the exact recovery-operation link used by verified reauthentication. Preparation and commit require the same account revision and credential binding. The failed refresh keeps its original reason and becomes superseded only after the logout commits. Pending effects and ambiguous provider outcomes remain blocked.

Startup verifies the exact current SQLite schema and keeps user state. It does not apply a historical migration chain or reset an older store. See [Login authority](account-login-authority.md), [Database operations](../operations/local-database.md), [Agent coordination](../architecture/chief-coordination.md) and [Reset Cards](../operations/reset-cards.md).

For the desktop and CLI recovery steps and the native PAT import procedure, see [account routing and recovery](../operations/accounts-and-routing.md).

## Tests

Use AccountService, shared-auth coordinator, account-login and SQLite lifecycle tests for exact revision, refresh-race, receipt and restart behavior. The account switch process test switches away from a downgraded source, removes it, and checks the confirmation flow against an isolated service. It verifies that a change of sign-in invalidates an earlier confirmation and that a repeated command returns its saved result. The rejected-refresh logout regression covers direct and command execution, durable command replay, and startup reconciliation. The ambiguous-refresh regression verifies that logout leaves credentials intact. The native 401 test sends the same refresh callback to a ready generation and a stopping generation in separate runs. The ready process gets the saved successor and resumes the thread after restart. The stopping process gets a refusal and sends no second inference request. The fixture uses synthetic credentials and a loopback endpoint. Live authentication, provider quota and actual application ownership require separate acceptance evidence.
