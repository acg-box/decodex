---
type: "Reference"
title: "Codex upstream maintenance"
description: "Review Codex changes, qualify retained behavior and resume an interrupted maintenance run."
tags: ["codex", "maintenance", "automation"]
openwiki_generated: true
verified:
  - by: openwiki/0.11.0
    at: 2026-12-26T20:09:52.047Z
sources:
  - id: openwiki-source-8037e2358a2c4f9b2c722a11
    resource: repo://AGENTS.md
  - id: openwiki-source-db677a1a49d79aa582cd4f1f
    resource: repo://apps/decodex-client/src/settings/agents.rs
  - id: openwiki-source-0f5f4ec32e280e80bc22af49
    resource: repo://automations/decodex/scripts/config/evaluate_automations.py
  - id: openwiki-source-fbc6868bdb4a02595051a16e
    resource: repo://automations/decodex/scripts/config/portfolio.py
  - id: openwiki-source-3122dd472ce3039751b99877
    resource: repo://automations/decodex/scripts/config/tests/test_portfolio.py
  - id: openwiki-source-14193a66abfb7d3230f476bf
    resource: repo://automations/portfolio.toml
  - id: openwiki-source-99e1051d423378c9417d6a88
    resource: repo://automations/upstream/checkpoint.mts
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
  - id: openwiki-source-2b08587e9b26e203156110c8
    resource: repo://crates/decodex-codex/src/app_server_client/context_preferences.rs
  - id: openwiki-source-75f737a722500e44692521ca
    resource: repo://crates/decodex-components/src/development.rs
  - id: openwiki-source-0d4c68456f2e50c6fc7ad5eb
    resource: repo://crates/decodex-components/src/install.rs
  - id: openwiki-source-2d990e4e2bc233a95b4894b9
    resource: repo://crates/decodex-components/src/pin.rs
  - id: openwiki-source-68238f7343c9fc1bd11783f3
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_recap_socket_tests.rs
  - id: openwiki-source-1e1e3397756e63672a9c1f2d
    resource: repo://crates/decodex-runtime/src/account_launch/agent_process_native_runtime_submit_tests.rs
  - id: openwiki-source-8a155c93f55f20176452e149
    resource: repo://crates/decodex-runtime/src/agent_message_history/tests.rs
  - id: openwiki-source-dbc533dc306a3f520c4241e0
    resource: repo://crates/decodex-runtime/src/agent.rs
  - id: openwiki-source-30c7edf894a639091ecbafc6
    resource: repo://crates/decodex-runtime/src/agent/tests/external_context.rs
  - id: openwiki-source-a7b97dd347fbe2f630692d12
    resource: repo://crates/decodex-runtime/src/agent/tests/native_agent_wake.rs
  - id: openwiki-source-0bdc548eba96b09c39e22383
    resource: repo://crates/decodex-runtime/src/agent/tests/result_integrity.rs
  - id: openwiki-source-e09ec698c2e4d73878b3aa45
    resource: repo://crates/decodex-runtime/tests/native_qualification/answer_display.py
  - id: openwiki-source-e7a53f398340c29957bd81d3
    resource: repo://crates/decodex-runtime/tests/native_qualification/native_session.py
  - id: openwiki-source-6cd65761e9a87b1e53c53373
    resource: repo://crates/decodex-runtime/tests/native_qualification/pending_mail.py
  - id: openwiki-source-dd880acfb699314e78cc9985
    resource: repo://database/src/agent/archive.rs
  - id: openwiki-source-c8b1a2a9f2113ec43d4066da
    resource: repo://Makefile.toml
  - id: openwiki-source-87eeaebc39a3d2229938f9d2
    resource: repo://scripts/macos/build_codex_source.mts
  - id: openwiki-source-e8c30c6f5849a5077d7b4aa5
    resource: repo://scripts/macos/build_codex_source.test.mts
  - id: openwiki-source-58e225584250806d8658ea09
    resource: repo://scripts/macos/prepare_codex.mts
  - id: openwiki-source-3b57179b92b257bc3fff51a1
    resource: repo://scripts/macos/stage_decodex_app.sh
  - id: openwiki-source-1295465b51f4c563c25d3f43
    resource: repo://scripts/macos/version_codex_source.py
  - id: openwiki-source-e201f60894c32a914dac99ee
    resource: repo://scripts/vnext/run_native_regression.py
generated: { by: "codex", at: "2026-12-26T20:09:52.047Z" }
---

# Codex upstream maintenance

## Desired registration and authority

The Codex app's standalone cron automation owns upstream maintenance. The
`automations/upstream/duty.json` declaration selects `gpt-6.3-astra`, reasoning
effort `ultra`, a new chat and assigned managed worktree for each occurrence,
and the daily UTC 20:05 cadence. The workload prompt is
`automations/upstream/prompts/maintainer.md`; `automations/portfolio.toml`
declares the app automation. A completed run chat can be archived independently
of the standalone schedule. The workload does not select the personal Assistant
role or its Memory.

Keep the former Decodex wake cancelled while the Codex app owns this workload.
Content Manager and Xurl Publisher remain retired. A checked-in declaration does
not prove registration or execution. During authorized manual catch-up, keep
recurring maintenance idle until the accepted handoff releases the manual owner.
Explicit user authorization controls resumption. Keep one checkpoint writer.
Existing-capability fixes can be delivered after required checks; new optional
product capabilities still need a user decision.

## Configure standalone daily runs

Use the supported Codex app automation operation to update the existing
`codex-upstream-maintainer` task. Select standalone cron execution, retain the
project, worktree isolation, model, effort and UTC cadence, and use the checked-in
workload prompt. Do not write private scheduler files directly.

Run `cargo +stable make test-automations` to compare the name, model, reasoning
effort and prompt path in the portfolio with the duty definition. To compare
the local task with the rendered portfolio, run
`python3 automations/decodex/scripts/config/evaluate_automations.py --json`.

Before changing schedulers, cancel the former internal wake through the supported
Decodex CLI and read back its absence. Confirm that no maintenance run still owns
the source checkout or checkpoint. Preserve the existing cursor, pending work and
qualified artifact receipts. Activate only the selected app automation and read
back its complete definition. The two scheduler changes are separate operations.

Configuration readback proves the selected task type and settings. It does not
prove a future scheduled execution. Observe the first occurrence separately:
verify its new chat, assigned worktree, model and effort, shared checkpoint and
actual result. Keep detailed scheduler and run receipts outside Git.

## Internal duty history

The earlier Decodex duty delivered scheduled turns to one persistent Agent's
existing native conversation. Its archive lifecycle cancelled that Agent's
wakes. Those acceptance receipts remain historical evidence; they do not prove
standalone fresh-chat execution. Keep `codex-upstream-maintenance-daily`
cancelled. The general [Agent duty commands](commands-and-validation.md#independent-agent-duties)
remain available for other continuing duties. Do not restore this maintenance
wake without a new user-selected ownership change.

## Review the delta against real consumers

Use the upstream capability when it meets the product need. Keep one owner for each decision and trace the core path from the caller to that owner. Fix the cause where it belongs. Rewrite or remove existing code when that makes the path simpler, more reliable or more efficient. Check the relevant failure cases before delivery.

Start from current Decodex main and inspect merged changes, open PRs and related active work. Record the official upstream revision, the installed Codex binary and its actual supported schema separately. Development can follow a fixed, reviewed official upstream commit before a Release exists. Formal Decodex releases use official Codex Releases that preserve the current merged baseline. Freeze the exact main commit for each review and qualification batch, and qualify the matching runtime artifact, helpers, provenance and schema before updating the lock. A prerelease label alone is not a reason to wait or ask again. Read consecutive incremental batches from a verified cursor. An upstream commit is discovery evidence, not automatic permission to add a product feature.

Read the changed source and tests, then trace each change to current consumers. A title, path classification or schema alone does not establish compatibility. Record tests read separately from tests executed. Leave unresolved source, tests or impact unreviewed; do not advance the contiguous cursor past those items. Keep pending implementation separate from completed review.

Classify each relevant change:

| Classification | Action |
| --- | --- |
| Existing consumer compatibility or correctness | Explain the concrete failure, adapt the current owner and validate the affected behavior |
| Native-owned behavior with no local adaptation | Record applicability; do not duplicate native execution or policy |
| New control, workflow, dashboard or automatic policy | Propose value, scope and maintenance cost; wait for the user's selection |
| Unsupported installed binary or unrelated platform | Record the boundary and defer the local consumer |

Use the [current product scope](../decisions/upstream-product-scope.md). Retired local plugin management, embedded HTML widgets and provider recovery recording must not return merely because upstream supports them.

For a new or changed capability, trace the action a user can take today. Check
the entry point, defaults and eligibility. For example, a native archive method
can exist even if a person can only close a tab. Record the gap or the reason
for exclusion with the consumer evidence. Repair a regression in retained
behavior. If the improvement needs a new product decision, check the proposal
list and linked issues before closing the batch. Update the existing proposal
when the evidence changes its value, cost or recommendation.

The earlier six-item selection delivered three read-only views and persistent attached branches. Guardian V3 still waits for upstream maturity in [issue #2563](https://github.com/acg-box/decodex/issues/2563). The user excluded the [custom managed configuration server](https://github.com/acg-box/decodex/issues/2564). The retained `retained_attached_forks` record binds item 4 to the existing runtime artifact, completed-turn attachment contract, exact regression identities and reproducible temporary-fixture runner. This feature delivery does not advance source review, select another runtime, certify the installed app or change the native schedule. No new decision remains in that earlier list. The later desktop selection and its held item 13 are recorded separately in [product scope](../decisions/upstream-product-scope.md#approved-desktop-refinements); they do not advance the review cursor or change the schedule.

## Choose execution by consumer

Upstream owns generic Codex correctness. Read the relevant upstream implementation and test bodies for every reviewed commit, then trace the behavior to an existing Decodex consumer. Reuse official upstream test evidence. Default execution covers affected Decodex regressions against the exact prepared artifact and helpers, plus the applicable repository gate.

Run a small upstream selection only for a concrete compatibility defect or specific missing proof for a retained fix. State the consumer and missing proof first. Do not inherit an earlier source-test cohort or select broad suites from changed paths or function-name patterns. An unresolved upstream fixture with no selected consumer remains a diagnostic limit; it does not create a Decodex repair item. Unread source or relevant test bodies still block the review cursor.

Register exact selectors and check the executed count and unmatched selectors. Nextest can replace binary environment paths with its own build outputs. Use the existing direct compiled-test entrypoint or native fixture when the signed helpers must run. Use already-managed tools and the repository version files. Workflow-only changes do not need app, provider or upstream suites. After code settles, run the final affected gate once and retain its actual scope.

Use the binary variable declared by each fixture. Some native tests require `DECODEX_NATIVE_BINARY`; other compiled tests use `DECODEX_TEST_CODEX_BINARY`. The completion-mail fixture uses `QUALIFIED_CODEX_BINARY` and the packaged helpers. It checks unsampled native `FINAL_ANSWER` messages through repeated manual compaction and cold continuation in both history modes and compaction routes. Its loopback-provider proof does not establish live-provider behavior or mid-turn preemption.

For a source build, set `DECODEX_APP_SIGN_IDENTITY` to an existing valid local signing identity before `cargo +stable make prepare-codex`. Keep certificate identities out of repository evidence. Import an existing signed artifact with `DECODEX_CODEX_DEVELOPMENT_RUNTIME="<qualified-runtime>" cargo +stable make prepare-codex`. Native account and cache fixtures normally use a system-temporary HOME. Working-directory authority still follows the OS account, so reuse the owned-checkout fixture for execution.

To run a selected native test in isolation, use `scripts/vnext/run_native_regression.py` with the runtime, lock and exact filter. The runner points both Codex binary variables and `DECODEX_TEST_CODEX_EXEC_SERVER` at the same runtime. It runs the selected ignored tests one at a time. For a test that starts an Assistant without a working folder, use `--owned-home`. The runner creates a disposable directory under the OS home so that the native working-directory check applies. It removes the test directory on exit.

## Publish a checkpoint

Save each completed review batch, qualification step and delivery step through
the publisher. Link the receipts and record the next unfinished action. After
an interruption, confirm ownership and the fixed target. Check the certified
prefix and saved work against current main and GitHub. Verify the outcome of
an interrupted push or merge before retrying. Resume at the first unverified
step and reuse only evidence that still matches the inputs.

After manual product work or catch-up, reconcile later merged deliveries with current main and their native receipts. Replace a stale continuation with one accurate next action. Keep deferred product decisions in their issues and pending indexes, separate from required daily repairs. Save the fixed target, certified prefix, remaining inventory, pending delivery and verification limits together. Completion of a fixed target does not certify later upstream commits.

The shared maintenance state directory contains the sole current `state.json`
cursor and pending-work index. Keep its accepted location under the Decodex
application data root across fresh chats and scheduler changes. The earlier
internal handoff records historical provenance, not current scheduler authority.
Preserve previous evidence directories. Establish one owner before a write. Use
the managed Node version from `site/.nvmrc` and the repository publisher:

```sh
node --experimental-strip-types automations/upstream/checkpoint.mts \
  --automation-dir "$DUTY_STATE_DIRECTORY"
node --experimental-strip-types automations/upstream/checkpoint.mts \
  --automation-dir "$DUTY_STATE_DIRECTORY" --input "$RUN_DIRECTORY/checkpoint.json" --dry-run
node --experimental-strip-types automations/upstream/checkpoint.mts \
  --automation-dir "$DUTY_STATE_DIRECTORY" --input "$RUN_DIRECTORY/checkpoint.json"
```

The first form is read-only. Its `state_sha256` binds a save to the state inspected by the owner. Put the input and detailed receipts in the native run directory. Use these fields:

| Input | Contract |
| --- | --- |
| `expected_state_sha256` | Digest from the latest state summary. A stale digest rejects the save. |
| `updates` | Current observations only: pending lists, `active_run`, `runtime_qualification`, `continuation`, `definition_update`, `followups`, `pending_wiki_lifecycle`, `last_run_receipt` or `current_qualification_receipt`. Preserve unrelated pending work. |
| `review`, `inventory` | Optional pair of JSON file paths, relative to the input file. Omit both for a pending-work or delivery-only save. |
| `observed_at` | Original fixed-target observation time. Required when the target changes. |
| `archive_fields` | Optional explicit list of reconciled historical root fields. The full original state is saved before those fields are removed. Current counters, certificates, pending fields and active owners cannot be archived through this option. |

The inventory is the complete consecutive delta after `review.start_exclusive`, through the frozen target. Each entry has a full `commit` SHA and `time`. The review contains a completed prefix in `records`. Every record has its one-based `index`, full `commit`, `source_review_complete: true`, `behavior`, `decodex_consumer`, a `classification` (`already_covered`, `native_owned`, `not_applicable`, `necessary_repair`, `optional_decision` or `deferred`), nonempty `implementation_symbols`, `tests_read`, `tests_executed` and `validation_limits`. Each read-test entry names `source`, `symbol`, `revision` and `body_read: true`. An empty executed list means no test was executed; it is not a pass. The owner must establish source order, completeness and the truth of the evidence.

The publisher validates the prefix and saves an immutable content-addressed review receipt before atomically replacing `state.json`. It derives the cursor, new certificate, remaining count, next commit and oldest unreviewed time together. Repeated complete prefixes do not add review counts or certificates. Exact input replay is read-only. Old certified ranges and limits remain intact. Caller-supplied cursor or counter updates are rejected.

Use this same entrypoint for pending work, runtime and delivery observations. It validates bookkeeping, not source semantics or actual artifact qualification. It is not a scheduler or distributed lock. Reconcile another active owner before writing. If publication fails, the old state remains current; an unreferenced prepared receipt is not a published checkpoint. Re-read the summary and reconcile before retrying. Do not restore an archive over newer pending work. Memory, old status blocks and dated receipts remain evidence rather than duplicate current instructions.

## Qualify a source runtime

The runtime lock can select an exact official source archive. Use the explicit development preparation command and shared component store described in [Runtime architecture](../architecture/runtime-architecture.md). Retain the repository's stable Rust build channel.

Check the [development lock](../../codex-runtime.lock.json) and the [latest stable Codex release](https://github.com/openai/codex/releases/latest) independently of the source cursor. The checkpoint summary reports `catalog_baseline`. `update_required` means that the numeric version sent during model discovery is behind. `unverified` means that the release check failed. Keep the comparison pending until the catalog is verified, even if the source review has no remaining commits.

Use the reviewed source to build a new component. Never relabel a prepared package. Compare `model/list` with the official stable CLI on the same account, provider and directory. Compare all visible IDs, effort levels, order and service tiers. The daily check does not replace a local installation. A local development install uses the qualified lock in the installed revision.

1. Verify the selected commit, official archive URL and SHA-256 digest. Use `<compatible version>+decodex.<full 40-character commit>` for a development build. The Code Mode helper embeds the Cargo package version. A compiler can remove build paths, so a path that includes the commit is insufficient evidence of identity. The builder recreates its extracted source with current file modification times. Source preparation sets the build version and changes the extracted workspace's Rust channel to `stable`, while preserving its component list. It regenerates the lock for local package versions and rejects external dependency-graph changes. The builder uses locked Cargo dependencies, stamps the selected commit and checks package identity. Refreshing the source timestamps prevents reuse of stale local Cargo artifacts.
2. Qualify the packaged executable, Code Mode helper, `rg` and the required standalone executor. The builder requires `bin/codex-exec-server` and signs and verifies these components. The shared component store requires that same executor path and checks development executable/helper commits, CLI version, signatures and generated experimental app-server schemas against the local adapter and pinned fingerprint. It records archive and executable hashes with the fixed source requirement. The selection changes only after the prepared component verifies. App startup and packaging never compile Codex.
3. Exercise the affected native behavior and current local consumer before delivering a lock update. A matching schema establishes protocol structure. It does not establish saved-permission behavior, compaction, transport lifecycle or desktop acceptance. Keep source review, artifact qualification, merge, installed identity and live acceptance as separate evidence. If a retained contract fails on the candidate and passes on the selected artifact, keep the runtime lock unchanged. Save the exact failure, original-artifact comparison and supported next action; deliver independent component or fixture repairs separately. A completed source-review prefix does not deliver native fixes in an unselected artifact.

Read the development lock and linked current qualification for the selected source, component identities, executed identities and limits. Do not copy each daily target or cohort count into this procedure. A source test can select its own helpers; that result does not establish execution of the signed production artifact.

For retained answer display, check the native completion and cold-history flags together with the local text projection. Keep those two proof boundaries separate in the [acceptance record](../testing/upstream-acceptance-boundaries.md#native-answer-display).

The provider-recovery follow-up distinguishes native admission from an obsolete fixture expectation. A saved-provider conversation resumes after its provider is restored. The approved alternative creates a new native fork on the current provider through the existing review and receipt flow. Keep source-provider and history assertions, test both routes against the exact artifact, and record the revised contract separately from the earlier failure. The qualified development lock preserves that recovery route. Each later runtime update must pass the affected native consumer and component checks against the new artifact. Historical cohort passes remain bound to the original artifact and source scope. The user excluded the [managed HumanCommand checkpoint](https://github.com/acg-box/decodex/issues/2585). Keep that capability unadvertised. Verify the retained approval paths for each migration. Runtime qualification does not activate the schedule; explicit user authorization and app automation readback govern resumption.

## Retain evidence after artifact cleanup

The [portable evidence router](../../automations/upstream/retained-evidence.json) identifies the current runtime evidence and the digest of the [stable retained contract catalog](../../automations/upstream/retained-contracts.json). The catalog keeps consumer requirements, selected product decisions and original feature-qualification limits. Change it only when those contracts or their evidence change. The linked [current source review](../../automations/upstream/current-review.json) records each reviewed behavior, source and test references, concrete consumers and validation limits. The [current qualification](../../automations/upstream/qualification.json) records the exact CLI and helpers, reusable fixture hashes and executed test identities. These current records are replaced when the baseline changes; Git retains earlier versions. The shared maintenance state directory owns the live cursor, pending work and detailed run receipts. The index does not turn a source review, a historical test selection or a merged PR into fresh artifact qualification.

Keep the router compact and use Git history for replaced entries. Wiki records stable responsibilities, behavior and procedures. Prefer narrow source/test or stable-contract Claim evidence; link current qualification instead of copying per-run counters and hashes into several pages. Use one page job at a time and retain unrelated stale work with its owner rather than expanding this batch. Keep binaries, build trees, real account data, personal paths, native scheduler definitions and raw logs outside the repository. Preserve a required custom regression fixture with its repository test owner so that removal of a local run directory does not remove the only implementation.

Missing local products or logs do not block independent source review. Reconcile the index with current source, tests and public delivery evidence. Reconstruct only the affected proof and prepare an exact artifact again when required. Qualify the rebuilt artifact separately; do not identify it as the deleted original. Record unrecovered historical claims as unknown, scope a proof gap to the action that needs it, and retain the existing cursor and runtime baseline until their own requirements are met.

## Select an official Release

Use `DECODEX_CODEX_RELEASE=<exact-version> cargo make pin-codex` to prepare `codex-runtime.release.lock.json`. The command resolves the official tag and asset digest, verifies the downloaded package and schema, and rejects a Release that does not contain the current development baseline. Do not lower the baseline or label old code as a newer artifact to make this check pass.

The ancestry check preserves source inclusion; it does not prove behavior. Verify affected native regressions and retained fixes against the actual package and helpers before approving a Release requirement. Source review, the local development artifact, the selected Release and the installed application remain separate identities.

`DECODEX_BUILD_CHANNEL=release scripts/macos/stage_decodex_app.sh` requires the official Release requirement to cover the current baseline. Ordinary staging uses the development requirement. Both embed a requirement and use the same runtime cache logic; they do not embed Codex. See [Commands and validation](commands-and-validation.md).

## Preserve tool authority during continuation

`AgentCoordinator::dispatch_input` sends direct root requests and saved user replies as user input. Delegation, scheduled wakes and capacity retries use an empty input array and a `decodex` tool output named `work_instruction`, `work_wake` or `capacity_retry`. A retry retains its native retry trigger. Rejection must not cause the application to replay this output as user input.

The encoder adds `retain: true` only to `work_instruction` outputs. This covers compatibility initial delegation and explicit follow-up instructions. Scheduled wakes, capacity retries and other external results do not request retention. The output keeps its application tool role. Native feature configuration and the native retention budget decide whether it survives compaction; the annotation does not force preservation.

Validate selected retention against the exact native artifact. Check compaction and cold resume, tool provenance, absence of duplicate insertion, and the disabled-feature and unselected-output controls. Save the dated qualification receipt in the automation directory. This wiki records the ownership boundary and reusable procedure.

## Configure native context defaults

Settings > Agents > Context defaults and manual `config.toml` edits use the same native configuration. The two settings are `features.async_compaction` and `features.retain_client_tool_outputs`. An omitted effective value uses `defaultEnabled` from the native feature catalog. An explicit project value takes priority, and the catalog's `enabled` value does not replace another working directory's configuration. A configured preference does not bypass native runtime eligibility or capacity limits.

The settings owner reads the user layer and effective project configuration, then writes one versioned boolean through native `config/batchWrite`. It preserves an existing async threshold table and distinguishes the saved user value from a higher-priority override. The write does not reload the configuration of loaded conversations; it changes defaults for new conversations. A lost reply requires readback, not automatic replay.

Background compaction can prepare work before foreground compaction needs it. Extra or discarded requests can add cost. Native fixtures establish behavior under their recorded conditions; they do not establish a real-provider latency or cost benefit. See [acceptance boundaries](../testing/upstream-acceptance-boundaries.md).

The selected per-server cached MCP catalog switch shares this versioned native writer. It saves only an existing user-configured server’s `startup_readiness` as `catalog` or `connection`. Configuration roundtrips do not establish cache performance, live tool execution or installed-app acceptance. See [retained switches](../workflows/models-and-settings.md#find-the-retained-switches).

## Deliver small complete batches

This repository uses no GitHub labels. Create issues and pull requests without labels.

Complete source and portable evidence edits before starting Wiki page jobs. Run `cargo +stable make test-automations` to verify that the SHA-256 digest in the evidence router matches the contract catalog at its declared path. If the check fails, review the catalog change and update the router to match the accepted version. Freeze these inputs during generation. Keep live PR, CI and merge observations in native receipts so bookkeeping does not repeatedly invalidate Wiki evidence. If source changes during generation, reconcile it through the supported lifecycle without adding unrelated runtime tests.

Finish code, tests, portable evidence and related OpenWiki jobs locally before the first push when practical. Use small signed commits and a focused PR. Public code commit references are sufficient; keep the PR number, live CI and merge receipt native. Do not add a commit only to backfill a PR link. Wait for the final PR head's required checks, merge with an imperative commit message and verify remote main contains the delivered head and merge. Do not hold completed independent work behind an unfinished broad catch-up batch. Distinguish source implementation, local tests, native fixtures, desktop acceptance, installation and release.

Keep the automation's durable cursor and pending delivery records in its own directory. Record unread upstream commits separately from known implementation gaps. Historical completion words in archived notes do not create new pending work.

Match checks to the changed behavior. Use isolated temporary fixtures, retain only necessary evidence and clean owned temporary resources after use. Do not create a new HOME directory for each desktop attempt. Do not launch multiple application instances merely to repeat a blocked interaction.

## Notifications and historical records

For each new or materially changed choice, give one example of what the user
could do in Decodex and what would happen. Explain the benefit, ongoing cost
and uncertainty. Recommend adoption, deferral or rejection and give the
reason. If you recommend deferral, identify the evidence that would change
that recommendation. Omit unchanged, declined and delivered choices.

Read bounded fields, complete relevant symbols and one page job at a time. Keep full raw output native. If output truncates, narrow the next read. Report useful Decodex merges and actionable blockers concisely; remain quiet when nothing changes. Unconsumed upstream failures and unchanged inherited warnings need notification only when they change a Decodex decision or require action. Optional proposals require a user decision before implementation. When enabled by the current operator decision, run once daily without a task-defined duration limit. Continue across small review and delivery batches until the fixed upstream target and its required repair, artifact qualification, PR, CI and merge work are complete. End early only when a concrete blocker requires user input or an external change. Save the exact continuation and pending CI head, preserve active processes and changes, and prevent overlapping runs.

The automation directory's `state.json` owns the current reviewed cursor, next unreviewed commit, pending adaptations, PRs and separate baseline-audit queue. Apply the latest explicit operator decision; neither old pause notes nor old resumption notes determine current host state. Complete or repair existing PRs first; avoid overlapping runs and duplicate implementation.

## Project and Work delivery evidence

The stable contract catalog has a separate `retained_project_agent_work` qualification for the direct schema56/protocol3 change and global Guardian. It records exact source, artifact/helper/schema identities, reusable tests, executed counts and unmeasured limits. It does not advance the upstream source-review cursor. Its original source and synthetic qualification does not certify an installed app. The separate `installed_acceptance` entry binds later authorized local development acceptance to its own signed application identity and measured limits; it does not authorize release or a runtime-baseline change. The accepted private Review Details decision is implemented; unrelated optional proposals keep their recorded decisions. The supported Codex app automation readback owns the actual schedule status; earlier native duty acceptance remains historical. A product receipt does not prove that the schedule is paused or authorize activation. Reconcile delivered changes with current main and pending native receipts; resuming a paused schedule still requires explicit user authorization.
