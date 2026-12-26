## Working on Decodex

- Keep recurring contributor instructions in the nearest `AGENTS.md`. Maintain
  project documentation only in `openwiki/` through the OpenWiki lifecycle.
  Record each product decision and its rationale once on the page that owns it.
- Start with the [quickstart](openwiki/quickstart.md) when you need project context.
  For design decisions, consult the [product direction](openwiki/decisions/product-direction.md)
  and the relevant contract. Check shared features with a scenario outside
  software development.
- When revisiting a feature, reproduce the user scenario and check the earlier
  assumptions against current evidence. Preserve a repeatable check across
  rewrites. Update the owning page if the decision or its limits change.
  Link to a historical revision only when its evidence matters.

## Rust toolchain

- Use the `stable` Rust compiler channel for every active Rust workspace.
- Keep each active `rust-toolchain.toml` channel set to `"stable"`.
- Do not replace `stable` with a numbered, beta, or nightly compiler channel unless the
  user explicitly authorizes that change.
- Build and test commands must not override this policy with a numbered toolchain.

## GitHub labels

- Do not create or apply GitHub labels in this repository.

## Local macOS installation

When the user requests a local installation and restart, run `cargo make install`
at the requested revision. If Decodex reports active work, let it finish before retrying.

## UI copy

- Apply this order to all interface text, including actions, menu items, options,
  tooltips, placeholders, empty states, progress, errors, confirmations and
  accessibility labels.
  First make the meaning easy to understand, then remove ambiguity. Shorten
  the text only while both conditions still hold.
- Use the names people see in the interface. Name the affected item or scope
  when it could refer to more than one thing. Read the hint beside its heading
  and controls. Include only information they do not already provide.
- For feedback, say what happened. Give the next available action when one is
  needed. Distinguish a failed action from an unknown outcome, and a queued
  request from a completed one. Keep consequences such as permanent deletion,
  duplicate sends or quota use explicit when they affect the decision.
- Name the action on confirmation buttons. For optional settings, explain what
  leaving a value blank or restoring a default does when the result is unclear.
  Give visible labels and accessibility labels the same meaning.
- Use explicit labels for values and complete sentences for explanations.
- Put counts, status qualifiers, and keyboard shortcuts in parentheses when they
  qualify a label. Use separate rows for independent details when needed.
- Do not use centered dots as decorative text separators. Preserve user and
  upstream text, mathematical operators, and actual list markers.

## UI design language

- In component settings, use the header action for setup, enablement, status
  checks, or opening the component. Place status feedback directly below the
  header. Put update policies after component settings. Use the shared Installation row at the end
  of expanded details for maintenance. Show supported actions in this order:
  Update, Reinstall, Uninstall.
- Follow [Interface geometry and motion](openwiki/architecture/design-language.md)
  for desktop layout, spacing, type, color, and motion.
- Group related icon buttons in one NSH row. Use 20 by 24 point targets
  with no gap between them. Separate different tasks by 6 points. Standalone copy actions
  use 24-point square targets. Size each title-bar group to its contents.
  Title-bar buttons use 24-point square targets. Place Back and Forward edge
  to edge, 6 points from the sidebar toggle. The trailing controls use a
  4-point gap, including on each side of the divider.
  In the composer, compare the visible space between glyphs, text and the
  edge of the primary button in both the Live and Send states.
  Keep text controls wide enough for their labels and primary controls large enough
  for their artwork.
- Keep Copy response and Ask in side chat visible together in the reply footer
  when both actions are available. Use the shared hover and focus styles.
- Every activity island must use the shared sizing, allocation, transition, and
  material-surface components. Keep feature content separate from geometry.
- Change the shared contract and its focused checks when a new requirement
  needs another variant. Do not add a feature-specific island animation or size
  system.
- Use `motion::HOVER_DELAY` for hover previews. Use an NSH hint or an
  effect-owned timeout. Leaving the target cancels a pending preview.
  An explicit click takes effect immediately.

<!-- OPENWIKI:START -->

## OpenWiki

This repository has a generated `openwiki/` evidence index. It is optional just-in-time context, not required startup reading.

- Do not enumerate, preload, or search wikis at task start. Use retrieval when the user asks for it, when unfamiliar architecture or dependency behavior materially affects the task, or when source inspection leaves an important uncertainty. Stop once the question is grounded.
- When those conditions apply and OpenWiki retrieval tools are available, use `openwiki_search` for just-in-time context and `openwiki_read` for the relevant complete sections. If search returns `workspace_required`, ask which listed workspace to use and retry with its ID.
- Use `openwiki_list_workspaces` or `openwiki_list_wikis` when workspace membership itself needs to be discovered.
- If the retrieval tools are unavailable, read `openwiki/quickstart.md` and follow its links to the relevant pages.
- Treat source code and tests as authoritative. A brief's unknowns and review items are verification gaps, not automatic requirements.
- Prefer the narrowest quiet validation that proves the changed behavior. Preserve complete failure output.

Use the repository's documented maintenance process to refresh generated pages after source changes. Check its configuration and completed runs before relying on automatic updates. Do not hand-edit generated OpenWiki pages unless explicitly asked; prefer updating source code/docs and letting OpenWiki regenerate.

<!-- OPENWIKI:END -->

### Current Wiki scheduling status

The generated scheduling sentence above does not prove an active automation.
This repository currently has no checked-in OpenWiki Actions workflow or Wiki role
in `automations/portfolio.toml`. Use the OpenWiki page-job update lifecycle and
verify actual workflow registration before claiming scheduled refresh. See
[Wiki maintenance](openwiki/operations/wiki-maintenance.md).

## Codex upstream reference

- For Codex-backed behavior, inspect the relevant official `openai/codex` source,
  protocol schema, and tests before implementing a local replacement.
- Record the upstream commit and distinguish upstream main from capabilities in
  the installed Codex binary. Generate schemas from that binary to verify support.
- Check the development build version against the latest stable Codex release
  on each upstream review, even when the source cursor is current. A version
  gap can change the model catalog. Rebuild from reviewed source and compare
  native `model/list` efforts and tiers with the same account and provider.
  Keep gaps pending until verified. Never relabel a prepared binary.
- Reuse native conversation, usage, context, recovery, and agent capabilities when
  supported. Keep Decodex-specific presentation and coordination in this repository.
- When upstream changes [usage refresh](openwiki/operations/accounts-and-routing.md#usage-refresh)
  or [model discovery](openwiki/workflows/models-and-settings.md#model-catalog-and-startup),
  compare the official client triggers and intervals. Update the retained tests
  and owning page together. Keep inactive accounts on a slower schedule.
- Keep reference checkouts out of tracked application sources. Do not execute
  upstream setup scripts merely to read source or compare protocols.

## Rust channel policy

Use the unversioned `stable` channel for Rust builds and tests. Use the
unversioned `nightly` channel for Rust formatting. Do not select numbered
compiler versions or dated nightly versions in local tasks, CI, or container
builds. Rust container images must follow the stable release with a floating
distribution tag.
