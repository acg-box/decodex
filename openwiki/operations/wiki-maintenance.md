---
type: Reference
title: "Wiki and evidence maintenance"
description: "Current documentation ownership, dated archives, the OpenWiki lifecycle and scheduling boundaries."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-01T06:41:39.431Z
sources:
  - id: openwiki-source-8037e2358a2c4f9b2c722a11
    resource: repo://AGENTS.md
  - id: openwiki-source-f5d4f5acdb41fe7c4e985337
    resource: repo://automations/decodex/README.md
  - id: openwiki-source-14193a66abfb7d3230f476bf
    resource: repo://automations/portfolio.toml
generated: { by: "codex", at: "2027-01-01T06:41:39.431Z" }
---

# Wiki maintenance

`openwiki/` is the only maintained project documentation tree. Organize pages by reader task and system responsibility.

## Choose where a change belongs

| Question | Where to keep the answer |
| --- | --- |
| How should a contributor work in this part of the repository? | Put recurring instructions in the nearest `AGENTS.md`. Link to the decision when it affects the task. |
| What should Decodex do for the user, and why? | Keep the rationale and acceptance scenarios in the owning OpenWiki decision. Use [Product direction](../decisions/product-direction.md) for goals that span several features. Label future behavior explicitly. |
| What does this version do? | Check the implementation and its [tests](../testing/test-quality.md). Describe confirmed behavior and limits in the relevant contract or workflow. |
| How can someone find the answer? | Add a task link to the [quickstart](../quickstart.md). Keep the decision in one place. |

When revisiting a feature, recover the original user scenario and reproduce it against the current version. Check which assumptions still hold. A change to the intended behavior belongs in the decision. If the intent still holds and the implementation fails, keep the expected behavior and add a regression check. Preserve the check when the implementation changes.

## Generate and consolidate

Start an OpenWiki update, inspect current sources, and submit a focused topic plan. Reuse an existing page when it already owns the topic. Merge repeated explanations. Create a new page only when it has a distinct responsibility and useful navigation links.

Consume the assigned page jobs in order. Research and write the assigned page, reconcile its Claims through the tool, then submit it. Keep stable Claim identities when the proposition is unchanged. Correct or retract obsolete propositions rather than carrying them forward as apparent current requirements.

OpenWiki owns page indexes, source provenance, Claim sidecars and run metadata. Do not hand-edit those outputs. Finish the run and check relative links and source references before reporting completion. Generated verification metadata does not mean that every cited test or live workflow ran again.

## Retired material

Do not copy an old documentation tree into the wiki one file at a time. Extract useful current behavior into the relevant topic and verify it against source. Old plans, experiments and acceptance receipts remain in Git history. Link an exact historical revision only when its evidence is needed; do not retain a new archive copy merely to preserve file count.

Root README and policy files are concise entrypoints. Temporary task logs stay outside maintained documentation. A past completion report proves only the named revision and environment, not the current installed application.

## Scheduling

The repository portfolio runs the daily upstream Maintainer. Content Manager
and Xurl Publisher are retired. The developer updates the owning pages in
the current session after the source and tests settle. The personal Sunday
Codex task checks for omissions. Check for concurrent upstream work before
writing and verify scheduler registration separately. Do not add a wiki
workflow to the repository.

See [Quickstart](../quickstart.md), [Commands and validation](commands-and-validation.md) and [Upstream maintenance](codex-upstream-autopilot.md).
