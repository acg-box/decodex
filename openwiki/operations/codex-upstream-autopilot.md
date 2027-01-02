---
type: "Reference"
title: "Codex upstream maintenance"
description: "Review Codex changes, qualify retained behavior and resume an interrupted maintenance run."
tags: ["codex", "maintenance", "automation"]
openwiki_generated: true
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T04:29:40.265Z
sources:
  - id: openwiki-source-8037e2358a2c4f9b2c722a11
    resource: repo://AGENTS.md
  - id: openwiki-source-db677a1a49d79aa582cd4f1f
    resource: repo://apps/decodex-client/src/settings/agents.rs
  - id: openwiki-source-3da233401a69fd828c4fb012
    resource: repo://apps/decodex-components/src/install.rs
  - id: openwiki-source-997ac523507bcd988ef441d0
    resource: repo://apps/decodex-components/src/lib.rs
  - id: openwiki-source-ea0ea3f37cd11640f21c3ed1
    resource: repo://apps/decodex-components/src/pin.rs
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
  - id: openwiki-source-c8b1a2a9f2113ec43d4066da
    resource: repo://Makefile.toml
  - id: openwiki-source-ce544b0e849ab01b45307c54
    resource: repo://packages/decodex-codex/src/app_server_client/context_preferences.rs
  - id: openwiki-source-daf7edf6f82b3a3e5e95fab1
    resource: repo://packages/decodex-database/src/agent/archive.rs
  - id: openwiki-source-f481660441a21bcc4441f1b8
    resource: repo://packages/decodex-database/src/assistant.rs
  - id: openwiki-source-902f6eae15f09da01e66b067
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_recap_socket_tests.rs
  - id: openwiki-source-7891c17fd7b234c92fd39057
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_runtime_submit_tests.rs
  - id: openwiki-source-d4bcfe4f37f757fdc6761e7e
    resource: repo://packages/decodex-runtime/src/agent_api_pricing/speed.rs
  - id: openwiki-source-0f4b64412a1cef5d7d8be3ce
    resource: repo://packages/decodex-runtime/src/agent_message_history/tests.rs
  - id: openwiki-source-b6c7e1ff59c73b0e854405e3
    resource: repo://packages/decodex-runtime/src/agent.rs
  - id: openwiki-source-de93048e9c81c4c2db07f473
    resource: repo://packages/decodex-runtime/src/agent/tests/external_context.rs
  - id: openwiki-source-27d68226c8a805dd08e87d34
    resource: repo://packages/decodex-runtime/src/agent/tests/native_agent_wake.rs
  - id: openwiki-source-3aedb1c790c10e2312cee631
    resource: repo://packages/decodex-runtime/src/agent/tests/result_integrity.rs
  - id: openwiki-source-9129221f4780a56670566631
    resource: repo://packages/decodex-runtime/tests/native_qualification/answer_display.py
  - id: openwiki-source-cca45e694923f9f1e37b8ca7
    resource: repo://packages/decodex-runtime/tests/native_qualification/native_session.py
  - id: openwiki-source-c5f77d2ce3c5457ea22bdc80
    resource: repo://packages/decodex-runtime/tests/native_qualification/pending_mail.py
  - id: openwiki-source-3b57179b92b257bc3fff51a1
    resource: repo://scripts/macos/stage_decodex_app.sh
  - id: openwiki-source-e201f60894c32a914dac99ee
    resource: repo://scripts/vnext/run_native_regression.py
generated: { by: "codex", at: "2027-01-01T06:41:39.431Z" }
---

# Codex upstream maintenance

## Desired registration and authority

The Codex app's standalone cron automation owns upstream maintenance. The
`automations/upstream/duty.json` declaration selects `gpt-6.3-astra`, reasoning
effort `xhigh`, a new chat and assigned managed worktree for each occurrence,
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

Start from current Decodex main. Check open PRs, recent merges and active owners. Freeze the upstream main revision for source review. Track the reviewed prefix, selected package and installed application separately. Review consecutive batches even if OpenAI has not published a package yet. A reviewed change can still need a package, a consumer repair or a product decision.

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
behavior. For a new product decision or deferred research, follow the
[issue procedure](#publish-a-checkpoint) before closing the batch.

The earlier six-item selection delivered three read-only views and persistent attached branches. Guardian V3 still waits for upstream maturity in [issue #2563](https://github.com/acg-box/decodex/issues/2563). The user excluded the [custom managed configuration server](https://github.com/acg-box/decodex/issues/2564). The retained `retained_attached_forks` record binds item 4 to the existing runtime artifact, completed-turn attachment contract, exact regression identities and reproducible temporary-fixture runner. This feature delivery does not advance source review, select another runtime, certify the installed app or change the native schedule. No new decision remains in that earlier list. The later desktop selection and its held item 13 are recorded separately in [product scope](../decisions/upstream-product-scope.md#approved-desktop-refinements); they do not advance the review cursor or change the schedule.

## Choose execution by consumer

Upstream owns generic Codex correctness. Read the relevant upstream implementation and test bodies for every reviewed commit, then trace the behavior to an existing Decodex consumer. Reuse official upstream test evidence. Default execution covers affected Decodex regressions against the exact prepared artifact and helpers, plus the applicable repository gate.

Run a small upstream selection only for a concrete compatibility defect or specific missing proof for a retained fix. State the consumer and missing proof first. Do not inherit an earlier source-test cohort or select broad suites from changed paths or function-name patterns. An unresolved upstream fixture with no selected consumer remains a diagnostic limit; it does not create a Decodex repair item. Unread source or relevant test bodies still block the review cursor.

Register exact selectors and check the executed count and unmatched selectors. Nextest can replace binary environment paths with its own build outputs. Use the existing direct compiled-test entrypoint or native fixture when the signed helpers must run. Use already-managed tools and the repository version files. Workflow-only changes do not need app, provider or upstream suites. After code settles, run the final affected gate once and retain its actual scope.

Use the binary variable declared by each fixture. Some native tests require `DECODEX_NATIVE_BINARY`; other compiled tests use `DECODEX_TEST_CODEX_BINARY`. The completion-mail fixture uses `QUALIFIED_CODEX_BINARY` and the packaged helpers. It checks unsampled native `FINAL_ANSWER` messages through repeated manual compaction and cold continuation in both history modes and compaction routes. Its loopback-provider proof does not establish live-provider behavior or mid-turn preemption.

Use the official package for tests. Decodex verifies the original CLI and helpers without a local signing identity. Keep test homes separate from personal accounts and MCP credentials. The operating system still checks the working directory against the user account.

Use `scripts/vnext/run_native_regression.py` with an exact `--filter`. The default is the checked-in lock. Pass `--lock <candidate>` to test a different package. The runner prepares that package in a disposable home, binds both binary variables and `DECODEX_TEST_CODEX_EXEC_SERVER` to it and runs selected tests serially. Use `--owned-home` for an Assistant without a working folder. The runner removes the test home on exit.

## Publish a checkpoint

Save each completed review batch, qualification step and delivery step through
the publisher. Link the receipts and record the next unfinished action. After
an interruption, confirm ownership and the fixed target. Check the certified
prefix and saved work against current main and GitHub. Verify the outcome of
an interrupted push or merge before retrying. Resume at the first unverified
step and reuse only evidence that still matches the inputs.

After manual product work or catch-up, reconcile later merged deliveries with current main and their native receipts. Replace a stale continuation with one accurate next action. Save the fixed target, certified prefix, remaining inventory, pending delivery and verification limits together. Completion of a fixed target does not certify later upstream commits.

[GitHub Issues](https://github.com/acg-box/decodex/issues) is the only backlog for product choices and deferred research. This keeps a closed decision from reappearing in another queue. Search open and closed issues and their comments by upstream link, capability and user outcome. Reuse the same issue across commits. Respect closed decisions. Add evidence only when it changes the decision. If no match exists, create one issue in English without labels. Give a public example, link the upstream change, describe the trade-offs and explain when to revisit it. An issue grants no implementation approval.

Read back the issue. For an uncertain write, search again before retrying. If the result is unclear or disclosure would expose private information, save the operational blocker and keep the cursor before that commit. Do not copy an issue list or live status into local state.

The shared maintenance state directory contains the sole current `state.json`
cursor and operational delivery records. Keep its accepted location under the Decodex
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

For each new `optional_decision` or `deferred` record, set `issue` to `https://github.com/acg-box/decodex/issues/<number>`. The publisher checks the link format. The maintainer verifies the actual issue on GitHub. Several records can cite the same issue. Existing certificates remain valid. To retire a previous local list, verify each issue first and use `archive_fields` to preserve the original state.

The publisher validates the prefix and saves an immutable content-addressed review receipt before atomically replacing `state.json`. It derives the cursor, new certificate, remaining count, next commit and oldest unreviewed time together. Repeated complete prefixes do not add review counts or certificates. Exact input replay is read-only. Old certified ranges and limits remain intact. Caller-supplied cursor or counter updates are rejected.

Use this same entrypoint for pending work, runtime and delivery observations. It validates bookkeeping, not source semantics or actual artifact qualification. It is not a scheduler or distributed lock. Reconcile another active owner before writing. If publication fails, the old state remains current; an unreferenced prepared receipt is not a published checkpoint. Re-read the summary and reconcile before retrying. Do not restore an archive over newer pending work. Memory, old status blocks and dated receipts remain evidence rather than duplicate current instructions.

## Qualify the daily Alpha

Use the official OpenAI-signed Alpha for daily builds. This keeps the upstream signing identity, entitlements and version intact. The [component store](../architecture/runtime-architecture.md) verifies the pinned package. Decodex does not compile, re-sign or relabel Codex.

On every run, check the [daily lock](../../codex-runtime.lock.json) against the [latest Stable](https://github.com/openai/codex/releases/latest), even if the source cursor is current. The checkpoint reports `catalog_baseline`. Native catalog requests use the numeric version without the Alpha suffix. `update_required` indicates a numeric gap. `unverified` means that the package version or Stable lookup could not be verified. A current number alone cannot prove the model choices match.

Published rates can change without a CLI release. The daily maintainer runs the same parser as the service. Run `cargo +stable test --locked -p decodex-runtime --lib agent_api_pricing::speed::tests::published_rates_match -- --ignored --exact --nocapture` and require one passing test. It reads both official pages and compares the refreshed disk cache with the [bundled rates](../../packages/decodex-runtime/src/agent_api_pricing/official-rates.json).

Compare regular included usage and credit rates. Exclude temporary offers and account-specific discounts. If the comparison fails, check the published model groups, columns, limits and credit conditions. Change the parser and the reviewed scope only after you verify what the new text means. Keep a failed read pending with the package evidence. The live check is separate from the ordinary offline tests. It does not publish prices to clients. See [model selection](../workflows/models-and-settings.md#unavailable-models-and-speed).

Run `cargo +stable make pin-codex-daily` after updating the certified review record. This command writes a candidate to `target/codex-runtime.daily.lock.json`. It checks published packages independently of the source delta. A package can arrive after the source review. If the candidate is unchanged, retain the lock and keep missing changes pending. If selection fails, ignore any previous candidate file.

1. Check the tag commit and the last main commit it contains. Successive tags can have independent version commits. The included main revision must cover the current package and lie within the reviewed prefix. Inspect the tag-only changes and any backports. Review outstanding changes since the last selected package.
2. Prepare the candidate in an isolated store and check its signed executables, hashes, generated schema and affected native consumers. Compare `model/list` on the same account, provider and directory for changes to the version or catalog. Check visible models, effort choices, defaults and service tiers.
3. Promote the tested lock to `codex-runtime.lock.json` only after the affected checks pass. If the candidate fails a retained contract, keep the approved lock and compare the failing case against its package. Record the limit and next action. Keep source review, package qualification, delivery and installed acceptance separate.

Use the [current qualification](../../automations/upstream/qualification.json) for the selected source, release, helpers, tests and limits. A schema proves structure. Use the signed executable to establish behavior.

For retained answer display, check the native completion and cold-history flags together with the local text projection. Keep those two proof boundaries separate in the [acceptance record](../testing/upstream-acceptance-boundaries.md#native-answer-display).

The provider-recovery follow-up distinguishes native admission from an obsolete fixture expectation. A saved-provider conversation resumes after its provider is restored. The approved alternative creates a new native fork on the current provider through the existing review and receipt flow. Keep source-provider and history assertions, test both routes against the exact artifact, and record the revised contract separately from the earlier failure. Verify that recovery route when the selected package changes. Each later runtime update must pass the affected native consumer and component checks against the new artifact. Historical cohort passes remain bound to the original artifact and source scope. The user excluded the [managed HumanCommand checkpoint](https://github.com/acg-box/decodex/issues/2585). Keep that capability unadvertised. Verify the retained approval paths for each migration. Runtime qualification does not activate the schedule; explicit user authorization and app automation readback govern resumption.

## Retain evidence after artifact cleanup

The [portable evidence router](../../automations/upstream/retained-evidence.json) identifies the current runtime evidence and the digest of the [stable retained contract catalog](../../automations/upstream/retained-contracts.json). The catalog keeps consumer requirements, selected product decisions and original feature-qualification limits. Change it only when those contracts or their evidence change. The linked [current source review](../../automations/upstream/current-review.json) records each reviewed behavior, source and test references, concrete consumers and validation limits. The [current qualification](../../automations/upstream/qualification.json) records the exact CLI and helpers, reusable fixture hashes and executed test identities. These current records are replaced when the baseline changes; Git retains earlier versions. The shared maintenance state directory owns the live cursor, pending work and detailed run receipts. The index does not turn a source review, a historical test selection or a merged PR into fresh artifact qualification.

Keep the router compact and use Git history for replaced entries. Wiki records stable responsibilities, behavior and procedures. Prefer narrow source/test or stable-contract Claim evidence; link current qualification instead of copying per-run counters and hashes into several pages. Use one page job at a time and retain unrelated stale work with its owner rather than expanding this batch. Keep binaries, build trees, real account data, personal paths, native scheduler definitions and raw logs outside the repository. Preserve a required custom regression fixture with its repository test owner so that removal of a local run directory does not remove the only implementation.

If a local package or receipt is missing, continue independent source review. Fetch the same pinned package when available and reconstruct only the affected evidence. A different package needs its own qualification. Mark unrecovered historical results as unknown and preserve the certified cursor.

## Select a package for formal release

Run `cargo +stable make pin-codex`. It writes `codex-runtime.release.lock.json`. Prefer a newer compatible Stable that covers the approved daily baseline. When no Stable qualifies, keep the exact approved daily package. A lookup failure stops selection. An explicit `DECODEX_CODEX_RELEASE` must identify a newer eligible version in the selected channel.

Run the affected native regressions with the selected Stable before approving it. Ancestry and the recorded baseline identify the comparison. They cannot show that a behavior still works.

`DECODEX_BUILD_CHANNEL=release scripts/macos/stage_decodex_app.sh` checks the separate requirement against the current daily lock. Ordinary staging uses the daily lock. Both paths embed the requirement and use the same component store. Neither ships a second copy of Codex. See [Commands and validation](commands-and-validation.md).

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

The automation directory's `state.json` owns the current reviewed cursor, next unreviewed commit, pending adaptations and PRs. Follow the latest explicit operator decision about activation. Complete or repair existing PRs first; avoid overlapping runs and duplicate implementation.

## Project and Work delivery evidence

The stable contract catalog has a separate `retained_project_agent_work` qualification for the direct schema56/protocol3 change and global Guardian. It records exact source, artifact/helper/schema identities, reusable tests, executed counts and unmeasured limits. It does not advance the upstream source-review cursor. Its original source and synthetic qualification does not certify an installed app. The separate `installed_acceptance` entry binds later authorized local development acceptance to its own signed application identity and measured limits; it does not authorize release or a runtime-baseline change. The accepted private Review Details decision is implemented; unrelated optional proposals keep their recorded decisions. The supported Codex app automation readback owns the actual schedule status; earlier native duty acceptance remains historical. A product receipt does not prove that the schedule is paused or authorize activation. Reconcile delivered changes with current main and pending native receipts; resuming a paused schedule still requires explicit user authorization.

## Compare native behavior before replacement

- For Codex-backed behavior, inspect the relevant official `openai/codex` source,
  protocol schema, and tests before implementing a local replacement.
- Record the upstream commit and distinguish upstream main from capabilities in
  the installed Codex binary. Generate schemas from that binary to verify support.
- Check official Codex packages on every review, even when the source cursor
  is current. Follow the [package policy](codex-upstream-autopilot.md).
  Compare native `model/list` efforts and tiers on the same account and
  provider when the version or catalog changes. Keep gaps pending until
  verified. Preserve the OpenAI signature and version.
- Reuse native conversation, usage, context, recovery, and agent capabilities when
  supported. Keep Decodex-specific presentation and coordination in this repository.
- When upstream changes [usage refresh](accounts-and-routing.md#usage-refresh)
  or [model discovery](../workflows/models-and-settings.md#model-catalog-and-startup),
  compare the official client triggers and intervals. Update the retained tests
  and owning page together. Keep inactive accounts on a slower schedule.
- Keep reference checkouts out of tracked application sources. Do not execute
  upstream setup scripts merely to read source or compare protocols.
