# Decodex

- For shared features, check a scenario outside software development.
  Reproduce the original task, test prior assumptions and preserve a
  repeatable check across rewrites. Link history only for relevant evidence.
- Use unversioned stable Rust for every workspace, build and test. Use
  unversioned nightly for formatting. Do not pin toolchain dates or versions.
  Keep container tags on floating stable. Require approval to change channels.
- Do not create or apply GitHub labels.
- For a requested Mac install and restart, run `cargo make install` at the
  requested revision. Let active work finish before retrying.
- For all interface text, prioritize clarity, precision and brevity in that
  order. Use the shared activity, motion and geometry contracts and focused
  checks. Keep feature content separate from sizing and transitions.

## Project knowledge

- Use the [quickstart](openwiki/quickstart.md) to find the page for your task.
- Before a design decision, consult [product direction](openwiki/decisions/product-direction.md)
  and the relevant contract. Use [wiki maintenance](openwiki/operations/wiki-maintenance.md)
  to place the decision once in the only project documentation tree.
- Before editing UI, follow [interface geometry and copy](openwiki/architecture/design-language.md).
- For Codex behavior, review [upstream maintenance](openwiki/operations/codex-upstream-autopilot.md)
  before replacing native features. Compare official source, schema and tests
  with the installed binary. Check packages even when source is unchanged.
  On version or catalog changes, compare efforts and tiers on the same account
  and provider. Preserve signature and version. Keep unverified gaps pending.
  Keep reference checkouts separate. Do not run setup scripts to read them.
- Keep recurring rules here. Record settled decisions and their reasons in the
  relevant OpenWiki page when they change. Distinguish plans from verified behavior.
- After the code and tests settle, use `$openwiki` in this session to update
  affected pages before delivery. Verify the cited source and tests. Skip
  unchanged content. Report incomplete updates.
- Sunday maintenance uses Codex to check for omissions. Keep wiki work out
  of GitHub Actions and PR checks.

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
