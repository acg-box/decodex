---
type: "Reference"
title: "Assistant delegation, memory and context lifecycle"
description: "Personal Assistant ownership, context renewal, approved Grok contributions, Memory boundaries and independent Agent duties."
tags: [assistant, agents, lifecycle, scheduling]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-02T09:46:59.246Z
sources:
  - id: openwiki-source-586227b5591e5f24cdfe6427
    resource: repo://apps/decodex-cli/src/agent.rs
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-87579f563b92dea38decb6e8
    resource: repo://apps/decodex-client/src/client/delivery.rs
  - id: openwiki-source-fdb0ddd0aaeff315cc6ff391
    resource: repo://apps/decodex-client/src/composer.rs
  - id: openwiki-source-85bda217d74cf8d41aad24cc
    resource: repo://apps/decodex-client/src/composer/options.rs
  - id: openwiki-source-11409cae9c696b7231e2d37e
    resource: repo://apps/decodex-client/src/composer/options/speed.rs
  - id: openwiki-source-712aec84cbf36be653d4f0ee
    resource: repo://apps/decodex-client/src/composer/suggestions.rs
  - id: openwiki-source-37558e60946cba6ea26fab51
    resource: repo://apps/decodex-client/src/composer/voice/live.rs
  - id: openwiki-source-089416ff3a3d14ee079fa032
    resource: repo://apps/decodex-client/src/drafts.rs
  - id: openwiki-source-a303e583deb226f4fb761e85
    resource: repo://apps/decodex-client/src/islands/progress.rs
  - id: openwiki-source-6cd357ac4689faa2d8166501
    resource: repo://apps/decodex-client/src/islands/status.rs
  - id: openwiki-source-350ef4e07d325550f8ed30ac
    resource: repo://apps/decodex-client/src/islands/work.rs
  - id: openwiki-source-11b45efed81072ca9b970974
    resource: repo://apps/decodex-client/src/menu.rs
  - id: openwiki-source-a36a5dec1722b98088801a8a
    resource: repo://apps/decodex-client/src/requests/forms.rs
  - id: openwiki-source-e3755e6113e0bf0d940de34a
    resource: repo://apps/decodex-client/src/requests/tests.rs
  - id: openwiki-source-4929b55ea96ecb704f760727
    resource: repo://apps/decodex-client/src/service.rs
  - id: openwiki-source-db677a1a49d79aa582cd4f1f
    resource: repo://apps/decodex-client/src/settings/agents.rs
  - id: openwiki-source-85be06543fe6608d138fce3b
    resource: repo://apps/decodex-client/src/settings/components.rs
  - id: openwiki-source-f1814041f71d2891eea4256e
    resource: repo://apps/decodex-client/src/settings/memory.rs
  - id: openwiki-source-ca3614b6b603cc3c5850241e
    resource: repo://apps/decodex-client/src/sidebar.rs
  - id: openwiki-source-8e23de0b196b0ddabd529832
    resource: repo://apps/decodex-client/src/sidebar/catalog.rs
  - id: openwiki-source-adbdf2b821428f511bc84beb
    resource: repo://apps/decodex-client/src/timeline/pages.rs
  - id: openwiki-source-784acef896096825c555f092
    resource: repo://apps/decodex-client/src/timeline/process.rs
  - id: openwiki-source-6cff318b5b56d90e89d4c014
    resource: repo://apps/decodex-client/src/timeline/rich_text.rs
  - id: openwiki-source-471604eaa6ea219a765af16a
    resource: repo://apps/decodex-client/src/work.rs
  - id: openwiki-source-a0589b1498c70bafd35af885
    resource: repo://apps/decodex-client/src/work/automations.rs
  - id: openwiki-source-5c6a67850ae4e9439aabbf3f
    resource: repo://apps/decodex-client/src/work/overview.rs
  - id: openwiki-source-86484951f673922b6bf72d8a
    resource: repo://apps/decodex-client/src/work/overview/inspector.rs
  - id: openwiki-source-2707db6496b2eb13039d5a41
    resource: repo://apps/decodex-client/src/work/overview/plans.rs
  - id: openwiki-source-3da233401a69fd828c4fb012
    resource: repo://apps/decodex-components/src/install.rs
  - id: openwiki-source-dd3d9c6f06aeda0d6934e766
    resource: repo://apps/decodex-components/src/ragflow_service.rs
  - id: openwiki-source-1d1c01727a830482c7c92664
    resource: repo://apps/decodex-components/src/ragflow.rs
  - id: openwiki-source-f02ae41e2bd15dda85dc86b9
    resource: repo://codex-runtime.lock.json
  - id: openwiki-source-b8c1aefafe6382d8e45f3462
    resource: repo://packages/decodex-core/src/agent_schedule.rs
  - id: openwiki-source-47730245223cca23a023f914
    resource: repo://packages/decodex-core/src/assistant.rs
  - id: openwiki-source-fd88af758be46f03903305e7
    resource: repo://packages/decodex-core/src/work.rs
  - id: openwiki-source-fb0a0503d1cd11148495c687
    resource: repo://packages/decodex-database/src/agent_schedule.rs
  - id: openwiki-source-89883683dc85b2c02d8fcd61
    resource: repo://packages/decodex-database/src/agent_task_references.rs
  - id: openwiki-source-9719f8a03697b4871fbfb430
    resource: repo://packages/decodex-database/src/agent.rs
  - id: openwiki-source-292c8546dcac70b1b1eff377
    resource: repo://packages/decodex-database/src/agent/collaboration.rs
  - id: openwiki-source-e0054fea7393cfe9b537ab46
    resource: repo://packages/decodex-database/src/agent/deletion.rs
  - id: openwiki-source-913da6eaaf3023b8ee0d3087
    resource: repo://packages/decodex-database/src/agent/registration.rs
  - id: openwiki-source-f481660441a21bcc4441f1b8
    resource: repo://packages/decodex-database/src/assistant.rs
  - id: openwiki-source-8721b11e1af58d2b68b0e241
    resource: repo://packages/decodex-database/src/assistant/chats.rs
  - id: openwiki-source-f37f1f5b1154395028d14a6b
    resource: repo://packages/decodex-database/src/assistant/grok.rs
  - id: openwiki-source-2572b7743a613d532da3df75
    resource: repo://packages/decodex-database/src/assistant/review.rs
  - id: openwiki-source-7c7ca9ba7133154023b8a85c
    resource: repo://packages/decodex-database/src/assistant/speed.rs
  - id: openwiki-source-d57953481a253821d688f5d6
    resource: repo://packages/decodex-database/src/assistant/tests/reviews.rs
  - id: openwiki-source-e72e44330768767bc5464654
    resource: repo://packages/decodex-database/src/development_reset.rs
  - id: openwiki-source-e7cc7e8326678c0e9b9ef86e
    resource: repo://packages/decodex-database/src/works/delivery.rs
  - id: openwiki-source-061a00e3fbb260b9270b31b9
    resource: repo://packages/decodex-database/src/works/overview.rs
  - id: openwiki-source-f2176c75bacf099dc4be3702
    resource: repo://packages/decodex-database/src/works/plans.rs
  - id: openwiki-source-f972ffa27e4fac2eb6855b7b
    resource: repo://packages/decodex-database/src/works/tests/plans.rs
  - id: openwiki-source-2bf3ae5406cb0c51c99a0184
    resource: repo://packages/decodex-database/src/works/tests/wakes.rs
  - id: openwiki-source-5b5c12f5e49444c412e574f8
    resource: repo://packages/decodex-protocol/src/agent_timeline.rs
  - id: openwiki-source-bcf19d10fe9512b006a1ba7a
    resource: repo://packages/decodex-protocol/src/lib.rs
  - id: openwiki-source-52537b1b292fd9b133e00fd3
    resource: repo://packages/decodex-runtime/examples/clear_development_data.rs
  - id: openwiki-source-92db82d67ba8a2a572a6ca0d
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_archive_tests.rs
  - id: openwiki-source-41458111dc7e65779720c6e8
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_assistant_speed_tests.rs
  - id: openwiki-source-ee0868332494b40c48ce44a0
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_context_tests.rs
  - id: openwiki-source-8701af752db30c90dfcbe5ba
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_memory_tests.rs
  - id: openwiki-source-c287970e1175d9246e0e1394
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_project_sync_tests.rs
  - id: openwiki-source-a0ce3a835c15c1381f204d11
    resource: repo://packages/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-bb5257de7915f0d5811a3668
    resource: repo://packages/decodex-runtime/src/agent_host.rs
  - id: openwiki-source-7630716de9053aae8a2a29b7
    resource: repo://packages/decodex-runtime/src/agent_initial_settings.rs
  - id: openwiki-source-9b243acd594248d973573b79
    resource: repo://packages/decodex-runtime/src/agent_memory.rs
  - id: openwiki-source-ac587ed64dfd652fc85ba99b
    resource: repo://packages/decodex-runtime/src/agent_message_history/excerpts.rs
  - id: openwiki-source-0f4b64412a1cef5d7d8be3ce
    resource: repo://packages/decodex-runtime/src/agent_message_history/tests.rs
  - id: openwiki-source-9c1e71cd960343076d3103eb
    resource: repo://packages/decodex-runtime/src/agent_visibility.rs
  - id: openwiki-source-b6c7e1ff59c73b0e854405e3
    resource: repo://packages/decodex-runtime/src/agent.rs
  - id: openwiki-source-907d15be833b4734e666df7b
    resource: repo://packages/decodex-runtime/src/agent/archive.rs
  - id: openwiki-source-5771d43a1aea08f405c63e82
    resource: repo://packages/decodex-runtime/src/agent/assistant_instructions.md
  - id: openwiki-source-1980c27cade944e9e6241eea
    resource: repo://packages/decodex-runtime/src/agent/assistant.rs
  - id: openwiki-source-9914ca92db29d3a3469cc26c
    resource: repo://packages/decodex-runtime/src/agent/coordination_direct.md
  - id: openwiki-source-fad2faa031acc44fe405f208
    resource: repo://packages/decodex-runtime/src/agent/coordination_review.md
  - id: openwiki-source-29f4cda1fb00d446787d29b4
    resource: repo://packages/decodex-runtime/src/agent/grok.rs
  - id: openwiki-source-bdfe890816e2b13b8abd9ba5
    resource: repo://packages/decodex-runtime/src/agent/grok/acp.rs
  - id: openwiki-source-f9314012799bb1b041f5f117
    resource: repo://packages/decodex-runtime/src/agent/grok/cli.rs
  - id: openwiki-source-5f3c0811ba2fb55244338a59
    resource: repo://packages/decodex-runtime/src/agent/grok/evidence.rs
  - id: openwiki-source-a79e93538806e47a13a8223a
    resource: repo://packages/decodex-runtime/src/agent/grok/tests.rs
  - id: openwiki-source-29132fd75f96fb3ecc108fbf
    resource: repo://packages/decodex-runtime/src/agent/instructions.md
  - id: openwiki-source-1c3e78f5cdba8ad344e3d4da
    resource: repo://packages/decodex-runtime/src/agent/managed_tools.rs
  - id: openwiki-source-63ff4388fc5243c0dc54561c
    resource: repo://packages/decodex-runtime/src/agent/native_settings.rs
  - id: openwiki-source-1cf8258ae86c5ba5d40650d5
    resource: repo://packages/decodex-runtime/src/agent/task_history.rs
  - id: openwiki-source-7852069507c4eade9b0cfc0b
    resource: repo://packages/decodex-runtime/src/agent/task_history/scoped.rs
  - id: openwiki-source-2f40077fa28c185c2b3fb95b
    resource: repo://packages/decodex-runtime/src/agent/tests.rs
  - id: openwiki-source-52d8cc3740f0b36bcbeb8b2d
    resource: repo://packages/decodex-runtime/src/agent/tests/archive.rs
  - id: openwiki-source-27d68226c8a805dd08e87d34
    resource: repo://packages/decodex-runtime/src/agent/tests/native_agent_wake.rs
  - id: openwiki-source-2a9efc00b165e6981859454e
    resource: repo://packages/decodex-runtime/src/agent/tests/native_grok.rs
  - id: openwiki-source-4799b71825caba61d29d623c
    resource: repo://packages/decodex-runtime/src/agent/tests/native_settings.rs
  - id: openwiki-source-b9ac4c4832661a9ff874d9a7
    resource: repo://packages/decodex-runtime/src/agent/tests/task_history.rs
  - id: openwiki-source-28e68552fc66a6be42fce693
    resource: repo://packages/decodex-runtime/src/agent/turn_execution.rs
  - id: openwiki-source-f3a862f75e057947c429664e
    resource: repo://packages/decodex-runtime/src/agent/work.rs
  - id: openwiki-source-6d1405e4aa66929754eae1b1
    resource: repo://packages/decodex-runtime/src/agent/workspace.rs
  - id: openwiki-source-0b3b2cc522405a962522ba64
    resource: repo://packages/decodex-runtime/src/application_workspace.rs
  - id: openwiki-source-af59331de188e4c4b526e374
    resource: repo://packages/decodex-runtime/src/ragflow.rs
  - id: openwiki-source-e201f60894c32a914dac99ee
    resource: repo://scripts/vnext/run_native_regression.py
generated: { by: "codex", at: "2027-01-02T09:46:59.246Z" }
---

# Assistant delegation, memory and context lifecycle

## Status and purpose

The desktop opens the personal Assistant when it has no other destination or draft. Select **Assistant** in the sidebar to return to it. An ordinary chat can start independently. The Assistant accepts continuing instructions, coordinates Work, manages teams and can use RAGFlow Memory. Native context renewal keeps the same conversation visible. Independent chats and project Agents keep their own histories and Work.

Codex executes native threads, turns, tools and approvals. Decodex stores Agent identity, relationships, Work and delivery records. First use atomically creates or returns the personal Assistant. Concurrent clients resolve the same Agent. The service and desktop use the shared local Decodex protocol and SQLite.

```mermaid
flowchart LR
    U[User] --> A[Personal Assistant identity]
    A --> W[Work and scoped Collaboration]
    W --> T[Independent team Agents]
    U --> O[Independent chats and project Agents]
    A --> C[Personal conversations]
    C --> N[One current Codex thread per conversation]
    N --> H[Earlier contexts of that conversation]
    A -. approved contribution .-> G[Grok Build via ACP]
    A -. optional .-> R[RAGFlow knowledge and Memory]
    S[Existing service and SQLite Inbox] --> A
    S --> W
```

## Start with the Assistant and continue in place

Keep one **Assistant** destination. A personal conversation can continue for as many turns as necessary. Its title, new replies and context renewal must not add a row to **Chats** or **Pinned**. This gives the user one predictable place to return to. Use native Codex resume and compaction. Keep the existing renewal boundary when the mandate or Memory configuration must change.

When the user visits a project or **Automations**, preserve the personal conversation, its draft and reading position. On return, prefer the personal conversation the user last viewed in this window. A background reply must not change that choice. Use **Search and commands** to find other retained personal conversations. Opening one changes the personal conversation in view. Keep its transcript and draft separate.

At startup, use the first connected snapshot. Preserve explicit navigation, a restored draft and input in progress. Otherwise use the most recently used active personal conversation. If none remains, prepare an empty draft. Do not unarchive a conversation or send a message. Archiving the current personal conversation leaves the Assistant available.

The identity owns the mandate, teams, speed grant and optional Memory configuration. Each chat owns its transcript, draft, approvals and native context history. Check the delivered user decision in the requesting chat before changing an ongoing instruction. An earlier answer cannot authorize another operation.

The Assistant coordinates a person's requests across projects. A project groups shared decisions, progress and results. A conversation keeps the original exchanges for one outcome. Use the existing native project and thread identities. Resume the relevant conversation and prefer native compaction. Keep an explicit context boundary for a changed mandate or memory configuration. A project needs no permanent lead.

Find prior decisions in original messages on demand. This keeps corrections and results attributable and avoids a second summary store. For a direct request in a project, allow a read of the relevant visible exchanges from that project only. Never infer project membership from a folder, similar title or topic. If several projects fit, ask once before acting. Check for a later correction before using an earlier result. Preserve the source link.

Use the existing change checks for explicit ongoing follow-up. Limit a check to the selected conversations. Send no model input for an unchanged check. Report the decision, blocker or result once with its project. A change check cannot answer approvals. Only an explicit correction duty can request a revision, and only from the chat that returned the draft.

To verify, run two projects with similar invitations and different start times. Restart, resume and correct one time. Read back the matching invitation and speech. The other project must retain its time. Verify a quiet check and a subsequent change without giving a background turn access to unrelated chats.

## Keep the conversation available during work

**Design decision.** A person can give the Assistant several outcomes, change one of them and ask an unrelated question in the same conversation. They need no task setup, reference picker or switch to a project. The user decides the outcome and limits. The Assistant decides how to do the work. Keep **New chat** for deliberate separation. Keep **Automations** for continuing duties.

Use the smallest execution scope that can deliver the result.

1. Answer a quick question here. If it changes an earlier request, apply the correction to that request only. Ask once if two targets fit.
2. For independent work that would occupy the conversation, let Codex run bounded tasks with separate context. Give each helper only the information it needs. Leave the Assistant available after dispatch. Use native messages, follow-up and completion wakes. Keep the selected model, effort, limits and permissions. Respect explicit restrictions on delegation.
3. Continue an existing outcome in its original conversation. Check the current project and revision. Return from dispatch as soon as the service records the instruction. Associate the result with the receiving thread, turn and the requesting Assistant conversation. Use the existing durable Inbox to return it. A scheduled read has no authority to continue a chat.
4. Check each result against the latest request. Arrange repairs within the delegated scope. Report verified results, material changes, blockers and necessary decisions in the requesting conversation. Keep unrelated work running. A queue receipt is evidence of dispatch only. A pending approval stays with its native owner.

Use one foreground composer. Keep background activity separate from the current turn's Stop action. A new question must not cancel an outstanding task or wait for its completion. Use the existing activity and reply surfaces. Do not add a mode selector, task dashboard, periodic model check or second message queue for this workflow.

The signed Codex package tested for this decision was `0.181.0-alpha.34` at [ca3330c](https://github.com/openai/codex/commit/ca3330cf1adbff537f9e28969c3708981d73b88f). The [upstream main reference](https://github.com/openai/codex/commit/cfbdbdcc4a6308425c91e70d30fca332f1bdd530) is separate from the installed release. The package accepts `multiAgentMode` but does not use it to select the policy. For an eligible personal conversation, use the [native V2 instruction setting](../../packages/decodex-runtime/src/agent/native_settings.rs) on start, renewal and cold resume. Keep explicit settings. Codex decides when to start a helper and owns its messages and completion wake. The policy cannot guarantee a split on every request. Do not raise the user's reasoning level to force one.

Keep the count and progress of native helpers above the editor while the user continues to chat. Defer suggestions while a task in this chat is active. The service can deliver work while the window is closed. It cannot run while the service is stopped.

A correction during a direct reply can use native steering. Give a new question its own turn when a background result arrives. The direct reply can finish during submission. If the service detects this before sending, or Codex confirms that it did not accept the input because the turn changed, queue the message once in the same Assistant conversation. Keep the original submission key, attachments and references. Do not retry an uncertain send or redirect the message to a replacement conversation.

To accept this behavior, ask for a visit guide and an independent research note. While both run, ask a short unrelated question. Check that its answer arrives before the longer result. Change only the guide's meeting point. Check that the final guide uses the correction and the research note is unchanged. Check that the Assistant returns both outcomes without another prompt. Repeat with a follow-up to an existing project chat. Check the source, duplicate delivery, interrupted work and the scope of approvals.

## Ask Grok for a contribution

On macOS, open **Assistant**. Ask for an independent review of a public plan,
a web search or a search of public X posts. For example, ask “Use Grok to find
the Smithsonian's November 2025 reopening announcement on X. Give me the
original link.” Check the text, selected overrides and cost notice. Choose **Send to Grok** or
**Cancel**. You can keep talking to the Assistant while Grok works.
Open the [activity indicator](../architecture/conversation-presentation.md#progressive-disclosure) to check a pending request.

An explicit request for Grok takes priority over general delegation. The
Assistant role directs the model to call `ask_grok` in the requesting chat,
including for independent tasks and follow-ups. If the tool is unavailable
or the user declines, report the blocker. A shell command or a Codex
Subagent cannot substitute for the approved ACP request. These instructions
guide tool selection. Confirm the actual provider receipt during acceptance.

Codex App Server keeps the chat. Only the personal Assistant can call
`ask_grok` from a direct user turn. The existing MCP form requires a new
decision for each prompt, including a follow-up, even with full access.
Decodex sends the approved text with fixed instructions for the requested
task. It does not attach the transcript, project files or Memory. The signed
Grok Build CLI runs in a private directory. ACP grants no client file or
terminal access.

Check **Settings → Accounts** for sign-in and weekly usage. See
[model settings](../workflows/models-and-settings.md) for new requests.
Before each prompt, the service checks for a valid Ultra subscription with
weekly usage left. If the CLI fails to return a report, repeat the read once.
Stop if the check fails or the plan has no weekly usage left. Do not retry
the prompt or switch to an API key. This check cannot reserve quota or cap
charges. Review the
[usage and billing settings](https://docs.grok.com/build/agents-window/help/models-and-usage/usage-limits)
before approval.

The Agent Inbox records approval for the exact message, query, Codex thread
and turn before Grok checks the account. You can ask a new question at
once. If that answer finishes first, the approved request stays active.
The service records the Grok account, model settings and ACP session before
it sends the prompt. A queue receipt only confirms approval. The result
returns to the same chat. New input has priority. Context renewal waits
for delivery.

- A review uses the supplied task without search tools.
- Use the native `web_search` or `x_search` operation for the approved
  scope. Exclude page retrieval and external connectors. Web results can
  be excerpts. Do not claim a full page was read.
- Treat the last answer after the search as untrusted evidence. Keep its
  text when it contains links. Number only links from completed native
  searches. Discard destinations that appear only in the generated answer.
  Report missing sources.
- A new request starts a separate session. To revise a result, ask to
  continue the same Grok conversation. The Assistant passes the latest
  delivered request ID for that session in this chat. The service verifies
  the account, thread, session and prompt history before it sends the
  approved change. The original model settings stay in effect.
- If the app stops before it records an ACP session, report that the task
  was not sent. If the app recorded a session, use ACP `session/load` to
  check the result. Never resubmit a prompt to repair a missing result.
  Report unverifiable results. Archive retires pending delivery. A late
  result cannot reopen the chat.

To verify, run the [native consent and delivery tests](../../packages/decodex-runtime/src/agent/tests/native_grok.rs)
with `DECODEX_NATIVE_BINARY` set to the signed Codex executable. The consent
test declines in both permission modes. Live delivery and [ACP tests](../../packages/decodex-runtime/src/agent/grok/tests.rs)
use the signed-in Grok account and can consume quota. Run these ignored tests
only for an authorized live check.

## Follow a request through delivery

Keep the user in one conversation. If two venues need the
same opening time, ask once. Apply the answer only to the authorized drafts.
Check each returned invitation against its own brief. If one lacks the meeting
point, send that gap back to its author. Return the corrected invitations with
their sources. Leave the other venue's notes private.

Use the smallest existing execution unit. Codex owns a native helper, its
follow-up and its completion wake. A native Goal belongs to one thread. Keep
formal Work assessment and LayerFS file versions for requests that need them.
An ordinary chat needs no Work creation, review dialog or extra task list.

For an existing project chat, use the following contract.

1. Resolve each decision against the current project, conversation and latest
   user input. Read the related drafts before acting. Give each recipient only
   its part of the decision. Use the existing command receipt for each send.
   Report any part that could not proceed. Keep native questions and approvals
   in the owning chat. The service can attach a short exact excerpt of the
   current user's decision. It rejects a changed quotation. The receiving
   chat gets native application context and the parent turn ID. It can tell
   the quoted decision from the Assistant's instructions. Neither grants
   permission to run a tool.
2. When the user delegates an outcome, bind its acceptance criteria to the
   original instruction. Use the durable Inbox to return the exact public
   answer to the requesting conversation. Do not copy the project history.
   A status request or a reference grants no repair authority.
3. The service checks attribution and freshness. The Assistant checks whether
   the evidence meets the criteria. An answer can be authentic and still be
   wrong. Keep the assessment with the original receipt. A correction can
   request only the remaining work in that same chat. Recheck the binding
   and current state before dispatch. A result cannot extend the delegation.
4. Stop on a changed scope, cancellation, missing evidence, a need for user
   action, repeated failure or the repair limit. Do not retry an uncertain
   operation. A newer instruction takes priority over an obsolete result.
   Report what is still missing. Do not ask the user to accept a routine draft.

The service accepts one verdict per receipt. A correction goes to the source
chat with the same criteria. Allow at most two corrections. Stop earlier
when the answer repeats. A new user message can amend or cancel a pending
check. Check the binding again before dispatch so that an obsolete
correction cannot replace the latest decision.

Give new user input priority. Group replies for the same request when they
arrive close together. Wait at most 2.5 seconds for an active sibling before
reviewing the available evidence. Do not combine duties from different
requests. While the receiving chats run, the collapsed steps show their
count on the originating turn. Expand the steps to see the active chat names where
available. The label returns to the step count when they finish. Keep
public drafts separate from internal notes when the user needs both.

An ongoing request to report changes stays read-only. For an explicit duty to
correct future results, bind the criteria to the selected conversations and
their projects. Use the existing change check. Review only new, eligible
answers. Do not turn a correction into another independent trigger. Cancel
future action when the user withdraws the duty. A quiet check costs no model
turn. The Assistant remains available for other questions.

Keep a one-time observation with its source. For example, compare an earlier
forecast with the actual attendance, record which assumption failed and test
the new method on the next comparable event. Reuse the original judgment,
outcome and limits as evidence. Save a continuing rule only at the user's
request. Use the existing mandate for that rule. Check its scope each time.
Retain a way to correct or withdraw it. A lesson cannot grant access or
authorize an action. A direct read can include review notes for the matching
source turns. Do not inject a review into unrelated chats or other duties.

Verify this contract with two independent projects, a shared decision, an
incomplete first draft and an unrelated question during execution. Restart
the service during a continuing duty. Check a quiet interval, a later change,
cancellation and the next comparable case. Check that neither a duplicate
receipt nor a late reply repeats work.

## Owners

| Owner | Responsibility |
| --- | --- |
| User | Delegate outcomes and duties, set limits, select Memory and chat import, and answer decisions that require the user. |
| Assistant | Perform simple work, select collaborators, arrange contributions, assess Results and report material outcomes or blockers. |
| Work owner | Retain one accountable owner, current requirements, Materials and explicit assessment. |
| Decodex service and SQLite | Retain Agent identity, mandate, teams, wakes, each conversation binding and exact operation receipts. |
| Codex App Server | Execute Codex threads, tools, native Subagents, Goals, permissions, approvals and compaction. |
| Grok Build | Run the approved review, web search or X search. Own the Grok login, usage and session history. |
| Optional RAGFlow component | Install and configure the local service, retrieve selected knowledge and extract or retrieve authorized long-term Memory. |
| Desktop | Keep the selected conversation, its draft, reading state and source-linked history. |

Team membership does not grant private-chat access, approval authority or a shared execution sandbox. RAGFlow results are evidence and cannot authorize execution.

## Select and configure the Assistant

Select **Assistant** in the sidebar or choose **Open Assistant** in Search and commands. First use saves an idle personal identity through the local service. The first message starts native work. Configure optional RAGFlow under **Settings → Components**.

The first text or voice submission uses the choices in that draft. Until the selected Assistant chat has a native thread, it follows the permission default for new conversations unless the draft has its own choice. A mode selected in the composer stays with the draft across restarts. The shield hint identifies a draft choice. Existing native conversations retain their own settings.

Use the CLI to initialize the identity and submit a separate Assistant command.

```sh
decodex agent assistant-init --agent-id personal
decodex agent assistant --agent-id personal --command-file /absolute/path/command.json --idempotency-key exact-command-key
```

Only the personal Assistant receives `assistant_read`, `assistant_manage` and `assistant_memory`. The service checks the invoking Agent's identity. Independent Agents in Chats and Projects use the common Work and coordination tools. Adopting a thread gives its Agent the existing conversation history and working directory.

## Delegate conversation speed

Open **Settings > Agents > Assistant**, or choose **Manage Assistant speed…** from the composer's **+** menu. Choose **Set up access**. If the Assistant is new, Decodex initializes it here without sending a message.

Set **Scope** to **All**, one **Project** or one **Agent**. Under **Assistant speed limit**, choose **Standard**, **Fast** or **Ultrafast**. Select **Allow speed changes** to let the Assistant choose a speed up to that limit. **Assistant’s speed choice** shows the current selection. If there is no selection, use **Open Assistant chat** and ask the Assistant to choose one. Use **Edit access** and **Save access** to replace the grant. A new or edited grant starts without a selected speed.

The Assistant reads the current grant through `assistant_read` and uses `assistant_manage` to select the tier. The request identifies the grant revision and carries a stable command ID. An exact repeat reuses its receipt. A different command with the same ID or a new command against a superseded grant is rejected. The user controls the grant, undo and manual locks.

The selected speed can apply to subsequent ordinary turns in existing and newly created eligible saved conversations. Project scope follows current Agent membership. Temporary Side chats are outside the grant. Decodex applies the managed tier to a turn as it starts. It uses Fast or Ultrafast only when the selected native model advertises that tier. An explicit speed selection for the message takes priority. The managed change does not write the conversation's saved native speed, change global defaults or change a turn that is already running.

Open the [model menu](../workflows/models-and-settings.md#unavailable-models-and-speed) to check the effective speed for the next message. An explicit choice for this message has priority. Otherwise, Decodex uses a supported delegated speed, the conversation setting or Standard, in that order. Turn on **Choose speed myself** to use your own choices in this conversation. The model menu shows **Choose speed myself** only when a grant covers the conversation or a manual override exists. Before you turn it on, **If on, next message** shows the speed that will apply.

Under **Settings > Agents > Assistant**, **Undo speed change** restores the preceding managed selection, including an unset selection. **Revoke access** removes the grant. Later turns then use their normal speed selection. The controls do not replay input.

## Independent chats and projects

**New chat** starts an independent draft when you are in Assistant or outside a project. It does not create a second personal conversation or transfer personal permissions. In a project conversation, the title bar action, File menu, keyboard shortcut and command palette keep the current project. All entry points use the same submission and Work lifecycle, including voice. The draft retains its own text and directory selection.

An explicit working folder wins at creation. A project draft otherwise starts in its project directory. For an unscoped draft, Decodex reads the native Codex configuration when it allocates the chat directory. It creates a distinct folder for the chat under the configured root. Changing the default affects future allocations. Existing and adopted conversations retain their native working directory.

The fixed personal identity owns its configuration, teams, duties and RAGFlow Memory scope. Project membership, folder paths, chat titles and registration never confer personal tools. Use the existing registration actions to create an independent Agent from an external thread or let an existing Agent adopt it.

If an existing conversation's directory disappears, select a replacement folder. Decodex checks the native thread and its original missing path before updating the same idle thread. The history and the conversation's Work stay with that Agent.

The overview in the desktop Assistant view shows all Work available to the local user. `assistant_read` returns the Assistant's authorized Work and the current headers the user has shared. A shared header is bound to the selected requirements revision. It grants no private history, evidence, assignment or assessment rights. The user can change sharing independently. See [Review and reuse Work](../workflows/work-review-and-reuse.md).

Describe a goal in chat. When a plan is useful, ask the Assistant to propose outcomes, owners and dependencies. Select **Review plan** in **Overview** or the task list to inspect a proposal. Only the user can save it or start assignments. A saved plan keeps its dependencies. If you remove a Project, choose the scope again.

## Resume work from a short request

Open **Assistant** and ask, “Which of my chats need a decision? Continue the rest.” You do not have to attach the chats. Ask for a status report alone to leave work as it is. The Assistant checks recent requests and replies, reports choices first and links to the original chats. An exact link to a current chat opens in the same window.

For example, a concert invitation can need a start time while a writer can finish the welcome speech. The Assistant can continue the speech in its original chat. After you choose the time, it should check related drafts for conflicts. It should change only the drafts you authorized and point out any related draft that still has the old time. This check depends on the model and the messages it can read. If the time is the only open choice, answer “Four o’clock” in Assistant. Decodex can verify a complete reply against your message and pass it to the invitation chat. The receiving chat distinguishes a verified reply, a quoted decision and an Assistant follow-up. Both use native delegation and keep the existing permission limits. Respond to a pending Codex question or permission request in its original chat.

During a direct user turn, the Assistant can check independent top-level chats with user input in the same Decodex profile. It matches local bindings against the current, non-archived Codex catalog. Temporary side chats, deleted chats and unrelated Codex threads are outside this scope. The Assistant can page through public messages in relevant conversations. Earlier active personal chats supply read-only evidence. The service gives them no follow-up revision. Use the latest explicit correction and cite the original conversation. The Assistant does not need a manual reference for this lookup. The service checks access again after each read. Tool transcripts stay outside this scope. A manually attached reference still grants read access only. Existing assignments retain their own rules.

A direct user request in a project can read eligible peer conversations in that project. Decodex supplies project identity and retrieval guidance through native `additionalContext`. It verifies both native project bindings before it returns evidence. It withholds stale results if a chat moves. This access does not permit messages to peers. The personal Assistant receives its own coordination guidance on direct turns so that a resumed thread can use the current rules.

Recent activity can include a reply from today to a request from yesterday. The Assistant checks the local times and later replies. A long turn keeps its first and most recent user inputs within the 20-item summary. The Assistant must identify gaps if a source is unavailable.

A follow-up requires a fresh read of an eligible idle chat. The service checks the native status and the local revision before it queues the instruction. A pending request, queued input, hold or change to the saved state can block delivery. The MCP call returns a queue receipt immediately. The service links the accepted instruction to the terminal receipt in the same transaction that ends the receiving turn. A capacity retry can supply the final turn. Only the requesting Assistant conversation receives that result.

At delivery, verify the project, original thread, exact turn and public final answer again. Keep the source link when available. Treat the result as evidence only. A missing, partial or interrupted reply cannot confirm completion. Give a fresh user message priority and deliver pending results separately. An older interrupted turn must not block them. Do not poll the other chat or repeat an instruction because its reply is missing.

For several outcomes in one request, the Agent can use a native plan and permitted helpers. It checks the results and gives one answer. Use [isolated writers](layerfs-workspaces.md) when the contributors need separate file trees. You do not need to save a plan for these steps.

## Delegate Agents and teams

Use an independent persistent Agent for a continuing collaborator with its own conversation. Use native Subagents for bounded contributions. `create_agent` retains the creating Assistant, stable command identity and exact delivered user decision. The initial `assistant_instruction` is application-origin input, not a fabricated user message. It uses normal native admission and independent ownership, with no mandatory parent link.

A delivered initial instruction can establish that recipient's own initial Work through its linked original user decision. Repeating the exact creation command reuses its recorded identity. A missing native acknowledgment never authorizes another creation.

A team contains a stable ID, name, optional Project and existing member Agents with responsibilities. One Agent can join several teams. `put_team` creates or replaces membership; `remove_team` removes the relationship and leaves existing Work and conversations available.

Assign outcome contributions through existing Work and Collaboration Requests. The requesting Work owner supplies scoped requirements and Materials; Results return through the existing Inbox. A recipient's ordinary conversation turn is not automatic Work acceptance. The Assistant assesses evidence and requests repair through the same request when needed. Creating a continuing role alone does not subscribe the Assistant to every private conversation turn.

## Continuing duties and background behavior

Apply a correction to the current reply first. “Use centimeters on this card” changes one card. “Use centimeters on all future gallery labels” also gives the personal Assistant an instruction for future labels. A request to keep a review note about an accepted result stays with that result.

With `set_mandate`, the Assistant cites the delivered user decision and adds one instruction. To change or remove an instruction, it must identify a unique, complete line in the current mandate. This protects unrelated duties when a later correction arrives. A changed mandate requests a fresh context at the next safe input boundary, even if periodic renewal is off. The local user can still replace the complete mandate.

`schedule` registers a wake with an independent stable identity, instruction, decision reference and future Unix microsecond timestamp. A recurring interval is at least 60 seconds. `cancel_wake` cancels that duty alone. There is no default patrol.

Every 15 seconds, the service checks due entries in the durable Inbox. It advances each duty independently in the same transaction. One wake covers missed intervals. The next recurring Assistant check falls one interval after the check just made. User input and scoped Collaboration results follow the usual delivery rules.

For an explicit request to follow selected conversations, use `watch_thread_ids` with one to 20 distinct native thread IDs. Decodex binds each ID to its project and the delivered user request. The check compares terminal turns and new requests for attention. An unchanged check sends no model input. **Report changes** gives the Assistant read access to the selected chats only. For **Review drafts and request corrections**, the original user request must specify what to check. The service binds `review_criteria` to this duty. Each eligible new reply can start a bounded review. Replies to a correction stay in that review. Cancelling or replacing the duty retires its pending corrections. If all bindings disappear, the check ends.

For a recurring check of the owner's own Work, set `watch_work_id` only when the user wants updates on changes. Decodex records a local baseline when it saves the duty. It compares the requirements, state, decisions, materials, results, feedback and active inputs at the next check. An unchanged check advances the schedule without a model turn. The Inbox keeps one replaceable record for quiet checks and retains receipts for commands and actual deliveries across restarts.

Several changes can share a pending input. A new change during a turn remains eligible for a later input. A hold blocks selection and dispatch. Cancelling the Work or replacing the check removes the old pending check. An admitted turn can still finish. Leave the field out for a promised reminder or an external search. In **Automations**, **Next check** and **Run when** distinguish a conditional check from a scheduled run. **Open task** shows the record it checks.

Shared instructions request notifications for material changes, outcomes, failures or required user decisions unless the user requested routine reports. This instruction guides the Agent's choice of what to report. The [desktop notification controls](../architecture/desktop-workspace.md#decisions-and-deliveries) separately determine when the user sees a reminder.

Execution requires the service and machine to be available. A restart restores saved duties; it does not promise uninterrupted cloud execution. Explicit Agent archive cancels future duties. Retiring an old context during renewal does not run that archive cleanup.

## Independent project duties

An ordinary persistent Agent can own continuing duties without the personal
Assistant role. The direct user commands `decodex agent schedule` and
`decodex agent cancel-schedule` use the same typed service boundary as other
Agent commands. Each duty has its own identity and instruction. The Agent
snapshot exposes its saved `scheduled_wakes`.

The same local change check is available for an independent Agent. The service
advances the duty and queues any eligible input in one transaction. A recurring
Agent duty retains its UTC cadence. After a missed interval, the next check
falls on the first future time on that cadence. Repeating a save receipt cannot
restore an old due time. Agent archive cancels future duties. A service restart
retains them.

Delivery uses native automation input and separate application-tool context. It
does not manufacture a user message or grant personal Memory access. The machine
and service must be available. [Codex upstream maintenance](../operations/codex-upstream-autopilot.md)
uses this independent owner, with registration and actual trigger evidence in its
accepted internal handoff.

## Context assembly

Each personal conversation has its own current native thread. Codex can compact it in place. An explicit new chat starts without a transcript. Renewal continues one conversation and keeps its original sources. This distinction prevents an unrelated new topic from inheriting an earlier transcript.

The service selects current assignments for the delivered events. It attaches bounded Work context for the relevant assignment or coordination exchange. An unrelated ordinary chat receives no portfolio. The empty context clears a previous assignment. Use `work_read` to request authorized requirements, decisions and evidence.

For renewal, the Assistant receives the current mandate, teams and wakes. Decodex reads up to eight recent original exchanges from that conversation’s recorded native contexts with a 24,000-byte excerpt budget. It uses native user and final messages. Earlier bootstrap text stays out of the excerpt. Exact history and Result references remain available for detail.

Current requirements, explicit user corrections and durable action receipts take precedence over recollection. Work state, approvals, actions, scheduled duties and import status remain in their existing native or product owners; semantic Memory does not replace them.

## Fresh-context renewal

The default interval is zero. Codex manages compaction in the original thread. An existing nonzero interval still allows renewal at that number of completed native turns or at 80 percent of the observed context window. Changing only the interval preserves the current thread. An explicit `refresh_context`, a change to the mandate or a change to the Memory configuration requests renewal independently.

Renewal runs before the next ordinary input at a safe boundary:

1. Check local idle dispatch and native idle state. Wait for approvals, questions, claimed delivery, pending retry, live voice, an unfinished native Goal or live native children to release their current owner. Exact question answers and edited canonical inputs remain with their existing thread.
2. Read necessary original dialogue and preserve the effective model, provider, effort, service tier and native permission profile. An unsupported anonymous permission policy defers renewal instead of changing it.
3. Save one creation intent, bootstrap and timeline offset in the Inbox journal before `thread/start`. Start a clean native thread with `sessionStartSource=clear`; do not fork the old context.
4. Save the acknowledged native ID before naming or dependent reads. Apply the external-memory policy when selected. Name and persist that exact native context.
5. Atomically change the stable Agent's current binding and append the existing thread-revision relationship. Preserve queued input, Work and duties. Restore normal native process ownership and settings observations.
6. Deliver saved input through the existing dispatch fence, inject the source-backed bootstrap once, and unsubscribe the old native context. Keep its history and original turn/item identities.

A creation with a missing reply is reconciled by its exact recorded native source marker among loaded threads. Only one exact match can be adopted. No match leaves the old context usable and the receipt pending; it does not authorize a second creation. A process loss before the native thread becomes recoverable can therefore require attention. Independent team members continue under their own native ownership.

## Desktop continuity

For a verified successor of the same Assistant on the same runtime, the client keeps the editor, selection, loaded native history and reading position. It binds the draft to the successor, including after a restart. It updates the older-page cursor and preserves source identities for history and commands. A late acknowledgement cannot clear a newer draft. The client discards obsolete live state and context totals. The host reads bounded native pages across the recorded lineage.

Use a retired context for reference. Details, media and Results retain their source thread and native item identifiers. A completion from an earlier context cannot stop the current turn. Normal renewal needs no user confirmation. External import status stays with RAGFlow. Side chats retain their separate inherited context.

## Archive or delete an Assistant conversation

Archive preserves conversation history. It cancels unsent interactions and scheduled duties attached to that conversation. Other chats keep their duties. Archive previews render Assistant replies with the chat renderer. A link to an active source opens that chat and closes the preview. The archived chat stays archived.

Deleting a chat is permanent. Delete removes the current native conversation and its recorded earlier contexts, then purges local conversation text and desktop drafts. Partial native deletion remains visible in Archive until a retry completes.

Archive requires the exact idle native binding. The service verifies native archival before local retirement. Confirmed deletion then uses the durable deletion plan and can resume after interruption.

Deleting a conversation keeps the Assistant identity, configuration, teams, speed grant, manual locks and learned RAGFlow Memory. Other conversations retain their native threads.

The next user input can start a fresh context. Conversation deletion neither clears Memory nor reimports the deleted conversation. Use the separate scoped Memory controls to remove learned content.

To verify, save an ongoing exhibition title preference. Correct the meeting point in an independent invitation chat. Leave a draft in **Assistant**. Use **New chat**, visit a project and open **Automations**. Return to **Assistant** after a background reply. Check the draft and ask for the invitation without attaching a reference. Check the title, corrected location and source. Archive the conversation and follow the source link from the preview. Restart with all chats archived. Check for an empty Assistant draft and the saved preference. No chat should be restored.

## Optional RAGFlow knowledge and Memory

Choose Install for RAGFlow in Settings > Components. Decodex prepares the official nightly service and compatible Infinity 0.7.4. Docker must be running. A private per-user Compose project owns RAGFlow, Infinity, MySQL, MinIO, Kvrocks, NATS and their data volumes; only the RAGFlow API is published, on loopback. ARM64 uses the official Infinity binary and analyzer resources with the required Ubuntu 24.04 runtime. The component installs no model runtime or model weights.

Decodex checks Docker and Compose before changing the installation. Install can initialize an idle Assistant and continues only after the local service confirms the requested identity. If no models are saved, the editor opens for setup. Otherwise expand RAGFlow and choose **Edit**. Enter a shared OpenAI-compatible base URL, an optional API key and separate extraction and embedding model IDs. **Save** requires the URL and both model IDs. Editing clears a stale validation error. **Cancel** clears the entered key and returns to the saved values. RAGFlow verifies both models before updating provider instances. Setup finds or creates the dedicated Memory by its stable name. The service validates the connection and stores the Assistant settings without a running Codex process.

Model keys remain private. The saved summary shows key status only, and the editor does not refill the key. A blank key retains the saved extraction connection key only while the shared Base URL stays unchanged. Both model choices use that connection. A service that needs no key can use an empty value. Loopback URLs become host.docker.internal when RAGFlow calls the host, while the UI retains the entered address. A Memory with messages keeps its embedding model and endpoint so its index remains valid. Failed verification retains the previous saved configuration.

RAGFlow shares the existing component lifecycle buttons, version metadata, disclosure, busy state and inline feedback. The version row retains the complete server-reported value. The receipt and UI use the original server version directly. Update retains model configuration, credentials, saved data and the automatic-learning choice. Uninstall stops only the owned project, clears its Assistant connection and retains volumes for reinstall. The private installation receipt preserves the project, account and model settings, so service setup can resume through Update. Model setup failures retry through Save. The Automatic learning switch remains independent of model editing and is available when Memory is ready. New Memory connections enable learning; Update preserves an existing saved choice, including an opt-out.

Reset Memory is available for the configured managed Memory. It first displays an inline confirmation bound to the exact selected Memory. Confirming checks the private installation receipt, service origin, credential reference and local Assistant namespace, removes only that Memory through the native API, and initializes an empty replacement with the saved extraction and embedding choices. It keeps chat history, model settings, credentials, explicit knowledge datasets and service volumes. Successful reset preserves the current automatic-learning choice and starts a new export boundary. It does not replay old conversations or change unrelated Memories.

After the delete succeeds, the component removes the old Memory identity from its private receipt before creating the replacement. A failed creation leaves models and credentials available; Edit and Save initializes Memory again. A later explicit reset can reconcile a missing response to the exact confirmed delete. Other missing-resource responses remain errors. The UI binds confirmation to the reviewed Memory and rejects a changed target.

Reset is a logical Memory replacement, not in-place reindexing or a physical storage-erasure guarantee. It uses the supported Memory API reviewed at [RAGFlow commit 543f57ea9716118356ab8c00674cc05c727ab235](https://github.com/infiniflow/ragflow/blob/543f57ea9716118356ab8c00674cc05c727ab235/internal/service/memory.go). The App does not modify Infinity or database storage directly.

### Development cutover

When a development workspace can discard all previous content, use the offline `clear_development_data` example described in [commands and validation](../operations/commands-and-validation.md). Its plan combines registered native contexts with session metadata that identifies Decodex as the originator. After Decodex stops, it reads each target before deletion, uses native `thread/delete`, resets the managed Memory and clears local conversation, Work, team, duty and execution state. Account credentials, account policy, model defaults and project folder configuration stay in place. Client drafts, blobs, cache, old database backups and logs are removed. This operation submits no native inference turn.

Initialize an empty built-in Assistant with `decodex agent assistant-init --agent-id assistant`. Apply the new managed Memory through the existing typed Configure command with automatic learning enabled. Initialization sends no first user message. An unused Assistant remains visible without a native context or archive lookup. Startup skips it until it has saved execution settings or a pending first input; it does not report a configuration error or block a new project conversation. New project conversations use the current project tool set, and the new Assistant uses its dedicated tool set. This cutover discards old native contexts and their saved tool declarations instead of continuing them. It is an explicit development operation, not an automatic data migration.

### Memory scope and learning

The component saves the generated API key in an origin-bound private component file. The service directory mode is 0700 and private files use mode 0600. Saved Assistant settings and model tools contain only a credential reference. The service requires that origin-bound component credential reference for Memory requests. Redirects are disabled. Components does not ask for raw user, dataset or Memory IDs. Explicit dataset retrieval scopes remain available through the typed configuration command.

Knowledge retrieval and Memory are independent. Empty dataset IDs disable knowledge retrieval; they never select every accessible dataset. Selecting knowledge alone leaves Codex memory policy unchanged. Memory retrieval uses exact Memory, stable Assistant and user scopes across native context changes.

Selecting a Memory shows a reminder and waits for a safe fresh context. New Assistant contexts disable native `memories.generate_memories`, `memories.use_memories` and `features.memories`, and set native memory mode to disabled. Cold resume retains the same policy. The retiring current context also gets disabled memory mode. The change does not edit shared process defaults, unrelated Agents, native compaction or native history, and it does not delete previously generated native memories. The existing native Memory summary view remains an explicit read-only inspection.

New managed Memories use Raw and Semantic types with an Assistant-specific extraction prompt. Semantic extraction includes explicit, durable collaboration preferences, reporting requirements, operating constraints and relevant long-term background. It excludes unrelated general knowledge, Assistant suggestions, acknowledgments, quoted instructions, search questions, temporary acceptance-test markers, credentials, transient task status and claims that an action completed. Content keeps the user's meaning and language, with at most five items in the native Semantic JSON schema. Recovering an existing Memory preserves its saved extraction prompt; setup does not overwrite a custom prompt.

Selecting a new Memory enables automatic learning from completed original user/final-Assistant dialogue. The user can stop future learning with Automatic learning. Existing saved opt-outs survive updates. Learning starts after the saved configuration boundary and does not import older history, reasoning, commentary or tool traces. Exchanges with recognized credentials are skipped. Turns with an explicit remember or forget receipt are excluded to prevent duplicate learning or relearning forgotten content. The worker rechecks that its Assistant and connection are still current before writing. Changing the external instance, Memory or user scope starts a new export boundary. One bounded background job exports at most one eligible exchange per host tick. Export selection matches saved receipt fields for the Memory, native thread and turn. A reserved exchange, including an unknown write, is not selected again and does not block later completed exchanges after restart. The original native history remains available outside RAGFlow's derived memory capacity and forgetting policy. Changing the Memory clears the old import-health notice. A late result from an earlier connection cannot attach its notice to the new configuration.

Before a normal Assistant turn, bounded automatic recall searches the current text within the exact Memory, Assistant and user scope. Queries contain at most 2,048 characters. A five-second timeout bounds the optional read. Up to five results, with at most 1,200 content characters each and original message/session identifiers, enter native untrusted `additionalContext`. Empty results add no memory context. A failed read reports unavailability without blocking the turn or enabling a second memory backend. Native question answers and capacity retries keep their original input paths. This lookup calls no extraction or answer-generation model.

`assistant_memory search` remains available for a follow-up search of Memory or explicitly selected knowledge. `remember` saves the exact delivered user request without enabling all-chat import. `forget` requires an exact message ID, user decision and verified Assistant/user scope. Stable operation receipts prevent automatic resends after unknown effects. RAGFlow's queued response means asynchronous extraction was accepted; it does not prove searchable completion. Timeouts, transport failures and nonzero business codes remain visible and do not enable native-memory fallback.

Managed setup currently creates Raw and Semantic Memory. Episodic and Procedural extraction, personal-document ingestion, Wiki compilation and graph retrieval are not enabled by this change. Personal memory belongs to the selected Assistant and user; it is not automatically passed to project Agents.

See the [official HTTP API](https://ragflow.io/docs/v1.0.0-rc3/http_api_reference) for retrieval, Memory messages and asynchronous import semantics.

## Verification and limits

Database tests cover team reuse, independent wakes, delegated creation, pending input, context receipts and import recovery. HTTP fixtures exercise scope checks, unsuccessful business responses, missing model configuration and recovery after a lost creation response. Component fixtures check prerequisites, loopback exposure, custom model endpoints, private receipts and project-scoped Uninstall. Desktop tests check key redaction, a changed endpoint and the saved learning choice. The CLI and service tests check idle initialization and local settings without model calls.

Reset fixtures check the target identity, namespace, credential and model retention, failed replacement and missing-resource handling. Database fixtures reject stale import results. To test the desktop, cancel a reset, inspect the chosen target and retry after changing the selection. Use an isolated service for any confirmed reset.

For the project continuity check, the [runtime lock](../../codex-runtime.lock.json) identifies the signed Codex package 0.181.0-alpha.34 at `ca3330cf1adbff537f9e28969c3708981d73b88f`. The source review used upstream main at `cfbdbdcc4a6308425c91e70d30fca332f1bdd530`. Check the package schema and the project creation, reconciliation and deletion tests on the installed executable.

The isolated native test `installed_assistant_renews_fresh_contexts_with_original_dialogue_and_isolated_memory` uses the explicit `DECODEX_TEST_CODEX_BINARY`. Check the [current qualification](../../automations/upstream/qualification.json) for the exact signed executable and the tests that ran. Only a result for this selector verifies renewal on that package. The isolated test checks three successive fresh contexts, original dialogue across their boundaries, no fork ancestry, one model request per user turn, Assistant-specific context and absent native-memory injection. It also checks that unavailable automatic recall reaches the model as bounded untrusted context. Independent chat and project controls have no personal tools. An unrelated control context retains native memory settings. The selected binary supplies the schemas. Check installed capabilities separately from upstream main.

SQLite tests verify concurrent personal initialization and immutable identity. Desktop fixtures cover direct navigation, scoped drafts and independent conversation creation. Runtime fixtures verify native directory use and folder recovery.

The signed-runtime speed fixture uses an explicit Codex binary, an isolated Codex home and a loopback provider. It checks that the Assistant's current turn stays at its original tier after recording a change, a later eligible conversation sends the Fast tier, and explicit speed and a manual lock take precedence. It also checks revocation on the same saved native conversation and reads back the original saved tier. SQLite and runtime fixtures separately check scope, stale grants, command IDs, undo and unavailable tiers. The loopback requests do not measure provider speed or charges.

Desktop tests check the saved draft, loaded history, reading state, native source threads and updated pagination cursor after renewal. The wire regression round-trips a native source map. These checks exercise local fixtures. A live RAGFlow installation and physical microphone require separate verification.

See [commands and validation](../operations/commands-and-validation.md), [Project, Agent and Work](project-agent-work.md), [conversation recovery](../workflows/conversations-and-recovery.md) and [native integration limits](../testing/upstream-acceptance-boundaries.md).

The Assistant history reader excludes internal realtime delegation and intermediate commentary while retaining public exchanges and native turn anchors. A completed voice task therefore does not block later context renewal. An unset native reasoning effort remains inherited when a successor context is created.
