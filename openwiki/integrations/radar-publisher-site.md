---
type: Reference
title: "Radar, Publisher, And Site Contracts"
description: "Radar, Publisher, And Site Contracts"
tags: ["decodex", "architecture"]
openwiki_generated: true
verified:
  - by: openwiki/0.11.0
    at: 2027-01-01T11:11:53.677Z
sources:
  - id: openwiki-source-afbe0bf0241c9df872f71b0c
    resource: repo://apps/decodex-publisher/README.md
  - id: openwiki-source-8afa0db2c4f33cb5f9924d1c
    resource: repo://apps/decodex-publisher/src/social_contracts.rs
  - id: openwiki-source-281fbf8eca61c5e14e9af3fb
    resource: repo://apps/decodex-publisher/src/social_workflow.rs
  - id: openwiki-source-ce6eb7685a73961a6bcbe513
    resource: repo://apps/radar/src/ledger/schema/setup.rs
  - id: openwiki-source-e631b7e718f7140e71df9fc2
    resource: repo://apps/radar/src/paths.rs
  - id: openwiki-source-f5d4f5acdb41fe7c4e985337
    resource: repo://automations/decodex/README.md
  - id: openwiki-source-14193a66abfb7d3230f476bf
    resource: repo://automations/portfolio.toml
  - id: openwiki-source-c8b1a2a9f2113ec43d4066da
    resource: repo://Makefile.toml
  - id: openwiki-source-016127f3ab4fb65e6830b0bf
    resource: repo://scripts/audit_node_lock.py
  - id: openwiki-source-9fc3e2b8c3b9a8bbafd984f3
    resource: repo://site/.nvmrc
  - id: openwiki-source-986e29707183495223eebed9
    resource: repo://site/astro.config.mjs
  - id: openwiki-source-dc27aae0de6ec48a0bfa0253
    resource: repo://site/package-lock.json
  - id: openwiki-source-cb47fe9c0d47072a7555387e
    resource: repo://site/package.json
  - id: openwiki-source-2e6fe030dac0fa4ae34a9b22
    resource: repo://site/README.md
generated: { by: "codex", at: "2027-01-01T11:11:53.677Z" }
---

> Current boundary rechecked: Radar and Publisher remain auxiliary CLIs in the Rust workspace. The retirement of built-in repository/PR orchestration does not remove these tools or grant them Chief product-state authority. Checked-in automation definitions are desired state, not proof that a host scheduler is running. See [Wiki maintenance](../operations/wiki-maintenance.md) for documentation freshness.

# Radar, Publisher, And Site Contracts

This page covers auxiliary evidence and public surfaces that surround the Decodex
runtime. For the compact automation contract, read [Radar Publisher
contracts](radar-publisher-contracts.md). For the product boundary, read [Runtime
architecture](../architecture/runtime-architecture.md).

## Radar scope

Radar is an optional auxiliary tool for GitHub and Codex evidence. It owns change
bundles, review queues, upstream impact artifacts, signal entries, release deltas,
bounded local retention, validation, and bundle generation. Radar has no native
schedule and is not workflow state for the retained upstream Maintainer.

Radar artifacts live under `.agent/automations/radar/cache` when generated locally. Checked-in source for Radar behavior lives in `apps/radar/`, `automations/radar/`, and related tests.

## Upstream review and impact

Upstream review artifacts capture release or prerelease checkpoints, review notes,
and evidence. Upstream impact artifacts classify possible Decodex and editorial
relevance. They are advisory inputs only.

Required behavior:

- every artifact has stable identity and source references
- stale actions are rejected
- AI review output is evidence, not mutation authority
- an owning agent independently verifies official sources before code or content work
- direct mutation or publication from Radar output is not allowed

## GitHub change bundles

GitHub change bundles summarize PR or release source material for downstream review. They should preserve PR-first fields, commit/file summaries, analysis boundaries, and source URLs. They should not become a substitute for the target repo's own tests or review.

Radar bundle tests intentionally treat upstream documentation-path and `README.md` references as external source material. That classification does not reintroduce a Decodex repo-local legacy documentation tree.

## Signal entries and homepage inclusion

Signal entries are curated summaries of meaningful upstream changes. A signal needs identity, source references, try path, effect, claim boundary, and publication suitability. Homepage inclusion requires a clear user-facing capability or operational value, not just internal churn.

Generated analysis drafts are not final signals until curated and validated.

## Release deltas

Release deltas compare release objects and summarize material changes. They preserve
release identity, compare targets, reused signals, and explicit evidence. They can
help discovery, but the caller must verify the official sources independently.

## Radar ledger and retention

The Radar ledger is bounded, disposable, owner-only working state for current artifact
links, review status, commit observations, and source-cache trace. It has no remote
retention or recovery role. Raw generated artifacts and the ledger stay outside source.
Curated public content can enter Git only through a separate reviewed source change.
Radar prunes local collections and ledger rows oldest-first and fails closed instead of
resetting an oversized ledger. Retention covers every current Radar writer
collection and removes abandoned internal temporary files while the cache-wide lock
is held.

Ledger persistence takes exclusive access to the SQLite connection while it copies
the serialized database image. It then closes the connection and uses the existing
cache lock and file-identity check to publish the image atomically.

## Publisher scope

`decodex-publisher` owns content evidence recording, publication reservation, xurl
effects, exact readback, outcome observation, and social validation. Publisher
artifacts live under `.agent/automations/decodex/cache/social` when generated
locally.

Content Manager and Xurl Publisher schedules and prompts are retired. The
standalone Publisher and its schemas remain available for separately authorized
work. A caller must research official Codex and landed Decodex sources directly.
CodexRadar can supply secondary evidence. Publisher does not research or choose
topics; it enforces the deterministic write boundary.

## Social publishing contract

One `decodex/content-evidence/1` document records a publish or no-op decision.
Publisher derives its immutable content identity and allows at most one unresolved
candidate. The `publish-next` and `observe-due` commands hide reservation, ledger,
journal, recovery, and readback steps from an authorized caller. Published posts
must contain no URL, unsupported claim, private detail, local path, credential, or
hidden reasoning.

## Static site contract

The static source under `site/` is retained. Website operation and daily content publication are retired from current maintenance scope. Source presence does not establish a live deployment. Route budget, homepage obligations, static boundary and asset boundary remain site-owned contracts for separately authorized changes. The build does not need a live Decodex service.

Use `site/src/`, `site/package.json`, and site tests/build output as authority for current behavior. Keep product claims consistent with runtime capability and OpenWiki summaries.

Use the managed Node version in `site/.nvmrc` and the npm version in
`site/package.json`. The site selects Astro 7.5 and TypeScript 6.
The selected official Astro checker supports TypeScript 5 or 6. Do not bypass its
peer contract to select TypeScript 7. The manifest and lockfile define the current
graph. Historical dependency execution is retained in the `workspace_dependencies`
receipt in the [evidence index](../../automations/upstream/retained-evidence.json).
The current Codex runtime qualification has a narrower scope.

SVGO 4.1.0 requests `css-select` 6. The site overrides it with 7.0 to use
`domutils` 4 and clear the advisories for version 3. When you update SVGO,
try removing this override and regenerate the lockfile. Remove it if the
audit stays clean and SVGO still applies a rule such as `g > path.mark`
only to matching paths.

Run `cargo make audit-node`, `cargo make build-node` and `cargo make typecheck`
from the repository root. The type check runs `astro check` in `site/`. Acquisition disables
install scripts. The audit checks registry identities, integrity, the reviewed
native-package set, installed script metadata, signatures and available
attestations. A dependency update must preserve these checks.
