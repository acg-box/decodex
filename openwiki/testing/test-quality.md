---
type: Guide
title: Test quality and coverage
description: Behavior-first test ownership, useful architecture checks, and the limits of cleanup and visual evidence.
tags: [testing, maintenance]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-01T19:18:25.562Z
sources:
  - id: openwiki-source-95772fa38252ded838ec3a2f
    resource: repo://.config/nextest.toml
  - id: openwiki-source-b699f80d2ba1267a6634819d
    resource: repo://apps/decodex-cli/Cargo.toml
  - id: openwiki-source-230c7c1843682509316cd745
    resource: repo://apps/decodex-cli/tests/account_route_process.rs
  - id: openwiki-source-bb00b4ac55e7582d5a15e8a4
    resource: repo://apps/decodex-client/Cargo.toml
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-87579f563b92dea38decb6e8
    resource: repo://apps/decodex-client/src/client/delivery.rs
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-712aec84cbf36be653d4f0ee
    resource: repo://apps/decodex-client/src/composer/suggestions.rs
  - id: openwiki-source-6b21da5bb6efaf63c2d410b5
    resource: repo://apps/decodex-client/src/motion.rs
  - id: openwiki-source-added8a8a6668440f9e62256
    resource: repo://apps/decodex-client/src/timeline/tests.rs
  - id: openwiki-source-966c6f45ebfd665507e5d3e7
    resource: repo://apps/decodex-client/src/work/relations/links.rs
  - id: openwiki-source-fe484c91671dfa1f398a9464
    resource: repo://apps/decodex-client/src/work/relations/paint.rs
  - id: openwiki-source-64e4d277e427e27f51ec8bd2
    resource: repo://apps/decodex-client/src/work/relations/paint/animation.rs
  - id: openwiki-source-5d44ed29e7888587b4195dfe
    resource: repo://apps/decodex-client/src/work/relations/routing.rs
  - id: openwiki-source-b4ed5751d63cafcaf979a896
    resource: repo://apps/decodex-client/src/work/relations/scene/tests.rs
  - id: openwiki-source-6589bddf4c026fe93831a833
    resource: repo://apps/decodex-client/src/work/relations/scopes.rs
  - id: openwiki-source-bc99e2ed516798ae8cac5ece
    resource: repo://apps/decodex-client/src/workspace/benchmark/refresh.rs
  - id: openwiki-source-f7ecbc6c02d8c1b7873858d6
    resource: repo://automations/upstream/checkpoint.test.mts
  - id: openwiki-source-7dcbb082d2502f1ec4386c39
    resource: repo://automations/upstream/prompts/maintainer.md
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-c8b1a2a9f2113ec43d4066da
    resource: repo://Makefile.toml
  - id: openwiki-source-36b9bb225c3af9a7120d61f6
    resource: repo://packages/decodex-account-login/src/lib.rs
  - id: openwiki-source-5b5c12f5e49444c412e574f8
    resource: repo://packages/decodex-protocol/src/agent_timeline.rs
  - id: openwiki-source-3811d27bf6b54d70adc28009
    resource: repo://packages/decodex-runtime/src/account_login_native_tests.rs
  - id: openwiki-source-fbc12350eba748bf2f78d224
    resource: repo://packages/decodex-runtime/src/account_service.rs
  - id: openwiki-source-5b64299c5e2f5b3bebd5f240
    resource: repo://scripts/vnext/local_database_gate.py
  - id: openwiki-source-6f0b8e57f8e8c1fc0c86c9b5
    resource: repo://tests/scripts/test_account_login_architecture.py
generated: { by: "codex", at: "2026-12-26T20:09:52.047Z" }
---

# Test quality and coverage

Keep a test when it can detect a meaningful change in supported behavior. Exact wire values, persisted identities, permissions and duplicate-effect prevention are contracts. A copied color, helper name, source statement or current catalog length usually is not.

Assistant renewal regressions check that a retained draft can still be edited and submitted after a verified successor or restart. Retaining its text alone does not prove that the input bar is usable. History tests round-trip nonempty native-source maps through the tagged wire response; a page-only fixture does not cover that decoder path.

Test both orders of the send receipt and the first history update. An accepted message should stay visible. A real failure must release the preview so the user can recover. Check the provider request count after a new reply, after reopening the same conversation and after clearing a restored draft. Only the new reply can start automatic sampling.

## Choose the owner

| Contract | Retained evidence |
| --- | --- |
| Native account login | Browser and device prompts, matching completion, cancellation races, private home checks, cleanup after identity changes and an optional handshake with the installed Codex binary |
| Client/service separation | Parsed Cargo dependencies and dedicated protocol surface checks |
| Provider refresh endpoint | Rust tests call the endpoint selector and loopback validator under the relevant build configuration |
| Recovery and persistence | SQLite restart, stale-owner, lost-reply and exact receipt scenarios |
| Desktop interaction | Input, focus, disclosure and lifecycle behavior tests; actual app review for visual quality |
| Packaging | Signed bundle inspection and native ABI checks |

A source scan can enforce a narrow explicit boundary, but it does not prove execution or security. Do not duplicate a behavioral test with assertions that its function name or implementation statement appears in a file. Keep license and provenance records intact when removing incidental source assertions.

Upstream implementation and test bodies are required source-review evidence, but generic Codex correctness remains upstream-owned. Daily maintenance executes affected Decodex consumers against the selected artifact. A targeted upstream test needs a concrete compatibility question or missing retained-fix proof. Workflow-only changes use the automation gate; do not repeat app or provider suites.

The checkpoint regressions protect observable state publication: a completed prefix updates cursor, certificate and remaining work together; stale input and unread evidence leave state unchanged; exact replay avoids duplicate counts; explicit archival preserves the original. They do not certify source-review truth or provide a second scheduler.

## Avoid duplicate execution

Run the client suite in `decodex-client`. Check the drawable behavior in the running application. Pair deterministic interpolation and reversal checks with normal-speed input, resizing, interruption, focus changes and restored history.

Process fixtures have a separate serialized test group. CLI shutdown fixtures reserve the available test threads so unrelated heavy work does not consume their bounded startup window. These scheduling rules protect test reliability; they are not performance acceptance.

The native-media group runs one exchange at a time. Packet-flow checks reserve the available test threads for their wall-clock deadlines. These settings do not qualify a physical microphone or provider.

Run the local database gate and the full process acceptance tests in sequence when they share a Cargo target directory. The database check runs the default CLI build. The account routing tests launch the same executable path with the process fixture enabled. Concurrent runs can replace the executable before a test starts.

## Share setup only when it helps

Small local fixtures can be clearer than a shared test framework. Share setup when its identity and lifecycle are truly the same. Keep different startup orders, native versus fabricated servers, and separate public consumers independent. Similar names do not make two failure scenarios duplicates.

Motion tests should use controlled times where possible. Fixed intermediate wall-clock samples do not establish smooth animation. Installed-app review is still needed for material, clipping, alignment and scrolling.

Use a fixed draft when you measure the mounted NSH controls. A random welcome quote can wrap. Give an attachment button keyboard focus, then remove the item. Repeat with the last item. In the first frame, the editor must request keyboard focus and stay next to the toolbar. Narrow the editor until it scrolls, then widen it until exactly six lines fit. Compare this width with a fresh draft. The scroll bar must release the space it used.

In the running app, compare visible glyphs with the glass outline. Button frames include invisible space. Check the divider and the primary action with one attachment and several. Repeat after you cancel a selection and after you change the text size.

For the Dock, check the initial fit, the zoom transition and sustained motion separately. Open the inspector next to a selected relationship. Check that the complete label fits and that the new label position opens the same relationship. Test the nearest stroke where links overlap. Zoom out until a resource cannot show a line of text. Check its marker and hover information. A hidden project title must have no click target. Pair the [Mac benchmark](../operations/commands-and-validation.md#compare-mac-client-performance) with a visual check of the same agents. Update counts alone cannot prove that each frame reached the display.

## Cleanup evidence

Nextest `LEAK` output means that captured output did not close within the runner's exit window; it does not by itself identify an application-owned survivor. The historical macOS Nextest 0.9.143 investigation reproduced sibling capture-pipe inheritance. The original test passed repeated isolated checks; the original marker had no pipe trace. Preserve those limits and diagnose each new marker on its own evidence. Do not change the timeout, skip tests or serialize the default suite merely to hide a marker. See the [validation guide](../operations/commands-and-validation.md#nextest-exit-markers) and its immutable historical diagnosis link.

Record the removed assertion, the contract it purported to protect, and the retained owner or reason it is no longer needed. Validate the affected owner before merging a coherent batch. A repository-wide search is candidate discovery, not proof that every scenario was reviewed. Do not use deleted line or test counts as a completion target.

Earlier cleanup reports remain in Git history. They do not establish exhaustive semantic coverage of the current repository. See [Commands and validation](../operations/commands-and-validation.md) and [Acceptance boundaries](upstream-acceptance-boundaries.md).

## Project and Work qualification

The separate retained Project/Work qualification records actual native and local test cohorts. Its original complete workspace run has 2918 executed, 2916 passed, two native audio ICE timeout failures and 1154 skipped. The [original suite](https://github.com/acg-box/decodex/blob/491a1a73f9b6b57119cfb8f1db966bedd88c56f3/automations/upstream/retained-contracts.json#L3001-L3025) has a LEAK marker on a passing test. Its cause remains unknown. Keep that original failed output. The separate media follow-up records a fresh current-main full run with all 2918 passed and no LEAK, plus 40 media executions on each of current main and the pre-change baseline, all passed without retries. The source and feature comparison and macOS firewall events support an external admission cause for the ICE stalls. Lock state was recovered retrospectively. The already-allowed package-only baseline passed while locked; after unlock, the workspace binary received a prompt and allow verdict. No new controlled lock or firewall-denial comparison was run. These later passes do not explain the earlier LEAK or replace its receipt. Use the stable contract catalog for exact identities, qualification limits and overlapping counts; use the [native media procedure](../integrations/subscription-voice.md#diagnose-native-media-ice-timeouts) for another ICE timeout.

The later native Project and nested Work follow-up retains a separate initial full run with 2918 passed, three failures and one passed-test LEAK. Two failures were historical frame samples; the same test executable passed each sample five times in isolation. The other failure was an old native fixture missing `projectId`, now corrected to match the real response. The final full run passed 2921 tests with 1157 skipped and no LEAK. The first follow-up LEAK was in the native resume test and has no established cause. These later passes do not replace its receipt or prove a general scheduler defect. The index retains the original identities, the artifact digest, source comparisons and the ten isolated executions.

The later source-built lifecycle acceptance records another distinct result: its final full run passed 2924 tests with 1159 skipped and no LEAK. An earlier run passed all assertions but marked two tests as leaky; both unchanged tests passed in isolation. That clean result does not explain the earlier markers. The current source, native artifact, selectors and limits are under `retained_project_agent_work.live_acceptance` in the [stable contract catalog](../../automations/upstream/retained-contracts.json).

The control follow-up keeps its setup failures separate from product behavior. One native permission test first lacked its documented binary environment variable. It then exposed a stale fixture assumption: a per-thread automatic reviewer was expected to survive the persisted global Ask Me setting. That historical run set global Automatic Review and passed three native permission tests and one database hold test. Live UI and real-provider probes separately verified Pause/Resume and Full Access. The full workspace suite was not repeated for that test-only change. The current fixture uses conversation-owned permission settings and verifies that the separate Review Details preference does not change them; it retains the profile, policy, directory and request-count assertions.

The historical pre-cutover development follow-up adds two symptom regressions for independent-Agent conversation controls and input routing. Both failed before their fixes. Its complete UI package runs passed 1025 tests with 1031 skipped, but retained cleanup markers across three unchanged tests. Two isolated controls passed together and the third passed separately, without markers and with no unmatched selectors. The cause remains unknown. No assertions, deadlines or runner policy were weakened, and these package runs do not repeat the earlier full-workspace qualification. Exact identities and artifact limits are in `retained_project_agent_work.installed_acceptance`.
