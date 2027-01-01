---
type: Reference
title: "Radar And Publisher Contracts"
description: "Radar And Publisher Contracts"
tags: ["decodex", "architecture"]
openwiki_generated: true
sources:
  - id: openwiki-source-afbe0bf0241c9df872f71b0c
    resource: repo://apps/decodex-publisher/README.md
  - id: openwiki-source-8afa0db2c4f33cb5f9924d1c
    resource: repo://apps/decodex-publisher/src/social_contracts.rs
  - id: openwiki-source-281fbf8eca61c5e14e9af3fb
    resource: repo://apps/decodex-publisher/src/social_workflow.rs
  - id: openwiki-source-e631b7e718f7140e71df9fc2
    resource: repo://apps/radar/src/paths.rs
  - id: openwiki-source-f5d4f5acdb41fe7c4e985337
    resource: repo://automations/decodex/README.md
  - id: openwiki-source-14193a66abfb7d3230f476bf
    resource: repo://automations/portfolio.toml
  - id: openwiki-source-986e29707183495223eebed9
    resource: repo://site/astro.config.mjs
  - id: openwiki-source-cb47fe9c0d47072a7555387e
    resource: repo://site/package.json
  - id: openwiki-source-2e6fe030dac0fa4ae34a9b22
    resource: repo://site/README.md
generated: { by: "codex", at: "2026-10-31T17:07:05.970Z" }
verified:
  - by: openwiki/0.11.0
    at: 2027-01-01T11:11:53.677Z
---

> Current boundary rechecked: Radar and Publisher remain auxiliary CLIs in the Rust workspace. The retirement of built-in repository/PR orchestration does not remove these tools or grant them Chief product-state authority. Checked-in automation definitions are desired state, not proof that a host scheduler is running. See [Wiki maintenance](../operations/wiki-maintenance.md) for documentation freshness.

# Radar And Publisher Contracts

Radar and Publisher are separate auxiliary tools. They do not form a workflow
state machine.

## Radar Boundary

Radar owns optional repository-local research artifacts:

- `github_change_bundle/v1` and its exact-byte build receipt;
- `upstream_review_queue/v1` for deterministic GitHub discovery;
- `upstream_review/v1` and `upstream_impact/v1` as standalone analysis formats;
- `signal_entry/v1` and `release_delta/v1` for static content;
- the bounded private Radar cache and disposable ledger.

The portfolio retains only the daily upstream Maintainer. Content Manager and
Xurl Publisher schedules and prompts are retired. Radar has no native scheduled
role. The Maintainer may use its output for discovery and must verify official
sources independently.

Radar does not own a content handoff, candidate selection, review pair,
eligibility decision, activation marker, or Publisher path. Its metadata cannot
authorize an X post.

## Publisher Boundary

Publisher owns:

- `decodex/content-evidence/1` candidates;
- `social_publish_reservation/v1` daily and duplicate exclusion;
- `social_post/v1` publication or skip evidence;
- `social_outcome/v1` 24-hour and 7-day observations;
- xurl authorization, pricing, budget ledger, attempt journal, and exact
  external readback.

The standalone Publisher accepts one private candidate or no-op through
`social record-candidate` when a separate task authorizes that work. No content
schedule invokes this flow. Source URLs are direct evidence. A primary source is
required and has class `official_codex` or `landed_decodex`. A CodexRadar URL may
have class `radar_secondary`, but it cannot be the only evidence.

Publisher does not read Radar cache paths or digests. It does not require a
queue, review, impact, pair, or eligibility receipt. This separation lets the
agent use the best current official evidence without ceremony.

## External Effects

Only Publisher may invoke xurl. It enforces the fixed `@decodexspace` account,
one post per day, link-free text, the monthly cost cap, exact author/text/post
readback, and uncertain-create non-retry.

Publisher also owns `social refresh-pricing`, a deterministic preflight that
makes one bounded ordinary HTTPS GET to the exact official pricing Markdown. It
uses no OAuth or token and makes zero X API calls. Strict parser failure or rate
drift blocks paid work through the private pricing receipt boundary.

Retiring the schedules grants no publication authority. Any separately authorized
publication must use the retained Publisher boundary, which forbids a browser,
X MCP or a direct X API client. Radar never invokes X.

## Local Data

Radar state is under `.agent/automations/radar/cache`. Publisher state is under
`.agent/automations/decodex/cache/social`. Both roots are local, owner-only, and
excluded from public artifacts.

The X authorization contract, pricing receipt, budget ledger, and uncertain
attempt journal are preserved safety roots. Ordinary cleanup must not remove
them. No generated private state is uploaded to GitHub.

## Static Site

The public site may consume reviewed static signal or release files from Git. It
must not read live Radar cache, Publisher cache, xurl credentials, Codex task
state, or Decodex runtime state.

## Validation

```sh
cargo +stable test -p radar
cargo +stable test -p decodex-publisher
python3 automations/decodex/scripts/config/evaluate_automations.py --repo-only --json
```

Radar tests cover its standalone cache and artifact boundaries. Publisher tests
cover content evidence and the X external-effect boundary with a fake xurl
executable.
