---
type: Reference
title: "Service-owned account login"
description: "Transient login sessions, exact protocol compatibility and service-owned credential installation."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-01T06:41:39.431Z
sources:
  - id: openwiki-source-82b21b1ee61c8eb3377d290e
    resource: repo://apps/decodex-client/src/accounts/login.rs
  - id: openwiki-source-36b9bb225c3af9a7120d61f6
    resource: repo://packages/decodex-account-login/src/lib.rs
  - id: openwiki-source-c1b666f83406859faaeb3ba7
    resource: repo://packages/decodex-protocol/src/client.rs
  - id: openwiki-source-bcf19d10fe9512b006a1ba7a
    resource: repo://packages/decodex-protocol/src/lib.rs
  - id: openwiki-source-a4b30099bab60f22d8c49dc7
    resource: repo://packages/decodex-runtime/src/account_import.rs
  - id: openwiki-source-1909475811f1a2a2676ebe80
    resource: repo://packages/decodex-runtime/src/account_launch/process_login.rs
  - id: openwiki-source-3811d27bf6b54d70adc28009
    resource: repo://packages/decodex-runtime/src/account_login_native_tests.rs
  - id: openwiki-source-a5948ca964c4dfdcb17867ac
    resource: repo://packages/decodex-runtime/src/account_login_native.rs
  - id: openwiki-source-668893e0c0b2619dde7b0801
    resource: repo://packages/decodex-runtime/src/account_login.rs
  - id: openwiki-source-c6ba540373e6645de7a56c7c
    resource: repo://packages/decodex-runtime/src/account_service/tests/credential_identity.rs
generated: { by: "codex", at: "2027-01-01T06:41:39.431Z" }
---

# Service-owned account login

## Responsibility

`AccountLoginManager` owns one local sign-in session and installs the result through `AccountService`. The verified Codex app-server handles browser callbacks, device-code polling and token exchange. The `decodex-account-login` crate provides the private home and transport for later account refreshes. The desktop receives a sign-in prompt and status.

## Transient protocol

The same-user client protocol accepts Start, Status and Cancel with a temporary session ID. A repeated matching request returns the same session. A different request receives a busy result. Prompts and sign-in status stay in memory.

Each sign-in starts a dedicated Codex process with a new home. The service verifies the executable and protocol, checks the reported home and confirms file storage with `config/read`. It rejects a shared home or a keyring override before requesting authorization. For browser sign-in, it checks loopback port 1455 first. If that port is in use, the service stops before Codex can cancel another login. When adding an account, the user can choose a device code.

The service sends `account/login/start` for the chosen method. It passes a validated HTTPS link and, for device sign-in, a bounded code to the client. Only `account/login/completed` with the same native login ID can establish authorization. Cancellation and expiry use `account/login/cancel` when the ID is available. A late success cannot override cancellation before installation.

Clients negotiate the exact `CURRENT_VERSION` protocol. The service checks native bundle compatibility separately.

## Installation and cancellation

The service stops the native process before it opens the private `auth.json`. It verifies the home and accepts only a regular file with one link, owned by the service user and inaccessible to the group and others. It preserves supported OAuth provenance and the login owner when present. The account service checks the exact user during reauthentication, including for imported PAT accounts.

`AccountService` installs the validated result for the specified operation, account and revision. Enrollment can restore a removed identity. If the installation outcome is uncertain, check the service receipt before retrying.

Authorization runs on a dedicated worker. Cancellation, replacement and shutdown wait for that worker. Cleanup verifies the temporary directory identity before removing it. A cleanup failure stays visible and prevents an overlapping login.

## Client and tests

The macOS client's `AccountLoginController` uses `AccountLoginClient`. It opens the returned authorization URL or presents a device code, and retains the session identity needed for subsequent status/cancel requests. Normal account projections are credential-negative.

```sh
python3 -m unittest tests/scripts/test_account_login_architecture.py
cargo +stable test -p decodex-protocol account_login
cargo +stable test -p decodex-runtime account_login
cargo +stable test -p decodex-client --bin decodex-client accounts::login
```

Keep authorization URLs, device codes, tokens and raw auth documents out of durable examples. Use [Account lifecycle](account-lifecycle-authority.md) for refresh and account switching, and [Runtime architecture](../architecture/runtime-architecture.md) for process ownership.
