---
type: Reference
title: "Commands and validation"
description: "Repository command authority and source, native and desktop acceptance boundaries."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T09:35:20.916Z
sources:
  - id: openwiki-source-4d1d392666be6dfdd7a91a2e
    resource: repo://.github/workflows/release.yml
  - id: openwiki-source-586227b5591e5f24cdfe6427
    resource: repo://apps/decodex-cli/src/agent.rs
  - id: openwiki-source-d700ef551f46158044378d8f
    resource: repo://apps/decodex-cli/src/lib.rs
  - id: openwiki-source-230c7c1843682509316cd745
    resource: repo://apps/decodex-cli/tests/account_route_process.rs
  - id: openwiki-source-1c26d6a6c6ca0bf8e6f81960
    resource: repo://apps/decodex-client/examples/workspace.rs
  - id: openwiki-source-8dece1ae1cf3a8ff02a79493
    resource: repo://apps/decodex-client/examples/workspace/attention.rs
  - id: openwiki-source-3116b26d06b5bb98e4445960
    resource: repo://apps/decodex-client/examples/workspace/steps.rs
  - id: openwiki-source-3c5e1a0ed2740513f09c215a
    resource: repo://apps/decodex-client/native/Package.swift
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-de14c6c71c4b00022d360313
    resource: repo://apps/decodex-client/src/cloudlet.rs
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-648e2b0fc142f6c5925300f0
    resource: repo://apps/decodex-client/src/composer/voice/native_voice_online_tests.rs
  - id: openwiki-source-6cd357ac4689faa2d8166501
    resource: repo://apps/decodex-client/src/islands/status.rs
  - id: openwiki-source-64277aeed315f914a96a92a9
    resource: repo://apps/decodex-client/src/prompt/jobs.rs
  - id: openwiki-source-a3724d960bbabd58038454ae
    resource: repo://apps/decodex-client/src/prompt/recovery.rs
  - id: openwiki-source-0065b7ba52ef388a466ae5a2
    resource: repo://apps/decodex-client/src/settings.rs
  - id: openwiki-source-a1a8ee0986fb229c02750b56
    resource: repo://apps/decodex-client/src/settings/appearance.rs
  - id: openwiki-source-5943824c572191e1173db2d0
    resource: repo://apps/decodex-client/src/settings/diagnostics.rs
  - id: openwiki-source-f1814041f71d2891eea4256e
    resource: repo://apps/decodex-client/src/settings/memory.rs
  - id: openwiki-source-b032e47ce96e8ebdaa9da888
    resource: repo://apps/decodex-client/src/timeline/metrics.rs
  - id: openwiki-source-7c62754dd8954a85c75c4d47
    resource: repo://apps/decodex-client/src/work/evidence.rs
  - id: openwiki-source-bda336dd60fd8a79b9eba391
    resource: repo://apps/decodex-client/src/work/feedback/methods.rs
  - id: openwiki-source-5c6a67850ae4e9439aabbf3f
    resource: repo://apps/decodex-client/src/work/overview.rs
  - id: openwiki-source-7846d0d33dc64e48f7eae691
    resource: repo://apps/decodex-client/src/work/overview/flow.rs
  - id: openwiki-source-6de6a0e6f206034e40aaa90f
    resource: repo://apps/decodex-client/src/work/overview/tests.rs
  - id: openwiki-source-64e4d277e427e27f51ec8bd2
    resource: repo://apps/decodex-client/src/work/relations/paint/animation.rs
  - id: openwiki-source-ff8a789414eb0a20a4031ce6
    resource: repo://apps/decodex-client/src/work/relations/scene.rs
  - id: openwiki-source-49b48f654b16080350348cbe
    resource: repo://apps/decodex-client/src/work/reply.rs
  - id: openwiki-source-cc99c7c7d71b23057909713c
    resource: repo://apps/decodex-client/src/workspace/benchmark.rs
  - id: openwiki-source-bc99e2ed516798ae8cac5ece
    resource: repo://apps/decodex-client/src/workspace/benchmark/refresh.rs
  - id: openwiki-source-efbd36cf173e77c20577450e
    resource: repo://apps/decodex-client/src/workspace/benchmark/scenario.rs
  - id: openwiki-source-3da233401a69fd828c4fb012
    resource: repo://apps/decodex-components/src/install.rs
  - id: openwiki-source-e87de5a434109fa766d1a2b4
    resource: repo://apps/decodex-components/src/main.rs
  - id: openwiki-source-735535949a661f8ed298f8cb
    resource: repo://apps/decodex-components/tests/official_release.rs
  - id: openwiki-source-f7ecbc6c02d8c1b7873858d6
    resource: repo://automations/upstream/checkpoint.test.mts
  - id: openwiki-source-ac3a52e89a6632ea457c56b7
    resource: repo://automations/upstream/duty.json
  - id: openwiki-source-7dcbb082d2502f1ec4386c39
    resource: repo://automations/upstream/prompts/maintainer.md
  - id: openwiki-source-8b67a68a7ef89772aa8180d1
    resource: repo://automations/upstream/README.md
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-651d1fb6c9e49916a916ab51
    resource: repo://Cargo.toml
  - id: openwiki-source-c8b1a2a9f2113ec43d4066da
    resource: repo://Makefile.toml
  - id: openwiki-source-b8c1aefafe6382d8e45f3462
    resource: repo://packages/decodex-core/src/agent_schedule.rs
  - id: openwiki-source-47730245223cca23a023f914
    resource: repo://packages/decodex-core/src/assistant.rs
  - id: openwiki-source-fd88af758be46f03903305e7
    resource: repo://packages/decodex-core/src/work.rs
  - id: openwiki-source-fb0a0503d1cd11148495c687
    resource: repo://packages/decodex-database/src/agent_schedule.rs
  - id: openwiki-source-9719f8a03697b4871fbfb430
    resource: repo://packages/decodex-database/src/agent.rs
  - id: openwiki-source-cbb3e4a3602e3140da6e2285
    resource: repo://packages/decodex-database/src/agent/drafts.rs
  - id: openwiki-source-f481660441a21bcc4441f1b8
    resource: repo://packages/decodex-database/src/assistant.rs
  - id: openwiki-source-e72e44330768767bc5464654
    resource: repo://packages/decodex-database/src/development_reset.rs
  - id: openwiki-source-8a0bc9c1569ac197b9fecb53
    resource: repo://packages/decodex-database/src/works/feedback.rs
  - id: openwiki-source-91575f3df1fd218c8a034d4b
    resource: repo://packages/decodex-database/src/works/tests/inputs.rs
  - id: openwiki-source-4a4db13475f3c1544b63c025
    resource: repo://packages/decodex-database/src/works/tests/method_checks.rs
  - id: openwiki-source-2bf3ae5406cb0c51c99a0184
    resource: repo://packages/decodex-database/src/works/tests/wakes.rs
  - id: openwiki-source-11a3f1ff09bd243a6b25f7e7
    resource: repo://packages/decodex-protocol/src/doctor.rs
  - id: openwiki-source-52537b1b292fd9b133e00fd3
    resource: repo://packages/decodex-runtime/examples/clear_development_data.rs
  - id: openwiki-source-92db82d67ba8a2a572a6ca0d
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_archive_tests.rs
  - id: openwiki-source-b4664859262f16a5be959832
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_code_mode_tests.rs
  - id: openwiki-source-0f9c6ae7bfa410f23d6596d1
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_desktop_acceptance.rs
  - id: openwiki-source-fe8a3c70944295ec7742d16d
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_discovery_tests.rs
  - id: openwiki-source-e69bf8f27f78970f2578226b
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_hook_settings_tests.rs
  - id: openwiki-source-ced0bad92c03f4137e826be9
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_permission_tests.rs
  - id: openwiki-source-7957c782b19c0074e0989e27
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_plan_socket_tests.rs
  - id: openwiki-source-902f6eae15f09da01e66b067
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_recap_socket_tests.rs
  - id: openwiki-source-787aa57812be7bea7fbaa11b
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_registration_tests.rs
  - id: openwiki-source-72552706a0cb9b2d25fa45d5
    resource: repo://packages/decodex-runtime/src/account_launch/process_native_component_tests.rs
  - id: openwiki-source-a0ce3a835c15c1381f204d11
    resource: repo://packages/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-a79e93538806e47a13a8223a
    resource: repo://packages/decodex-runtime/src/agent/grok/tests.rs
  - id: openwiki-source-2f40077fa28c185c2b3fb95b
    resource: repo://packages/decodex-runtime/src/agent/tests.rs
  - id: openwiki-source-77475126a393d511c232c2ba
    resource: repo://packages/decodex-runtime/src/agent/tests/capacity.rs
  - id: openwiki-source-2a9efc00b165e6981859454e
    resource: repo://packages/decodex-runtime/src/agent/tests/native_grok.rs
  - id: openwiki-source-c1618bd4df9bdf0ebcfed054
    resource: repo://packages/decodex-runtime/src/agent/tests/native_permissions.rs
  - id: openwiki-source-85392b9524316c004d35e68f
    resource: repo://packages/decodex-runtime/src/agent/tests/work_contract.rs
  - id: openwiki-source-19ebe537abb8a57fe49cf7f7
    resource: repo://packages/decodex-runtime/src/application.rs
  - id: openwiki-source-973364d9a37fc84f231cc623
    resource: repo://packages/decodex-runtime/src/auth_projection.rs
  - id: openwiki-source-9c7c98a123a2279589b58670
    resource: repo://packages/decodex-runtime/src/native_capability_diagnostics.rs
  - id: openwiki-source-d81f2fb660a6722d97626714
    resource: repo://packages/decodex-runtime/src/native_diagnostics.rs
  - id: openwiki-source-70b22cbfe9527967d50157fb
    resource: repo://packages/decodex-runtime/src/native_diagnostics/plugins.rs
  - id: openwiki-source-8feef77f964fa034865ea27c
    resource: repo://packages/decodex-runtime/src/native_diagnostics/simulations.rs
  - id: openwiki-source-6c7660c7cb43bf173cff1f15
    resource: repo://packages/decodex-runtime/src/native_diagnostics/simulations/model.rs
  - id: openwiki-source-af59331de188e4c4b526e374
    resource: repo://packages/decodex-runtime/src/ragflow.rs
  - id: openwiki-source-20833a8b03c0eb49236467c0
    resource: repo://packages/decodex-runtime/tests/fixtures/project_work_acceptance.json
  - id: openwiki-source-206a1ccf74c540bb3f3ee984
    resource: repo://packages/decodex-runtime/tests/native_qualification/apps_recovery.py
  - id: openwiki-source-3ab4d576375a6dafb8486d12
    resource: repo://packages/decodex-runtime/tests/native_qualification/command_hooks.py
  - id: openwiki-source-c35deea0d1501a122d7dd7a0
    resource: repo://packages/decodex-runtime/tests/native_qualification/dotenv_startup.py
  - id: openwiki-source-b8b7d2511761be36a200bebd
    resource: repo://packages/decodex-runtime/tests/native_qualification/model_errors.py
  - id: openwiki-source-cca45e694923f9f1e37b8ca7
    resource: repo://packages/decodex-runtime/tests/native_qualification/native_session.py
  - id: openwiki-source-c5f77d2ce3c5457ea22bdc80
    resource: repo://packages/decodex-runtime/tests/native_qualification/pending_mail.py
  - id: openwiki-source-7dd1285920f04b3728abbc25
    resource: repo://packages/decodex-runtime/tests/native_qualification/project_guardian.py
  - id: openwiki-source-7b8ac5d27715549bb5c46ce5
    resource: repo://packages/decodex-runtime/tests/native_qualification/proxy_headers.py
  - id: openwiki-source-a05fd961ade72c1444641386
    resource: repo://packages/decodex-runtime/tests/native_qualification/terminal_controls.py
  - id: openwiki-source-fe780f25520bca49b8c47a09
    resource: repo://packages/decodex-runtime/tests/native_qualification/thread_settings.py
  - id: openwiki-source-8aadba80d64edd16120643e6
    resource: repo://packages/decodex-runtime/tests/native_qualification/usage.py
  - id: openwiki-source-d2bd31743567ce7e1676887c
    resource: repo://packages/decodex-webrtc-build/src/archive.rs
  - id: openwiki-source-b1407565f08287b528008213
    resource: repo://packages/decodex-webrtc-build/tests/qualify_trust_roots.py
  - id: openwiki-source-903035934d89eee4b4e697c7
    resource: repo://packages/decodex-webrtc-build/tests/trust_roots.json
  - id: openwiki-source-b7793decf9d7c9ba48e57e0f
    resource: repo://rust-toolchain.toml
  - id: openwiki-source-b0e93f56a96a9f0d754e4047
    resource: repo://scripts/macos/benchmark_motion.swift
  - id: openwiki-source-4d3e4443ee68cc3e0edfd151
    resource: repo://scripts/macos/benchmark.py
  - id: openwiki-source-8341ffcf9eaf781ab2d51b69
    resource: repo://scripts/macos/compile_decodex_app_icon.sh
  - id: openwiki-source-73a7a799f8d3a33a42328576
    resource: repo://scripts/macos/install_decodex_app_cli.py
  - id: openwiki-source-e923f53df83917c7b5f1f895
    resource: repo://scripts/macos/install_decodex_app.py
  - id: openwiki-source-90e2e66c4c17531650b4f54e
    resource: repo://scripts/macos/prepare_voice_acceptance.py
  - id: openwiki-source-2fc96071d03c8f12c8c6fb3a
    resource: repo://scripts/macos/run_native_voice_tests.py
  - id: openwiki-source-3b57179b92b257bc3fff51a1
    resource: repo://scripts/macos/stage_decodex_app.sh
  - id: openwiki-source-76081c1a47ca8cf32593de34
    resource: repo://scripts/macos/test_decodex_app_stage.sh
  - id: openwiki-source-e0e48fb115095577a43dbc91
    resource: repo://scripts/macos/test_native_app.sh
  - id: openwiki-source-582d67990675278df76335e2
    resource: repo://scripts/release/assets.py
  - id: openwiki-source-d4c220fd260b01c2b1c5776c
    resource: repo://scripts/release/release.py
  - id: openwiki-source-dd4232beceea882206db74f1
    resource: repo://scripts/release/source.py
  - id: openwiki-source-e201f60894c32a914dac99ee
    resource: repo://scripts/vnext/run_native_regression.py
  - id: openwiki-source-25d5b9141da2516636b7e18a
    resource: repo://tests/scripts/test_desktop_benchmark.py
  - id: openwiki-source-1e980c12d6994c7aacbf3388
    resource: repo://tests/scripts/test_install_decodex_app.py
generated: { by: "codex", at: "2027-01-02T09:15:23.206Z" }
---

# Commands and validation

Choose the smallest check that covers the change. Include related tests for shared runtime, protocol, database or packaging changes. Use the stable Rust channel for builds and tests. `cargo make fmt` uses nightly rustfmt for Rust and Taplo for tracked TOML. Do not pin a compiler or nightly date.

## Source and runtime owners

| Owner | Responsibility |
| --- | --- |
| `packages/decodex-database/` | Current SQLite schema, transactions and restart fixtures |
| `decodex-core` | Domain types, bounded identities, paths and pure policies |
| `decodex-codex` | Native app-server transport and adapters |
| `decodex-components` | Runtime requirements, verified acquisition, component cache repair and managed RAGFlow lifecycle |
| `decodex-runtime` | Service application, account effects, conversations and Agent |
| `decodex-protocol` | Exact typed local wire contract and clients |
| `apps/decodex-cli` | Unified `decodex` commands and `serve` |
| `apps/decodex-client` | NSH app, native Swift libraries and UI tests |
| `apps/radar`, `apps/decodex-publisher` | Independent research/publication tools |
| `site/` | Static Astro product site |

Do not use removed `apps/decodexd`, Factory capture binaries, or old server-store gates.

## Focused checks

```sh
cargo +stable test -p decodex-database --lib
cargo +stable test -p decodex-protocol --lib
cargo +stable test -p decodex-runtime --lib
cargo +stable test -p decodex-codex --lib
cargo +stable test -p decodex-client --bin decodex-client
cargo +stable test -p decodex-cli --all-targets
python3 scripts/vnext/local_database_gate.py
python3 -m unittest tests/scripts/test_vnext_architecture.py
python3 -m unittest tests/scripts/test_account_login_architecture.py
```

The database gate uses an isolated owner-private root. It is not permission to reset the user's database. Ignored live-provider tests require their documented account and effect prerequisites; do not enable every ignored test as a routine check.

## Assistant commands and checks

Initialize the built-in Assistant without sending input with `decodex agent assistant-init --agent-id assistant`. Send one typed Assistant command through the service with `decodex agent assistant --agent-id ID --command-file /absolute/path/command.json --idempotency-key KEY`. The command file can contain `{"operation":"refresh_context"}`. Keep credentials out of the command file.

Assistant is built in and available from the sidebar by default. Its first use initializes an idle Agent. It has no Enable control in Components. Continuing instructions, teams and duties stay in chat. See [the lifecycle](../decisions/assistant-lifecycle.md) for supported operations and ownership.

For [Grok contributions](../decisions/assistant-lifecycle.md#ask-grok-for-a-contribution) on macOS, set `DECODEX_NATIVE_BINARY` to the signed Codex executable. The first check uses a controlled model response and declines the search in both permission modes. It does not submit a Grok prompt.

```sh
cargo +stable test --locked -p decodex-runtime --lib native_grok_requires_explicit_consent -- --ignored
```

The following checks use Grok Build's current sign-in and can consume Ultra quota or incur charges. Run them only with authorization. The catalog check reads the model options. The delivery check uses a controlled Codex model response and real Grok search. Recovery opens a new process and checks the saved citations. Check a public schedule, change one time in the same session and verify an independent web search. The last check requests native cancellation.

In the desktop app, approve a public schedule review. Immediately send a separate translation request in the same chat. Check that both answers arrive, even if the translation finishes before Grok starts its session. Then change one time with Grok and verify the unchanged constraints.

```sh
cargo +stable test --locked -p decodex-runtime --lib native_grok_live_inbox -- --ignored
cargo +stable test --locked -p decodex-runtime --lib live_ultra_catalog -- --ignored
cargo +stable test --locked -p decodex-runtime --lib live_ultra_search_and_recover -- --ignored
cargo +stable test --locked -p decodex-runtime --lib live_ultra_independent_review_and_followup -- --ignored
cargo +stable test --locked -p decodex-runtime --lib live_ultra_research -- --ignored
cargo +stable test --locked -p decodex-runtime --lib live_ultra_cancel -- --ignored
```

With Docker running, choose Install for RAGFlow in Settings > Components. The component prepares the configured service image, compatible Infinity and its private account, then reads the actual installed version. Expand installed RAGFlow and choose Edit in the saved model summary, or Set up models when setup is incomplete. The editor has one shared OpenAI-compatible Base URL, an optional API key and the exact extraction and embedding model IDs. Save verifies both models and initializes dedicated Memory automatically. It derives the scopes and internal service credential without a Connect step or service-account form. No model runtime or model weights are installed. New managed Memory connections enable Automatic learning. Update and Reset Memory preserve an existing saved choice. Uninstall stops the owned project, clears its Assistant connection and retains data for reinstall. RAGFlow owns migrations in its service database; the Decodex SQLite schema does not change.

Use isolated test processes for the backend fixture suite:

```sh
cargo +stable nextest run --locked -p decodex-components -p decodex-database -p decodex-protocol -p decodex-runtime --lib
cargo +stable test --locked -p decodex-cli --all-targets
cargo +stable nextest run --locked -p decodex-client --bin decodex-client -E 'test(assistant) or test(settings::memory) or test(draft)'
```

Set `DECODEX_TEST_CODEX_BINARY` to the selected pinned component executable for the opt-in native lifecycle test, then run:

```sh
cargo +stable test --locked -p decodex-runtime --lib installed_assistant_renews_fresh_contexts -- --ignored --nocapture --test-threads=1
```

The native test uses an isolated home and loopback provider. It checks three clean native contexts, original dialogue and memory isolation. The HTTP fixtures check scoped RAGFlow requests, business-error responses, default-model setup, lost-creation-reply recovery and private origin-bound credentials. Managed-service fixtures check loopback-only exposure, custom endpoint paths and names, loopback host translation and a project-scoped Uninstall without volume removal. The model editor fixture checks blank saved-key fields and draft preservation. These fixtures do not qualify a real Docker startup, live Memory extraction or installed desktop application. For actual acceptance, record the installed nightly version, configure a controlled compatible API and verify both model calls, use synthetic scoped data for a write/search check, reject invalid credentials without replacing the saved configuration, then verify Update, Uninstall and reinstall without removing unrelated services or retained memory. Keep credentials and raw service receipts outside Git.

## Independent Agent duties

Use an existing persistent Agent identity and an `AgentWake` JSON file. Set
`id`, `instruction`, `authority_event_id`, `due_at_micros` and, for a recurring
duty, `interval_seconds`. Use a future Unix timestamp in microseconds and an
interval of at least 60 seconds. A direct user command can use zero for the
authority reference. Use a stable idempotency key for the exact request.

To check a local Work only when it changes, add `"watch_work_id": "WORK_ID"`
to a recurring duty. Substitute the ID of a Work that this Agent owns. Saving
the duty records the baseline. Leave the field out for a timed reminder or an
external search. See [recurring checks](../decisions/assistant-lifecycle.md#continuing-duties-and-background-behavior).

```sh
decodex agent schedule --agent-id AGENT_ID \
  --wake-file /absolute/path/wake.json --idempotency-key exact-save-key
decodex --output json agent status
decodex agent cancel-schedule --agent-id AGENT_ID \
  --wake-id DUTY_ID --idempotency-key exact-cancel-key
```

The Agent's `scheduled_wakes` are separate from personal Assistant settings. A
save readback proves configuration only. Verify an actual due occurrence, native
automation delivery and completion before accepting a migration. Retain the same
owner and next due time after restart; cancel temporary acceptance duties. See
[upstream maintenance](codex-upstream-autopilot.md#configure-standalone-daily-runs)
for its separate standalone Codex cron. General Agent duties continue the existing
native conversation; upstream maintenance starts a new chat and assigned worktree
for each occurrence and keeps its former Decodex wake cancelled.

Use these checks for cadence, receipt recovery, archive cancellation and
native input provenance.

```sh
cargo +stable test --locked -p decodex-database project_wakes_keep_their_owner_cadence_and_receipts_across_restart
cargo +stable test --locked -p decodex-database archiving_project_agent_cancels_its_duties_and_keeps_assistant_duties
cargo +stable test --locked -p decodex-runtime --lib scheduled_project_duty_uses_native_automation_input_without_personal_assistant
```

The [current qualification](../../automations/upstream/qualification.json) lists
executed retained native consumers, exact component identities and limits. Its
loopback tests do not establish a live provider or installed scheduler result.

### Check a watched Work and delivery acceptance

Run the local checks for holds, cancellation, pending changes, feedback scope
and method retirement. Export `DECODEX_TEST_CODEX_BINARY` with the absolute path of
the qualified Codex component before the runtime checks.

```sh
cargo +stable nextest run --offline --locked -p decodex-database --lib \
  -E 'test(works::tests::wakes::) | test(works::tests::feedback::method_checks::) | test(assistant_checks_use_the_same_baseline_and_keep_their_own_authority)'
export DECODEX_NATIVE_BINARY="${DECODEX_TEST_CODEX_BINARY:?Select the qualified Codex executable}"
cargo +stable nextest run --offline --locked -p decodex-runtime --lib --all-features --run-ignored all \
  -E 'test(native_agent_wake::) | test(native_tests::registration::) | test(registered_and_created_agents_create_work_after_cold_resume) | test(agent::tests::work_contract::) | test(agent::work::delivery::)' \
  --test-threads 2 --no-fail-fast
```

The installed binary runs against a scripted local provider. The fixture advances
the service clock through three quiet checks. Verify no additional request.
Two new observations must produce one turn on the same thread. Another quiet
check must not repeat it. The delivery fixture reads `reviewId` from the MCP
response, confirms the assessment and checks it after restart. The Work contract
fixture replaces a file before confirmation and checks that acceptance fails.
These checks measure admission, evidence integrity and recovery. They cannot
measure a live model's judgment or the system scheduler.

The registration test asks about train schedules in an ordinary chat. Its first turn must send one model request without Work tool definitions, an Assistant role or `update_plan`. On the next turn, Codex must find `work_read` and `work_manage` through native tool search and create Work on the same thread. Check that the second user message supplies the decision for that Work.

## Signed native WebRTC checks

On macOS, set `DECODEX_APP_SIGN_IDENTITY` to the name or fingerprint of an existing development certificate in the local Keychain:

```sh
DECODEX_APP_SIGN_IDENTITY="$EXISTING_DEVELOPMENT_IDENTITY" cargo +stable make test-native-voice
```

This explicit task builds the locked NSH test target with all features, signs a separate test copy at a stable target path and uses Nextest build reuse to run four exact transport tests. A missing or ignored test fails selection. An unavailable signature stops execution. Cargo's original artifact, general test commands, native WebRTC packet flow, assertions and zero-retry policy stay intact. The signed copy is serialized so another invocation cannot replace it during a test run.

Allow the first system firewall prompt for `decodex-native-voice-tests`, then rerun the command. The measured certificate and path retained their allow decision across different compiled code versions. Other certificates, paths, systems and firewall policies remain outside that qualification. The tests use synthetic PCM with hardware I/O disabled; separate physical-device and online-provider prerequisites still apply. See [the signing evidence and limits](../integrations/subscription-voice.md#run-native-webrtc-tests-with-a-development-signature).

For full macOS workspace coverage, run the other tests in the ordinary lane and
run these four tests through the signed task. Derive their exact filter from the
checked-in runner:

```sh
DECODEX_VOICE_FILTER="$(python3 -c 'import runpy; print(runpy.run_path("scripts/macos/run_native_voice_tests.py")["FILTER"])')"
cargo +stable nextest run --locked --workspace --tests --examples --benches --all-features -E "not ($DECODEX_VOICE_FILTER)"
DECODEX_APP_SIGN_IDENTITY="$EXISTING_DEVELOPMENT_IDENTITY" cargo +stable make test-native-voice
```

Report both lanes and their selected counts. The signed task checks that every
selected transport test exists and is not ignored.

## Qualify native dependency artifacts

Freeze dependency versions and immutable Git refs before qualification. Use the
repository lockfiles and existing managed tools. Resolve new graphs without
executing install scripts, inspect changed source and build entrypoints, then run
the affected repository checks. Keep direct declarations in inherited minor-line
tables and let the package managers regenerate their locks.

For the official WebRTC archives, download the selected arm64 and x64 release
assets into system-temporary paths. Set `DECODEX_WEBRTC_ARM64_ARCHIVE` and
`DECODEX_WEBRTC_X64_ARCHIVE` to those files. Run the retained digest and strict-header
test:

```sh
cargo +stable test --locked -p decodex-webrtc-build archive::tests::official_macos_archives_pass_digest_and_strict_header_validation -- --exact --ignored --nocapture
python3 packages/decodex-webrtc-build/tests/qualify_trust_roots.py --archive "$DECODEX_WEBRTC_ARM64_ARCHIVE" --sha256 60a360bf5789ba95d3291b5f6686c4356cf64592f4bd41373ee59c6f45044546
python3 packages/decodex-webrtc-build/tests/qualify_trust_roots.py --archive "$DECODEX_WEBRTC_X64_ARCHIVE" --sha256 201fcf2792e0a76bb8a33d3d64f455fbb1984b1da48dadb3ae812352966f229a
```

Use the hashes for the selected release in `packages/decodex-webrtc-build/src/lib.rs`
when that selection changes. The retained dependency receipt is historical; the
[current runtime qualification](../../automations/upstream/qualification.json)
has a narrower CLI and helper scope. The probe checks certificate DER bytes in the actual
static library and retains a positive control. Its optional baseline arguments
verify a previous library against its recorded digest. Header and library checks
do not execute TURN/TLS or qualify physical audio and providers. Run the signed
real WebRTC lane for packet flow against the rebuilt artifact.

Keep workspace dependency results separate from the selected Codex CLI and its
helpers. Record residual upstream constraints and the actual full-style audit
outcome. A baseline comparison does not turn a failed style audit into a pass.

## Discard an unused local draft

Inspect the exact work ID with `decodex --output json agent status`. For a confirmed empty placeholder, use the owning service:

```sh
decodex --output json agent discard-empty --work-id LOCAL_DRAFT_ID --idempotency-key CLEANUP_ID
```

Replace both placeholders with explicit identities. The service protects roots except for unused local voice drafts. It rejects native bindings, active or scheduled work, descendants, conversation history, dependencies, thread revisions and saved prompt input. The transaction removes only an unused local draft. Repeating cleanup for an absent ID succeeds without another effect. Do not remove live rows with direct SQLite writes.

Archive a real conversation in Codex instead. The Decodex active view follows native archive membership and retains the local history. See [Archive synchronization](../architecture/chief-coordination.md#archive-synchronization).

The focused regression checks are:

```sh
cargo +stable test --locked -p decodex-database discard_empty_work
cargo +stable test --locked -p decodex-runtime --lib agent_visibility
cargo +stable test --locked -p decodex-codex archive_catalog
cargo +stable test --locked -p decodex-client --bin decodex-client archive_and_disappearance
```

## Native archive refresh qualification

Use the already available pinned Codex executable for the opt-in cross-process check:

```sh
DECODEX_TEST_CODEX_BINARY=/absolute/path/to/codex cargo +stable nextest run --locked -p decodex-runtime --lib --run-ignored only -E 'test(installed_native_archive_roundtrip)'
```

The test creates a private native home and a loopback Responses fixture. It adds 10,300 unrelated archive records, then runs two archive and unarchive cycles through two retained native processes. It checks exact identity, active descendants, restored hierarchy and the absence of additional model turns. Neither process restarts during those cycles. The command does not install a runtime or use the user's conversation store.

The client regression checks that archive and disappearance prune navigation history without discarding drafts. Check the relationship graph and saved attachments in the running client.

## Qualify retained native behavior

Use [the stable contract catalog](../../automations/upstream/retained-contracts.json) for retained requirements, exact test names and original limits. The [current evidence router](../../automations/upstream/retained-evidence.json) links the selected runtime qualification. Choose only probes affected by the changed consumer; the command list below is not a daily test cohort. Use its command and environment with the candidate CLI and its packaged helpers. Register the selected tests first and include ignored native fixtures explicitly. Require every listed test to execute. Keep source tests, local projection tests and actual CLI tests in separate receipts. Set `DECODEX_TEST_CODEX_BINARY` and `DECODEX_NATIVE_BINARY` to the same verified CLI. A named-permission fixture must declare an explicit `default_permissions` before selecting its profile; the retained fixtures use `:read-only` as that default. Keep profile, directory and restart assertions unchanged. The current router excludes the retired Codex startup-configuration diagnostic; an old selector does not authorize restoring it.

The artifact probes are in `packages/decodex-runtime/tests/native_qualification/`. Set `QUALIFIED_CODEX_BINARY` to the absolute path to the verified CLI and `QUALIFIED_CODEX_SOURCE_COMMIT` to the exact release commit (`upstreamCommit`). Use a private output directory for `DECODEX_QUALIFICATION_OUTPUT`. Keep the original package layout so Codex can find its helpers.

```sh
python3 packages/decodex-runtime/tests/native_qualification/usage.py
python3 packages/decodex-runtime/tests/native_qualification/terminal_controls.py
python3 packages/decodex-runtime/tests/native_qualification/apps_recovery.py
python3 packages/decodex-runtime/tests/native_qualification/proxy_headers.py
python3 packages/decodex-runtime/tests/native_qualification/thread_settings.py
python3 packages/decodex-runtime/tests/native_qualification/log_storage.py
python3 packages/decodex-runtime/tests/native_qualification/model_errors.py
python3 packages/decodex-runtime/tests/native_qualification/large_catalog.py
python3 packages/decodex-runtime/tests/native_qualification/response_identity.py
python3 packages/decodex-runtime/tests/native_qualification/pending_mail.py
python3 packages/decodex-runtime/tests/native_qualification/project_guardian.py
python3 packages/decodex-runtime/tests/native_qualification/command_hooks.py
python3 packages/decodex-runtime/tests/native_qualification/dotenv_startup.py
```

These probes use loopback providers, synthetic account data and system-temporary homes. They close their own child processes and servers. They do not establish installed-app or live-provider acceptance. Keep raw output in the native run directory; keep current requirements, fixture implementations, hashes and limits in the repository.

The completion-mail probe checks four combinations: legacy and paginated history with local and remote compaction. An unsampled `FINAL_ANSWER` message must survive repeated manual compaction and cold continuation, after the summary and before later caller input. A later ordinary inference acknowledges it before another compaction. This probe does not qualify ordinary agent-message retention or mid-turn preemption. Use the current qualification for executed cases and artifact identity.

The command hook probe checks the command directory in the `PreToolUse`, `PermissionRequest` and `PostToolUse` payloads. The hook process keeps the project directory, while each payload identifies the nested command directory. It checks one local command without a model retry; it does not qualify a remote executor.

The startup probe checks both a missing `.env` and a directory at that path. The settings probe separately checks saved tier/summary and permission recovery despite stale turn context in legacy and paginated history. The model-error probe keeps `policyCapacityUnavailable` distinct from overload; the HTTP fixture permits three native requests with `request_max_retries=2`, while the SSE failed-response case permits one. Neither adds a Decodex automatic retry.

A hook start event can precede native trust verification. The hook regression checks actual script effects after declaration or script changes, enablement changes and restart. The parallel tool regression requires both requests before either reply and verifies result order. The MCP status regression waits for discovery to finish, then checks opaque first-page metadata through tool pagination, status pagination and restart.

Read the [original source-cohort record](https://github.com/acg-box/decodex/blob/4c9b2c5fce988f038569a7a23092c8b97443b53f/automations/upstream/qualification.json) for its source-test helper recipe and registered identities; use the [current qualification](../../automations/upstream/qualification.json) for the selected artifact and affected native checks. Run an upstream selection only for a concrete compatibility diagnosis or missing retained-fix proof; do not inherit that cohort as a daily gate. The recorded source cohort uses `dev-small` helpers. Nextest can replace requested `CARGO_BIN_EXE_*` values with its own build outputs; those tests do not prove that the signed production CLI ran. Use the Decodex native cohort and standalone probes for exact CLI checks. For the signed Code Mode helper, invoke the compiled `grpc_tcp` test binary directly with both documented helper path variables. Record each actual artifact separately and preserve the original assertions and timeouts. Older private-hook launchers apply only to their recorded source snapshot; do not copy their private configuration into the production CLI.

## Memory, collaboration history and actual usage

See `selected_read_views` in the [stable contract catalog](../../automations/upstream/retained-contracts.json) for the original tests and limits. The runner prepares the pinned official CLI and the matching executor in a temporary home.

```sh
python3 -B scripts/vnext/run_native_regression.py --filter 'test(installed_native_memory_view_selects_versions_without_model_calls_or_fallback)'
python3 -B scripts/vnext/run_native_regression.py --filter 'test(installed_native_usage_restores_agent_baseline_after_cold_resume)'
cargo +stable nextest run --locked -p decodex-client --bin decodex-client --all-features -E 'test(tabs::memory) or test(work::usage) or test(work::relations) or test(work::exchanges)' --test-threads 1
cargo +stable nextest run --locked --workspace --all-targets --all-features   --test-threads 4 --no-fail-fast
python3 -m unittest tests/scripts/test_vnext_architecture.py tests/scripts/test_account_login_architecture.py tests/scripts/test_gate_contract.py tests/scripts/test_vstyle_audit.py
python3 scripts/vnext/local_database_gate.py
cargo make fmt
```

The counts in the retained catalog describe the pre-cutover qualification. The `archived_desktop_evidence` entry points to the original UI commands and test identities. Record the current client and fixture results separately.

The native memory fixture checks version selection, disabled/missing/blank states and an unstarted thread with zero model requests. The usage fixture checks retained totals across a native process restart. These tests use temporary homes and a local Responses server. Upstream memory test bodies were read; upstream Rust tests were not executed in this qualification. The full `python3 scripts/vstyle_audit.py` run failed with 16,517 findings at implementation commit `1beae0c0415c28ef45d8afaa1bd8117832c62c25`. No exemption or all-inherited classification is recorded. Keep that result separate from the passed checks and the independent repository-wide style cleanup.

These results establish source and fixture behavior. They do not establish installed-app interaction, real-provider billing, complete historical Work cost or elapsed time. A rebuilt runtime requires new artifact/schema observations and affected native regressions. See [Selected read-only views](../testing/upstream-acceptance-boundaries.md#selected-read-only-views).

## Project, Work and global Guardian validation

See `retained_project_agent_work` in the [stable contract catalog](../../automations/upstream/retained-contracts.json) for the original qualification. Prepare the signed package with `cargo +stable make prepare-codex`. For direct native tests, point `DECODEX_TEST_CODEX_BINARY` and `DECODEX_NATIVE_BINARY` at its CLI. The Python Project and Guardian probe reads `QUALIFIED_CODEX_BINARY`. Keep the package intact and use a temporary output directory.

```sh
cargo +stable make check-rust
cargo +stable make lint-rust
cargo +nightly fmt --all -- --check
cargo +stable make test-local-database
cargo +stable nextest run --locked -p decodex-database --all-features --no-fail-fast
cargo +stable nextest run --locked --workspace --all-targets --all-features --no-fail-fast
```

The original architecture qualification passed workspace checking, strict lint for 13 packages, formatting and the schema56/89-table local database gate. The database suite executed 188 tests successfully. The native selected matrix executed 13 successfully, excluding 985. The transport/receipt selection executed 28 successfully, excluding 970. Focused UI/runtime checks passed 6; Python checks passed 40; CLI diagnostics passed 2. Selected tests had zero unmatched identities. These cohorts overlap.

The original complete workspace run executed 2918 tests: 2916 passed, including one leaky pass, and two native audio ICE connection tests failed; 1154 were skipped. Preserve that failed receipt. The separate `native_media_followup` records a later current-main full run with 2918 passed, 1154 skipped and no leaky pass. Both media tests also passed 20 repetitions on current main and on the pre-change baseline, 40 executions per source with zero retries. Matching source and feature graphs plus historical firewall events support an external admission cause. Recovered lock and firewall history places the failures during locking; the known-allow package-only baseline passed in that interval. A new controlled lock or firewall-denial experiment was not run. Use the [native media timeout procedure](../integrations/subscription-voice.md#diagnose-native-media-ice-timeouts) before changing audio code or test deadlines.

### Check the overview and Work map

Use the [Mac workspace](../architecture/desktop-workspace.md#information-hierarchy) with a disposable profile. Create one decision and two goals that require the answer. Press Command-B and choose **Task map** from the **Overview** menu. Supply the answer and confirm it for one goal. Check that only this goal becomes ready. Reopen the profile and verify that the other check is still outstanding. A goal with only a reference can proceed independently.

The native socket test `installed_recap_public_socket_preserves_parent_and_exact_request_identity` also saves a completed answer. It compares the review list entry with the owner’s Work map and checks the Result against the exact native item. Use the [native regression runner](#attached-branch-native-regression-fixtures) with the selected runtime for this check. The socket test does not exercise the desktop controls.

Use `--owned-home` and `--filter 'test(installed_assistant_proposes_a_workflow_before_the_user_starts_it)'` with the same runner to test a proposal through the native service and a local provider. Check that the proposal and the saved plan start no assignments. After the user starts the plan, verify delivery to the two independent owners. The third goal still needs both inputs.

For a method comparison, open a recorded correction on the original result. Use **Test a change…** to record a fresh case and a common criterion. Verify that missing or incomparable evidence leaves the decision open. Record a narrower use on a comparable case. Reopen the app. Check that the original acceptance remains intact and **Try another case…** requests fresh predictions.

### Check decisions and notifications

In a terminal, run `cargo +stable run --locked --offline -p decodex-client --example workspace -- --attention`. Keep the service open. In another terminal, put its printed `DECODEX_CLIENT_PROFILE=...` assignment and `cargo +stable run --locked --offline -p decodex-client --bin decodex-client` on the same line. The example uses a temporary Work database and simulated conversations. The permission request cannot run a command. Quit this test client and press Control-C in the first terminal to remove the temporary profile.

For feedback reuse, start the example with `--attention --methods`. In **Automations**, open the change check and follow **Open task** to **Tide chart guide**. Open **View** → **All tasks**. Choose **New task…** from the title menu. Select **Field Notes**, the same owner and **Use a saved method**. Inspect **Previous example**, enter a new goal and edit the criterion. Use Tab and Shift+Tab with the example open. Check that the project, owner and **Save task** stay visible. Select **Save task**, open the new goal and follow **Open original task**. The new goal must have no turn. Start another draft in **Travel** and check that the Field Notes method is absent.

1. Open the bell. Expect three reminders and **View all pending items (4)**. Check the hover or accessibility help for the missing reminder. Open the link. The restored station question needs an answer but has no new reminder.
2. Open the bell again. Select the slashed bell to enable **Quiet mode**. Only the approval stays visible. Select the trash icon. The list must be empty, with four pending items. Turn off **Quiet mode**. The other two reminders must return. Open **View all pending items (4)**.
3. Decline the command and answer the station question with **East pier**. Confirm that the tide photograph and Lisbon route decisions remain. In **All tasks**, open **Completed** → **Tide chart guide** and check the restriction to practice readings. Search for `stairs`. Open **Lisbon walking route**, enter an answer and leave it unsaved. Select **Task actions** → **Revise requirements…**. Check that the answer form disappears. Select **Cancel** and verify the answer text. Clear the search. In **Map**, expand **Completed**, inspect **Friday field visit** and open **Full details**. Return to the list and verify that **Completed** stays open.
4. Start a fresh example with `--attention --plans`. Review **Accessible Lisbon walk**, the fifth proposal. Check both steps. Select **Save only**. Verify that the proposal leaves the pending list and no work starts.

For a separate check, start the example with `--attention --methods --team --accounts --activity-errors --cards --catalog`. In an empty chat, open the bell once and select the Friday field visit question. Verify that the answer field has focus. Press Escape. Type a travel request without sending it. Select the Lisbon question from the bell and select **Save only** after you type an answer. Check that the pending count decreases by one, the original draft returns and the number of live chats stays the same. Open a command approval and select the other question. Verify that the approval still requires a separate decision.

Start a fresh `--attention` example. Leave a message in a new chat. Open **Travel** and select **Lisbon walking route**. Select **Answer task question**, paste a reply and press Escape. Return to the original draft and open the Lisbon question from the bell. Use Command-A and Command-V to replace the answer. Check the recipient and select **Send and continue**. Verify the queue confirmation, the original editable draft, one assignment for the route and two remaining notifications. The example does not run a model. To verify the native handoff, run `python3 -B scripts/vnext/run_native_regression.py --owned-home --filter 'test(/::ordinary_chat_can_start_work_on_the_same_native_thread$/)'`. The local provider must receive the question and answer in the original thread.

```sh
cargo +stable nextest run --locked --offline -p decodex-client --all-targets --all-features -E 'test(quota_) or test(late_failures_cannot_replace_feedback_in_another_chat) or test(islands::status) or test(work::reply)'
```

Check that an account warning stays in the bell. A blocked send must keep the draft. Recovery must not send it. A delayed failure from a previous chat must not replace feedback in the current chat. Use the [native regression runner](#attached-branch-native-regression-fixtures) for the Codex request and response path. An isolated profile keeps preferences in memory. Test receipt restoration separately.

### Check overlay focus

Run the [temporary workspace](#check-decisions-and-notifications) with `--attention --plans --accounts --long --metrics`. In **Reading a tide chart**, click the last reply footer. Expect **3.2s**. Check that **Cached** shows `1,000(80%)`, **Uncached** shows `250(20%)` and **Reasoning** shows `34(39.1%)`.

Press Command-K and search for `Lisbon`. The search field must get focus and the old panel must close. Use the arrow keys to select the Travel conversation. Return to the tide chart and check the [overlay styles](../architecture/design-language.md#hover-content-and-surfaces) in light and dark mode. In the project sort menu, move focus with the arrow keys. The checkmark must stay on the saved choice until you press Return.

### Native Project and nested Work follow-up

The `native_project_and_work_followup` entry records the next qualification against the same selected CLI and helpers. With both native binary variables set as described above, run its exact seven-test selection:

```sh
cargo +stable nextest run --locked -p decodex-runtime --all-features \
  --run-ignored only \
  -E 'test(native_project_reconciles_retained_conversation_and_survives_restart) or test(native_nested_code_mode_work_attribution_survives_store_reopen) or test(native_v1_nested_code_mode_keeps_exact_work_attribution) or test(native_child_completion_wakes_idle_root_once) or test(native_v1_work_attribution_uses_the_native_executor) or test(project_work::)' \
  --test-threads 1 --no-fail-fast
```

All seven executed and passed; 996 were excluded and no selector was unmatched. The tests cover retained native Project membership and real app-server restart, membership conflict isolation, direct/native V1 execution, permitted nested V1/V2 attribution, durable input recovery and V2 wake. V2 nesting uses explicit native configuration; the default direct-only policy remains unchanged. The recovery case reopens the store at a reconstructed durable boundary, not after a physical crash.

The follow-up also passed 189 database tests, 4 focused runtime guards, the schema57/90-table gate, workspace checking, strict lint for 13 packages, nightly formatting, Nextest TOML formatting, 40 Python tests and 2 CLI diagnostic tests. The final workspace/all-targets/all-features run passed 2921 tests, skipped 1157 and had no LEAK. Counts overlap. Commands, exact identities and selected source/component/schema digests remain in the portable index.

Its initial full run had three failures: two unchanged short-frame UI checks and an old fixture missing native `projectId`. The fixture now follows the real response. The same UI executable passed five isolated runs of each test. `.config/nextest.toml` extends existing runner reservation to those two selectors, with all assertions and default test selection retained. The initial passed resume test had a LEAK with unknown cause; the clean final run does not explain or replace it.

These checks do not install or start the product, spend real account capacity or measure live model judgment. Native Project data and membership do not establish official desktop saved-Project/sidebar presentation. See [acceptance boundaries](../testing/upstream-acceptance-boundaries.md) for native V1/V2, missing private action association, bounded evidence and installed-app limits.

### Source-built Project and Guardian acceptance

`retained_project_agent_work.live_acceptance` records the later lifecycle repairs and their exact selectors. The historical workspace run passed 2924 tests with 1159 skipped and no LEAK. Nine exact-artifact native tests, strict lint for 13 packages, formatting and the schema59 integrity checks passed. The two earlier leaky passes were unchanged tests; both passed in isolation. Their original marker cause remains unknown.

Use `packages/decodex-runtime/tests/fixtures/project_work_acceptance.json` for the reusable live scenario. It supplies material data, discussion and assignment prompts, the requirement change and expected arithmetic. Use an isolated app data root, a model returned by the selected runtime's catalog, and caller-owned permitted material directories. Keep authentication and detailed receipts outside Git. The source-built scenario used two Projects, two Agents and four Works, including same-request repair, restart and global Guardian.

Build the source app with the repository staging command. This creates a signed test bundle; it does not install or publish the app:

```sh
DECODEX_APP_STAGE_DIR="$(mktemp -d)/stage" sh scripts/macos/stage_decodex_app.sh
```

Record the bundle's actual service build identity and component digests separately from the selected native CLI and helpers. Check the native Project catalog and membership separately from official desktop presentation. The latter remains unobserved. Record encrypted task-name attribution as routing proof, not plaintext verification. The control follow-up verified actual Pause/Resume buttons, hold persistence, native rejection while held, and completion after release. It also verified Full Access with a denied/allowed/denied write sequence and a restart between the allowed writes.

Use `controls_followup` in the reusable scenario for these probes. Set both `DECODEX_TEST_CODEX_BINARY` and `DECODEX_NATIVE_BINARY` to the same verified prepared CLI. The three selected native tests use two environment-variable names:

```sh
export DECODEX_NATIVE_BINARY="$DECODEX_TEST_CODEX_BINARY"
cargo +stable nextest run --locked -p decodex-runtime --run-ignored only --test-threads 1 \
  -E 'test(installed_permission_selection_publishes_and_survives_native_restart) or test(installed_named_permission_selection_during_active_turn_survives_restart) or test(native_agent_resume_preserves_selected_profile_policy_and_cwd)'
cargo +stable nextest run --locked -p decodex-database \
  -E 'test(works::tests::user_holds_and_scoped_materials_do_not_grant_private_history)'
```

The control follow-up passed all three native tests and the selected hold test. Its earlier missing-variable and global-reviewer fixture failures remain in the separate receipt. These results do not replace the earlier full workspace suite. Cold native profile controls can be unavailable until the context loads; do not resume work implicitly to make a read succeed. For old encrypted helpers, compare the parent call and child input, then read the child's own output. Matching encrypted delivery establishes transport, not the prepared plaintext or a strong Work binding.

The later `installed_acceptance` entry records authorized local development installation separately. Its two independent-Agent UI regressions failed before repair. The final UI package passed 1025 tests with 1031 skipped; complete runs retained cleanup markers in three unchanged tests, and all three isolated controls passed without a marker. Twelve selected native regressions had zero unmatched selectors. Strict lint for 13 packages and formatting passed. Use the entry's exact artifact identities and commands; do not count the older 2924-test workspace receipt as a fresh run of these UI repairs.

### Synthetic online voice acceptance

These ignored tests require explicit authority to send synthetic audio through an existing subscription connection. Use a signed service and the verified selected CLI and helpers. Prepare the runtime explicitly in a fresh system-temporary native home. Isolate both the product root and native home; setting only the product root leaves native history shared.

Use the existing local bootstrap owners for the private configuration, server identity and task-scoped [execution authorization](../../packages/decodex-core/src/process_generation.rs). Enroll the existing login through the account CLI without copying the user's business database. Remove temporary authentication copies after enrollment. Start exactly one read-only Agent named `voice-acceptance`, with the instruction to reply only `VOICE_READY` and use no tools. Wait until it is idle. Keep the service's native HOME separate from the host tools' home and configuration.

Set `DECODEX_VOICE_ACCEPTANCE_ROOT` to that isolated product root. Set `VOICE_FIXTURE_INPUT` to a system-temporary input directory. The prepared-root marker is a deliberate fixture guard, not a product permission override:

```sh
printf '%s\n' 'Decodex synthetic voice acceptance' > "$DECODEX_VOICE_ACCEPTANCE_ROOT/synthetic-voice-fixture"
python3 scripts/macos/prepare_voice_acceptance.py "$VOICE_FIXTURE_INPUT"
export DECODEX_VOICE_ACCEPTANCE_INPUT="$VOICE_FIXTURE_INPUT"
cargo +stable nextest list --locked -p decodex-client --bin decodex-client --all-features \
  --run-ignored only -E 'test(online_synthetic_)'
cargo +stable nextest run --locked -p decodex-client --bin decodex-client --all-features \
  --run-ignored only -E 'test(online_synthetic_)' --test-threads 1 --retries 0 --no-fail-fast
```

The generator uses an already installed macOS Samantha English voice. It creates mono PCM16 at 24 kHz and 48 kHz and records input digests. It does not install a voice or open a microphone. The test fixture refuses a missing marker or a service with more than its single fixture Agent. The dictation test checks final words and unchanged Agent history. The live test uses manual PCM, checks final assistant text and decoded audio, then requires Ended after Stop.

The final recorded cohort passed two tests, skipped 1023 and had no unmatched selector, retry or LEAK. Strict lint for 13 packages and formatting passed. Keep real-provider results separate from local hardware capture and installed UI checks. The user's separate playback observation was audible but quiet; it did not change system volume or routing. Preserve compact digests and domain receipts, close the owned service, then remove temporary homes, credentials, components and audio. See `retained_project_agent_work.online_voice_acceptance` and the [voice boundary](../integrations/subscription-voice.md#authorized-synthetic-online-checks).

## Attached-branch native regression fixtures

Pass one exact fixture selector per invocation to `scripts/vnext/run_native_regression.py`. The runner reads the checked-in lock by default. It prepares the selected CLI and execution server in a disposable home, with a separate native home for preparation. It preserves the host Cargo and Rustup locations. Use `--owned-home` when an Assistant starts in the profile itself. Other fixtures use a short temporary path and the owned checkout as the working directory.

```sh
DECODEX_TEST_NATIVE_FORK=1 python3 scripts/vnext/run_native_regression.py \
  --filter 'test(installed_recap_public_socket_preserves_parent_and_exact_request_identity)'
```

The `retained_attached_forks` record in the [stable contract catalog](../../automations/upstream/retained-contracts.json) preserves the original exact-artifact tests, reproducible commands and qualification limits. It separates native, backend, UI, workspace, lint, format, Python, database and style results. Those selections overlap. A passed-test LEAK and its clean focused repeat do not establish the cleanup cause. The retired startup-configuration diagnostic in that historical record is outside the current regression scope.

The native provider is synthetic. The original checks did not install or launch the desktop app, qualify real-provider behavior, migrate the runtime baseline, advance upstream review or change the schedule. Use [current qualification](../../automations/upstream/qualification.json) for the selected artifact and the affected tests that actually ran.

## Rehearse provider recovery

Use the same absolute lock path for the test client and the native public-socket fixture.

```sh
DECODEX_RUNTIME_LOCK_PATH="$CANDIDATE_LOCK" cargo +stable build --locked -p decodex-client --bin decodex-client
python3 scripts/vnext/run_native_regression.py \
  --lock "$CANDIDATE_LOCK" \
  --desktop "$BUILT_DECODEX_CLIENT" --provider-recovery
```

Pass absolute paths to the lock and the desktop binary. The isolated fixture uses two provider names on a loopback server. It changes the default and verifies that Codex still resumes the saved provider. It then removes that provider and checks for a structured refusal before launching the desktop. Quit the rehearsal window to finish the test and remove its temporary profile.

When Codex reports a structured provider refusal, check the named destination, choose **Fork** and review the prepared source. **Cancel** leaves the source intact. **Create fork** opens a separate conversation without sending input. Inspect the draft before sending. A successful native resume does not require a fork.

## Prepare Codex components

Daily builds read `codex-runtime.lock.json`. Run this command to verify the installed package or fetch a missing package.

```sh
cargo +stable make prepare-codex
```

The command prints the path to the signed executable. If the package is damaged, select **Settings > Components > Codex App Server > Reinstall**. Decodex checks a new copy before replacing the damaged one. It preserves the installed app, other versions and account data.

Use `cargo +stable make pin-codex-daily` for `target/codex-runtime.daily.lock.json` or `cargo +stable make pin-codex` for `codex-runtime.release.lock.json`. Set `DECODEX_CODEX_RELEASE` only to request a specific newer version in that channel. Follow the [package policy](codex-upstream-autopilot.md#qualify-the-daily-alpha) before promoting a candidate. Verify the package in an isolated store and run the affected tests with `--lock`.

```sh
cargo +stable test --locked -p decodex-components
cargo +stable test --locked -p decodex-components --test official_release -- --ignored
```

The second command downloads the official package twice on macOS. It tests a failed first download, offline reuse, a different signer, a misplaced OpenAI helper, schema damage and explicit reinstallation. It preserves other versions and leaves the installed app untouched.

## Install the macOS app locally

From the repository root at the desired revision, run `cargo make install` as your normal macOS user. This prepares the pinned Codex package, builds and signs the daily app, installs it at `/Applications/Decodex.app`, and starts it and its local service. The installer checks service readiness and links `~/.local/bin/decodex` to the bundled CLI. To stage an app without installing it, run `scripts/macos/stage_decodex_app.sh`.

Use the signing identity and team configured for staging. You can set `DECODEX_APP_SIGN_IDENTITY` and `DECODEX_APP_SIGN_TEAM_IDENTIFIER` for your Mac. Resolve any conflict with a standalone CLI or LaunchAgent before installation.

If work is active or its status is uncertain, let it finish and retry. The installer checks again after the app quits. If the old service has already exited, installation can continue. If startup fails after an update, the installer tries to restore the previous app. If it cannot safely restore the app, it prints the location of the previous copy.

## Diagnostics and macOS packaging

```sh
cargo +stable run -p decodex-cli -- --version
cargo +stable run -p decodex-cli -- status
cargo +stable run -p decodex-cli -- --output json doctor
xcode-select --print-path
xcodebuild -version
scripts/macos/stage_decodex_app.sh
scripts/macos/test_decodex_app_stage.sh
```

Use `decodex --output json doctor` to identify the check that timed out. `status` and `doctor` use the same report. With an active Codex session, Decodex can read a saved conversation and one page of its history. Each request to the active session has a two-second limit. Check `thread_read` and `paginated_history` for these results.

The `thread_search` check uses a temporary conversation. A search of all saved messages can scan compressed files and exceed the time available for diagnostics. A successful check shows that Codex found the sample. It does not measure search latency or coverage for your history. To verify a saved message, [search for a known phrase in your Work](../workflows/conversations-and-recovery.md#search-across-a-managers-work).

In **Settings > Diagnostics**, use **Run checks** to get a new report. **Codex plugins** reads `plugin/installed` from the active Codex session. A complete list shows how many installed plugins are enabled. EGM is optional. A disabled, restricted or missing EGM installation appears in the plugin details and does not count as a service outage. If there is no session, open an Agent conversation and run the checks again. If the list is incomplete, an absent entry cannot prove that EGM is missing.

The four checks under **Simulations** use temporary data and no account quota. Storage checks that a changed sample fails the integrity check. The other three checks share one verified Codex process with a temporary home. They can run without an active account session. A local provider selects a fixed reply by route and step without reading message text. Only the first request on the delegation route can ask for a child.

- **Conversation search** must find the sample text and the correct conversation ID on the final result page. A partial match alone cannot pass the check.
- **Conversation archiving** uses the same conversation. It checks the active, archived and restored states.
- **Multi-agent collaboration** verifies the child’s reply, its parent and the completion of both turns.

Each native step has up to three seconds within a shared nine-second limit that includes startup. If the deadline expires, completed checks keep their results. If several simulations time out together, run the checks again when the Mac is less busy.

After the service prepares Codex, concurrent reports share the simulations that are in progress. Each report checks the live Codex session separately. If one reader disconnects, the other readers can still get the results. The service cancels the run when the last reader leaves. A request after completion starts new simulations, even if a slower reader still needs the previous results.

To check this behavior, run `installed_diagnostics_with_saved_history_checks_read_only_capabilities` with the [native regression runner](#attached-branch-native-regression-fixtures). It first checks the idle service. It then saves one conversation and compares three simultaneous reports from separate connections. All three reports must agree. In both states, conversation search must pass as a simulation. The checks must send no additional requests to the account provider.

In the JSON report, `evidence.source` identifies the plugin inventory as `codex_plugins` and the four temporary checks as `simulation`. Check `status` for the outcome. A simulation failure alone gives no evidence of damage to user data.

The macOS stage script uses the selected Xcode toolchain unless `DEVELOPER_DIR` is set. Local installation requires a stable signing identity. The bundle contains the client, service, Pro bridge, Swift native library, Sparkle and the selected runtime lock. The official CLI and schemas stay in the component store. Daily staging uses `codex-runtime.lock.json`. Use `DECODEX_BUILD_CHANNEL=release` for formal staging with `codex-runtime.release.lock.json`. `DECODEX_RUNTIME_LOCK_PATH` selects an explicit lock. Formal staging always checks it against the daily baseline. `DECODEX_SPARKLE_PUBLIC_KEY` supplies the public update key. Keep the private signing key outside the app.

The [Release workflow](../../.github/workflows/release.yml) accepts a new annotated `vX.Y.Z` tag on a commit from `main`. It checks the versions, the Rust dependencies and the bundle contracts. It uses the exact `codex-runtime.lock.json` from that commit. The `--release-input` step prepares the app before signing credentials are available. Never install or distribute that intermediate bundle.

Download the Developer ID signed and notarized Apple Silicon ZIP and its SHA-256 checksum from GitHub Releases. The ZIP includes the Decodex CLI. This release path does not publish a Sparkle feed. Run `python3 -B -m unittest discover -s scripts/release` to test tag verification, archive checks, signing cleanup, notarization recovery and publication offline.

The staging test verifies payload counts, Info.plist, signatures, team identity, native ABI and a deliberately mismatched ABI fixture. Python reads piped entitlement bytes explicitly for compatibility. A passing package test is not live UI, speech, release notarization or installation acceptance.

An explicit `DECODEX_RUNTIME_LOCK_PATH` can select a prepared requirement for development staging. This selection does not qualify another artifact or compile Codex. Release staging still checks its selected official requirement against the development baseline.

## Qualify components and original EGM

Use the verified prepared Codex executable and a private evidence directory:

```sh
DECODEX_TEST_CODEX_BINARY="$PREPARED_CODEX" DECODEX_TEST_EGM_EVIDENCE="$EGM_EVIDENCE" cargo +stable nextest run --locked -p decodex-runtime --lib --run-ignored only -E 'test(isolated_original_egm_completes_an_approved_review_repair_cycle)' --test-threads 1
```

The fixture installs the original plugin in a temporary native home. It retains an unchanged target at the first decision gate, sends a separate repair approval, then explicitly starts a second fresh review and halts the loop. It saves both target versions, reports and native events. Source-read and completion checks do not rely on the parent's summary. The fixture uses process-scoped existing subscription authentication and consumes model quota; it needs no API key. Its bounded workflow does not prove every EGM scenario or installed-app appearance.

The native plugin adapter and component worker separately test installation, updates, failure preservation, removal and orphan cleanup. They retain unrelated plugins and user artifacts.

## Native macOS tests

Run `scripts/macos/test_native_app.sh` to test the Swift package in `apps/decodex-client/native`. The script passes arguments such as `--filter` to `swift test`. Run the staging checks separately to verify the packaged native library.

### Compare Mac client performance

Run `cargo make benchmark` on an unlocked Mac. The dedicated Cargo profile inherits the release settings. Each launch uses a private profile, a local workspace and a 1280 by 850 point window behind the desktop. It needs no account or model request. The runner discards one warm-up and measures five launches. Use `--samples 9` for a longer run.

Stop other builds and keep the display and power settings constant. During sampling, `caffeinate -d` prevents idle display sleep. The runner checks the session before measurement and after each launch. If it detects a locked or inactive desktop, unlock the Mac and repeat the run. You can still read saved reports with `--history`.

The runner saves each report under `target/benchmarks` by default. Set `DECODEX_BENCHMARK_DIR` to a persistent directory outside the checkout to keep a series across worktrees and build cleanups. Run `cargo make benchmark --history` to list matching reports without launching the client. An asterisk identifies local changes. The worst P95 is the highest per-launch scroll response P95 in the run. The runner recalculates NSH medians from the samples and skips inconsistent local reports.

The default comparison uses the latest valid NSH report for the same environment and workload. To select a run, pass its JSON path to `--baseline`. The runner checks the NSH label and recomputes the measurements from the individual launches. It warns about OS and Rust changes and rejects incompatible hardware or display settings. Use `--output` to write a separate file at a new path.

To measure CPU contention, use `cargo make benchmark --refresh --pressure 8`. Choose from one worker up to the logical CPU count. The fixture starts the workers for each measured launch. The warm-up uses no extra workers. The client CPU counters exclude the workers. Use `cargo make benchmark --history --pressure 8` to see reports with that load. Compare runs with the same worker count. Omit `--pressure` for the normal workload.

The workspace contains 35 work items. The saved conversation has 101 turns and 303 entries. Missing fixture replies or incomplete interactions invalidate a run. Read the medians and ranges together. The client CPU counters exclude the service. One fully used core is 100%. Memory is the physical footprint at the end of a phase. Compare the peak before the Dock opens with the peak through the final graph view.

`workspace_ms` ends at the first full workspace snapshot. `history_layout_ms` ends when the history entries and the scrolled viewport are ready. Neither measures first paint. `scroll_ack_p95_ms` measures the time from each scheduled scroll to the UI reply. A late reply exceeds the 60 Hz input interval. Draft changes exercise the editor state without the keyboard or an input method.

Use `cargo make benchmark --motion` to check visible scrolling during the excluded warm-up. This option needs Screen Recording permission. The observer selects only the temporary app window. It compares the transcript region in memory and saves no images. The report gives the number of complete samples, the number of changes and the P95 gap between changes for each direction. History shows the larger of the two gaps in milliseconds. Several updates can share one sample. Do not interpret this measurement as display FPS.

Use `cargo make benchmark --refresh` to check high refresh rates. Each measured launch runs four additional passes after the standard measurements. The client counts updates to the actor layer in the expanded graph at 100% zoom and to the Working indicator. It then scrolls the transcript at 600 and 1,800 points per second on display callbacks and counts changes to the list offset. This test does not use a physical scroll wheel or screen capture. If Reduce Motion or VoiceOver is on, run the standard test without `--refresh`.

Read the first second after **Reset zoom to 100%** separately from the next four seconds of graph activity. The first pose time measures the wait for the first visible actor sample. Check its median, its worst value and the maximum interval between updates in that first second. Inspect `refresh.graph.zoom` in each sample to review the transition. A slow reset can otherwise disappear from the steady rate.

Each display pass records client CPU time, the physical footprint at the end and the highest footprint since launch. Compare the peaks through Dock toggles, the fitted graph and the 100% graph. A peak can include an earlier phase. It does not measure the memory allocated by the last action. Older reports can lack zoom and process counters. The runner leaves those fields absent.

Only the excluded warm-up uses the hidden NSH monitor. It can keep the display link active between frame requests. For `--refresh`, the runner first looks for the latest matching report with the monitor off during the display passes. If it finds none, it compares only the standard measurements. History identifies older reports that used the monitor.

Use `cargo make benchmark --refresh --baseline <report.json>` for a specific prior NSH run. `Base/s` gives that run's median rate. `Target %` divides the median component update rate by the display refresh rate. The counts measure application updates. They do not establish how many frames the display presented.

Read the two NSH P95 values together. The callback interval is the time between successive platform timestamps. Delivery measures the wait from a timestamp until the client task resumes. The runner computes each percentile per launch and shows the median in both the live report and history. A long callback interval can include a late request from the app. A late delivery can include contention on the engine thread. Compare a minimal list on the same display under the same load before assigning a cause.

Compare updates per second with callbacks per second, the P95 gap and the longest gap across all launches. The lowest rate is the average for the slowest complete pass. Use `--history` to check changes across runs.

Read `Long/total` in the live report and in history to find pauses that a median can hide. The first number counts update intervals longer than 1.5 periods at the target display rate. The second counts all update intervals. Both counts include all measured launches and exclude the gaps between passes. The JSON field `long_pct` gives the median of the individual pass percentages. It can be zero if most passes had no long gaps.

For the longest update gap, check the launch, component and start time. The runner counts NSH callbacks issued and resumed during the gap. A callback can cross a gap boundary. The longest callback interval uses successive platform timestamps when the second timestamp is in the gap. The maximum delivery delay measures the wait from the platform timestamp until the application task resumes. Use `frames_us` and `updates_us` in the JSON report to inspect other gaps.

## Repository and auxiliary checks

Use `cargo make prepare-node` after checkout or a site lockfile change. Both the site build and type check validate the lockfile. Keep installation and online audits separate from repeated local checks. Use `cargo make check-full` to run the Node audit and all local checks. The automation task `check-automations` keeps the Node audit.

```sh
cargo make check
cargo make test-automations
python3 automations/decodex/scripts/config/evaluate_automations.py --repo-only --json
cargo +stable test -p radar
cargo +stable test -p decodex-publisher
```

Run `cargo make lint` to apply Clippy fixes package by package and run strict `vstyle tune`. Run `cargo make fmt` to format files. Run `cargo make test` for repository tests. `cargo make check` builds and checks the site and runs the Rust compilation check before these three tasks. Review the diff before you commit. Use `cargo make check-deps` for a separate dependency review. Use the repository lockfiles and managed tools. A missing prerequisite does not authorize a toolchain change.

On macOS, if you set `TMPDIR` for `cargo make check`, use a short, private directory under `$HOME`. The `account_route_process` tests create a temporary home. Account projection rejects any parent directory that permits writes by the group or other users. A private subdirectory of `/private/tmp` still has a writable parent.

The automation test task uses the managed Node version from `site/.nvmrc` and runs checkpoint regressions before the portfolio tests. It checks contiguous publication, stale input, exact replay, explicit archival and read-only inspection. Use the [checkpoint publisher](codex-upstream-autopilot.md#publish-a-checkpoint) for native state changes. Automation-control changes need these affected checks, not a Codex build or app/provider suite.

## Evidence boundaries

Report source checks, unit tests, signed build, visual acceptance, provider acceptance, PR merge and installed release separately. For UI changes test focus, typing, selection, scrolling, panel transitions and task switching. Preserve failure output; screenshots that fail or return blank do not establish that the app itself is blank.

### Nextest exit markers

A `LEAK` marker can accompany a passed test when its captured output remains open after process exit. Diagnose the exact runner, test cohort and pipe owners before attributing the marker to application cleanup. The [historical diagnosis](https://github.com/acg-box/decodex/blob/f6640838f0997493704ff87e46205b46a700eef2/automations/upstream/retained-evidence.json) records a macOS Nextest 0.9.143 capture-inheritance reproduction, its upstream fix and separate isolated and serial controls. The [archived Project and Work suite](https://github.com/acg-box/decodex/blob/491a1a73f9b6b57119cfb8f1db966bedd88c56f3/automations/upstream/retained-contracts.json#L2959-L3088) recorded a separate leaky pass. Its cause remains unknown. Neither result establishes the cause of a future marker. The original event has no pipe trace. Do not suppress the test, lower the timeout or claim that an unexecuted runner upgrade has passed.

[Wiki maintenance](wiki-maintenance.md) describes the separate documentation lifecycle.

## Documentation-only work

For documentation consolidation, validate page Claims, retained subject coverage, relative links and source paths. Do not rebuild the desktop or launch provider fixtures solely for a Markdown move. Keep historical test counts attached to their original revision. System-temporary fixtures must be cleaned after use; HOME is not a test-output directory.

The historical direct-Fork results describe the retired client. For the current [provider recovery rehearsal](#rehearse-provider-recovery), exercise Cancel and Create fork separately. Verify the original thread and check that no model request was sent.

## Explicit development reset

Use this operation only for an authorized development workspace whose conversation and Work data can be discarded. Finish active turns and stop Decodex and its daemon before Apply. The current schema is retained; this is not a schema upgrade or a production recovery command.

```sh
cargo +stable run --locked -p decodex-runtime --example clear_development_data -- /absolute/decodex-root /absolute/managed/codex SERVER_ID:assistant --plan
cargo +stable run --locked -p decodex-runtime --example clear_development_data -- /absolute/decodex-root /absolute/managed/codex SERVER_ID:assistant --apply
```

Use the managed binary selected by `codex-runtime.lock.json`. `SERVER_ID` is the expected server identity for that root. Plan reports exact native targets and the current managed Memory without exposing credentials. Apply rejects a running local service, reads each target before native deletion and allows up to 60 seconds for each offline native read or delete. It stops on unrecognized failures. A later run reads the target again before another mutation. It then resets the managed Memory, clears local development state through the database owner, removes client drafts, blobs, cache, database backups and logs, and compacts the database. Accounts, credential and account-operation records, quota-reset receipts, model defaults and project folder configuration remain. No native inference turn is submitted.

After Apply, start Decodex, initialize an idle Assistant and use its typed Configure command with the returned Memory connection and `ingest_chats: true`. No earlier chat is replayed. See [Assistant cutover](../decisions/assistant-lifecycle.md#development-cutover).

Validate the reset boundary with the database `development_reset` regression, the CLI `assistant_init` regression and `cargo +stable test --locked -p decodex-runtime --example clear_development_data`. The example test checks that dependent contexts precede their sources. Actual cleanup requires plan, Apply and readback from the selected workspace.
