---
type: Reference
title: "Upstream integration acceptance boundaries"
description: "Source, native fixture, signed desktop, installation and physical voice evidence boundaries."
tags: ["decodex", "architecture"]
verified:
  - by: openwiki/0.11.0
    at: 2027-01-01T06:41:39.431Z
sources:
  - id: openwiki-source-586227b5591e5f24cdfe6427
    resource: repo://apps/decodex-cli/src/agent.rs
  - id: openwiki-source-10d75baaa70fb73da48a3517
    resource: repo://apps/decodex-client/src/client.rs
  - id: openwiki-source-85bda217d74cf8d41aad24cc
    resource: repo://apps/decodex-client/src/composer/options.rs
  - id: openwiki-source-2798b59b49af3994b760784c
    resource: repo://apps/decodex-client/src/composer/voice/native_audio_owner_tests.rs
  - id: openwiki-source-648e2b0fc142f6c5925300f0
    resource: repo://apps/decodex-client/src/composer/voice/native_voice_online_tests.rs
  - id: openwiki-source-ad76cc1af84934f7c13ddf60
    resource: repo://apps/decodex-client/src/composer/voice/native_voice_transport.rs
  - id: openwiki-source-db677a1a49d79aa582cd4f1f
    resource: repo://apps/decodex-client/src/settings/agents.rs
  - id: openwiki-source-f1814041f71d2891eea4256e
    resource: repo://apps/decodex-client/src/settings/memory.rs
  - id: openwiki-source-35e85a1805673e76fe8570af
    resource: repo://apps/decodex-client/src/tabs.rs
  - id: openwiki-source-633426c21cddfc21a460d82c
    resource: repo://apps/decodex-client/src/tabs/options.rs
  - id: openwiki-source-6a9ce9ff937109b829e63617
    resource: repo://apps/decodex-client/src/timeline/find/context.rs
  - id: openwiki-source-6cff318b5b56d90e89d4c014
    resource: repo://apps/decodex-client/src/timeline/rich_text.rs
  - id: openwiki-source-471604eaa6ea219a765af16a
    resource: repo://apps/decodex-client/src/work.rs
  - id: openwiki-source-7c62754dd8954a85c75c4d47
    resource: repo://apps/decodex-client/src/work/evidence.rs
  - id: openwiki-source-4901f461c0c4082c91c7cb5b
    resource: repo://apps/decodex-client/src/work/keep.rs
  - id: openwiki-source-9ae6e89df547eb5a4aad9f27
    resource: repo://apps/decodex-client/src/work/list.rs
  - id: openwiki-source-6de6a0e6f206034e40aaa90f
    resource: repo://apps/decodex-client/src/work/overview/tests.rs
  - id: openwiki-source-3da233401a69fd828c4fb012
    resource: repo://apps/decodex-components/src/install.rs
  - id: openwiki-source-ea0ea3f37cd11640f21c3ed1
    resource: repo://apps/decodex-components/src/pin.rs
  - id: openwiki-source-735535949a661f8ed298f8cb
    resource: repo://apps/decodex-components/tests/official_release.rs
  - id: openwiki-source-7dcbb082d2502f1ec4386c39
    resource: repo://automations/upstream/prompts/maintainer.md
  - id: openwiki-source-8b67a68a7ef89772aa8180d1
    resource: repo://automations/upstream/README.md
  - id: openwiki-source-3127fd4c7b2aefcc9cea7961
    resource: repo://automations/upstream/retained-contracts.json
  - id: openwiki-source-7eedab1ccdf82ac9ccd3ab32
    resource: repo://automations/upstream/retained-evidence.json
  - id: openwiki-source-16e6e7418602542c69565bde
    resource: repo://Cargo.lock
  - id: openwiki-source-c8b1a2a9f2113ec43d4066da
    resource: repo://Makefile.toml
  - id: openwiki-source-0b07a926dc3437c0bede428a
    resource: repo://packages/decodex-account-login/src/system_proxy.rs
  - id: openwiki-source-f8d62dec0441d34fc62844d6
    resource: repo://packages/decodex-codex/src/app_server_client.rs
  - id: openwiki-source-7fd09b8381c77167be15c501
    resource: repo://packages/decodex-codex/src/app_server_client/archive.rs
  - id: openwiki-source-4cb19f5f9cb66b7832add83b
    resource: repo://packages/decodex-codex/src/app_server_client/context_preferences_tests.rs
  - id: openwiki-source-b2ad5e81df1baaff2ce22659
    resource: repo://packages/decodex-codex/src/app_server_client/history_summary.rs
  - id: openwiki-source-2d9929bf52a25767e4ec904a
    resource: repo://packages/decodex-codex/src/app_server_client/integrations.rs
  - id: openwiki-source-1c2ecfac0f433f6e46166af8
    resource: repo://packages/decodex-codex/src/app_server_client/projects.rs
  - id: openwiki-source-a807a130086dd1ea48cf2557
    resource: repo://packages/decodex-codex/src/app_server_client/provider_wait.rs
  - id: openwiki-source-61cfdb6890a10e982b751b98
    resource: repo://packages/decodex-codex/src/app_server_client/server_requests.rs
  - id: openwiki-source-7cb0b89dd73b007d1413b1f9
    resource: repo://packages/decodex-codex/src/app_server_client/temporary_structured_tests.rs
  - id: openwiki-source-b5bcd4929a8d240e90c88624
    resource: repo://packages/decodex-codex/src/app_server_client/thread_fork.rs
  - id: openwiki-source-6af9c5ba48e1d77f585e2d57
    resource: repo://packages/decodex-codex/src/app_server_client/transcript.rs
  - id: openwiki-source-6d0adcb5a8e9c47aa0755b5a
    resource: repo://packages/decodex-codex/src/conversation.rs
  - id: openwiki-source-e60ba4fc0b539e20ba4e7d3b
    resource: repo://packages/decodex-codex/src/guardian/approval.rs
  - id: openwiki-source-2d6da91b7e0d11ac76b5121b
    resource: repo://packages/decodex-codex/src/schema.rs
  - id: openwiki-source-5a08e742019d2186c5147313
    resource: repo://packages/decodex-database/src/agent_output.rs
  - id: openwiki-source-4304d15536dcebb2dae21ad5
    resource: repo://packages/decodex-database/src/agent_titles/tests.rs
  - id: openwiki-source-f481660441a21bcc4441f1b8
    resource: repo://packages/decodex-database/src/assistant.rs
  - id: openwiki-source-2efd99eda3855204e5b7fdc5
    resource: repo://packages/decodex-database/src/usage_evidence_tests.rs
  - id: openwiki-source-e62e92136873fcb7705ebcaf
    resource: repo://packages/decodex-database/src/works/tests.rs
  - id: openwiki-source-bdb1bc6a60130d64f5d13dfb
    resource: repo://packages/decodex-database/src/works/tests/reply.rs
  - id: openwiki-source-d7e2b7d13f0d430136988121
    resource: repo://packages/decodex-protocol/src/mcp_elicitation.rs
  - id: openwiki-source-bd265a6114a4e652895641df
    resource: repo://packages/decodex-runtime/src/account_api.rs
  - id: openwiki-source-92db82d67ba8a2a572a6ca0d
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_archive_tests.rs
  - id: openwiki-source-7a3d2f1c48381517e1d78413
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_capacity_tests.rs
  - id: openwiki-source-21148c4360281a670c01705d
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_catalog_tests.rs
  - id: openwiki-source-4f3676b4e34c71ed3605adac
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_cold_settings_tests.rs
  - id: openwiki-source-fe5cdbe6fe29c18059ec0f63
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_compaction_tests.rs
  - id: openwiki-source-ee0868332494b40c48ce44a0
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_context_tests.rs
  - id: openwiki-source-fe8a3c70944295ec7742d16d
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_discovery_tests.rs
  - id: openwiki-source-52ba125d438b8fd5dbd05320
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_fork_tests.rs
  - id: openwiki-source-328954470289376768d231ad
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_goal_tests.rs
  - id: openwiki-source-359885e871eccc6ef2a7ae72
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_guardian_evidence_tests.rs
  - id: openwiki-source-e69bf8f27f78970f2578226b
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_hook_settings_tests.rs
  - id: openwiki-source-6e8e667256ce102632fb0931
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_live_model_tests.rs
  - id: openwiki-source-6ea30430998de0902fcdee6e
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_lookup_tests.rs
  - id: openwiki-source-c2b5993e1b677ad7da9e33f4
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_mcp_output_tests.rs
  - id: openwiki-source-f84e7ddff3e947fcd7b09758
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_mcp_sharing_tests.rs
  - id: openwiki-source-8276c0aec499eeb3ef9458a8
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_mcp_socket_tests.rs
  - id: openwiki-source-8701af752db30c90dfcbe5ba
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_memory_tests.rs
  - id: openwiki-source-86bcb74ce2ac9495a05e6de9
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_model_access_tests.rs
  - id: openwiki-source-1220153030af59dfc92a7fbe
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_prediction_tests.rs
  - id: openwiki-source-c287970e1175d9246e0e1394
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_project_sync_tests.rs
  - id: openwiki-source-091d1200454187567e826832
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_project_work_tests.rs
  - id: openwiki-source-eb20e8c63394f3df6c96cfb3
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_quota_tests.rs
  - id: openwiki-source-a39781b690f9e947a7409b8d
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_read_state_tests.rs
  - id: openwiki-source-659e46f8b08c713cf643a1df
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_realtime_tests.rs
  - id: openwiki-source-fd6a29a82094a0b070addf7e
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_reasoning_tests.rs
  - id: openwiki-source-09b33b18ef28bab3f4d38ba1
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_recap_service_tests.rs
  - id: openwiki-source-902f6eae15f09da01e66b067
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_recap_socket_tests.rs
  - id: openwiki-source-1f434334fc03092acbc1c385
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_reviewer_tests.rs
  - id: openwiki-source-7891c17fd7b234c92fd39057
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_runtime_submit_tests.rs
  - id: openwiki-source-6a8a74a6d0376f393138a78e
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_steer_tests.rs
  - id: openwiki-source-370294b514dce12d0dc0fa80
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_structured_tests.rs
  - id: openwiki-source-ac6a6822981bd69c0297be24
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_summary_tests.rs
  - id: openwiki-source-ad61c1d5ce13384754cc5c71
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_tests.rs
  - id: openwiki-source-bdb58d620692bc1a31659c2a
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_unreported_usage_tests.rs
  - id: openwiki-source-409a1ff5e03bce227c771767
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_native_usage_tests.rs
  - id: openwiki-source-d3d49a4f576e6b73d4665690
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_permission_tests.rs
  - id: openwiki-source-7189f221dc0b929a97076814
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process_voice_settings_start_tests.rs
  - id: openwiki-source-cfda33d9352074a99f6b8a99
    resource: repo://packages/decodex-runtime/src/account_launch/agent_process.rs
  - id: openwiki-source-3961236414810425de5a7e71
    resource: repo://packages/decodex-runtime/src/account_launch/process_native_control_tests.rs
  - id: openwiki-source-ffda95a6f9f235745a78f003
    resource: repo://packages/decodex-runtime/src/account_launch/process_refresh_native_tests.rs
  - id: openwiki-source-a0ce3a835c15c1381f204d11
    resource: repo://packages/decodex-runtime/src/account_launch/process.rs
  - id: openwiki-source-3811d27bf6b54d70adc28009
    resource: repo://packages/decodex-runtime/src/account_login_native_tests.rs
  - id: openwiki-source-d4bcfe4f37f757fdc6761e7e
    resource: repo://packages/decodex-runtime/src/agent_api_pricing/speed.rs
  - id: openwiki-source-3ff397c13138a34bc6da3b3c
    resource: repo://packages/decodex-runtime/src/agent_capabilities.rs
  - id: openwiki-source-32abaefed7234dccfae76625
    resource: repo://packages/decodex-runtime/src/agent_collaboration_detail.rs
  - id: openwiki-source-afbcd30bdb17f80035d89784
    resource: repo://packages/decodex-runtime/src/agent_context_settings_native_tests.rs
  - id: openwiki-source-e699cc794d0f64ef49433a6b
    resource: repo://packages/decodex-runtime/src/agent_integrations.rs
  - id: openwiki-source-0f4b64412a1cef5d7d8be3ce
    resource: repo://packages/decodex-runtime/src/agent_message_history/tests.rs
  - id: openwiki-source-28588acfd35271f8c19f51eb
    resource: repo://packages/decodex-runtime/src/agent_permissions.rs
  - id: openwiki-source-704559b70930684b45e1e3e3
    resource: repo://packages/decodex-runtime/src/agent_read_state.rs
  - id: openwiki-source-5a73b441f3c369949b518b8c
    resource: repo://packages/decodex-runtime/src/agent_titles/tests.rs
  - id: openwiki-source-b6c7e1ff59c73b0e854405e3
    resource: repo://packages/decodex-runtime/src/agent.rs
  - id: openwiki-source-0459cac06ba03e8f53d6dfac
    resource: repo://packages/decodex-runtime/src/agent/global_guardian.rs
  - id: openwiki-source-04b97d5dba0e5fdfd028ddee
    resource: repo://packages/decodex-runtime/src/agent/guardian_details.rs
  - id: openwiki-source-0845be907e4a64c3c0be5491
    resource: repo://packages/decodex-runtime/src/agent/observations.rs
  - id: openwiki-source-a986a3eaf868f745b936b1df
    resource: repo://packages/decodex-runtime/src/agent/result_messages.rs
  - id: openwiki-source-1cf8258ae86c5ba5d40650d5
    resource: repo://packages/decodex-runtime/src/agent/task_history.rs
  - id: openwiki-source-2f40077fa28c185c2b3fb95b
    resource: repo://packages/decodex-runtime/src/agent/tests.rs
  - id: openwiki-source-77475126a393d511c232c2ba
    resource: repo://packages/decodex-runtime/src/agent/tests/capacity.rs
  - id: openwiki-source-de93048e9c81c4c2db07f473
    resource: repo://packages/decodex-runtime/src/agent/tests/external_context.rs
  - id: openwiki-source-27d68226c8a805dd08e87d34
    resource: repo://packages/decodex-runtime/src/agent/tests/native_agent_wake.rs
  - id: openwiki-source-96bdc6244b90762cda0b2a6d
    resource: repo://packages/decodex-runtime/src/agent/tests/native_form_server.py
  - id: openwiki-source-86642445a6b8baac2fa9b87d
    resource: repo://packages/decodex-runtime/src/agent/tests/native_mcp_forms.rs
  - id: openwiki-source-c1618bd4df9bdf0ebcfed054
    resource: repo://packages/decodex-runtime/src/agent/tests/native_permissions.rs
  - id: openwiki-source-610e54d1fe739ea0cd2a1dcb
    resource: repo://packages/decodex-runtime/src/agent/tests/native_subagent_live.rs
  - id: openwiki-source-e14a50b68a345a7fa400b155
    resource: repo://packages/decodex-runtime/src/agent/tests/native_subagent_mcp.rs
  - id: openwiki-source-3aedb1c790c10e2312cee631
    resource: repo://packages/decodex-runtime/src/agent/tests/result_integrity.rs
  - id: openwiki-source-85392b9524316c004d35e68f
    resource: repo://packages/decodex-runtime/src/agent/tests/work_contract.rs
  - id: openwiki-source-d5fde31a3c7a05d0a48b3efc
    resource: repo://packages/decodex-runtime/src/agent/timeline.rs
  - id: openwiki-source-c46c9e00a5d9533e597426ac
    resource: repo://packages/decodex-runtime/src/agent/timeline/metrics.rs
  - id: openwiki-source-d9eac90408f9aaa787d812fd
    resource: repo://packages/decodex-runtime/src/agent/timeline/summary.rs
  - id: openwiki-source-da695a60fde221eed7f598c1
    resource: repo://packages/decodex-runtime/src/agent/work_delivery.rs
  - id: openwiki-source-f3a862f75e057947c429664e
    resource: repo://packages/decodex-runtime/src/agent/work.rs
  - id: openwiki-source-72909210ef624ec1dd6d5a43
    resource: repo://packages/decodex-runtime/src/agent/work/delivery.rs
  - id: openwiki-source-6d1405e4aa66929754eae1b1
    resource: repo://packages/decodex-runtime/src/agent/workspace.rs
  - id: openwiki-source-f90f1100d3a4298852157117
    resource: repo://packages/decodex-runtime/src/conversation.rs
  - id: openwiki-source-af59331de188e4c4b526e374
    resource: repo://packages/decodex-runtime/src/ragflow.rs
  - id: openwiki-source-fb40cb974208d69dfb1297e1
    resource: repo://packages/decodex-runtime/src/work_portfolio.rs
  - id: openwiki-source-20833a8b03c0eb49236467c0
    resource: repo://packages/decodex-runtime/tests/fixtures/project_work_acceptance.json
  - id: openwiki-source-9129221f4780a56670566631
    resource: repo://packages/decodex-runtime/tests/native_qualification/answer_display.py
  - id: openwiki-source-39acc1ecd0c76ff404307657
    resource: repo://packages/decodex-runtime/tests/native_qualification/async_compaction.py
  - id: openwiki-source-3ab4d576375a6dafb8486d12
    resource: repo://packages/decodex-runtime/tests/native_qualification/command_hooks.py
  - id: openwiki-source-c35deea0d1501a122d7dd7a0
    resource: repo://packages/decodex-runtime/tests/native_qualification/dotenv_startup.py
  - id: openwiki-source-acebeb54b5d962de536bc6f9
    resource: repo://packages/decodex-runtime/tests/native_qualification/goal_hooks.py
  - id: openwiki-source-84670e120579119d113c7aef
    resource: repo://packages/decodex-runtime/tests/native_qualification/interrupted_mail.py
  - id: openwiki-source-c327078424ec62e8ce675c00
    resource: repo://packages/decodex-runtime/tests/native_qualification/large_catalog.py
  - id: openwiki-source-08da2d8f5007481a4bc59a28
    resource: repo://packages/decodex-runtime/tests/native_qualification/log_storage.py
  - id: openwiki-source-b8b7d2511761be36a200bebd
    resource: repo://packages/decodex-runtime/tests/native_qualification/model_errors.py
  - id: openwiki-source-c5f77d2ce3c5457ea22bdc80
    resource: repo://packages/decodex-runtime/tests/native_qualification/pending_mail.py
  - id: openwiki-source-abb34130e7b88faecf2558d5
    resource: repo://packages/decodex-runtime/tests/native_qualification/prediction_compaction.py
  - id: openwiki-source-7dd1285920f04b3728abbc25
    resource: repo://packages/decodex-runtime/tests/native_qualification/project_guardian.py
  - id: openwiki-source-83f3a01d1e0dc133e8813e83
    resource: repo://packages/decodex-runtime/tests/native_qualification/prompt_routing.py
  - id: openwiki-source-f25f29106711c7be79bedbff
    resource: repo://packages/decodex-runtime/tests/native_qualification/response_identity.py
  - id: openwiki-source-b57658d41b65e5e4145aa5eb
    resource: repo://packages/decodex-runtime/tests/native_qualification/running_resume.py
  - id: openwiki-source-ed2462412175aa14d787a769
    resource: repo://packages/decodex-runtime/tests/native_qualification/safety_buffering.py
  - id: openwiki-source-6ed4a7ce73df66c7f3f53c16
    resource: repo://packages/decodex-runtime/tests/native_qualification/seatbelt_launch.py
  - id: openwiki-source-fe780f25520bca49b8c47a09
    resource: repo://packages/decodex-runtime/tests/native_qualification/thread_settings.py
  - id: openwiki-source-d2bd31743567ce7e1676887c
    resource: repo://packages/decodex-webrtc-build/src/archive.rs
  - id: openwiki-source-0a8a62f3c379d75068a01e82
    resource: repo://packages/decodex-webrtc-build/src/lib.rs
  - id: openwiki-source-b1407565f08287b528008213
    resource: repo://packages/decodex-webrtc-build/tests/qualify_trust_roots.py
  - id: openwiki-source-903035934d89eee4b4e697c7
    resource: repo://packages/decodex-webrtc-build/tests/trust_roots.json
  - id: openwiki-source-90e2e66c4c17531650b4f54e
    resource: repo://scripts/macos/prepare_voice_acceptance.py
  - id: openwiki-source-2fc96071d03c8f12c8c6fb3a
    resource: repo://scripts/macos/run_native_voice_tests.py
  - id: openwiki-source-76081c1a47ca8cf32593de34
    resource: repo://scripts/macos/test_decodex_app_stage.sh
  - id: openwiki-source-e201f60894c32a914dac99ee
    resource: repo://scripts/vnext/run_native_regression.py
generated: { by: "codex", at: "2027-01-01T06:41:39.431Z" }
---

# Upstream integration acceptance boundaries

The current qualification covers only its named CLI, helpers and affected consumers. All other execution counts and artifact identities below are historical receipts with their original limits. This documentation refresh does not rerun those checks.

## Desktop cutover checks

The [archived desktop evidence](https://github.com/acg-box/decodex/blob/491a1a73f9b6b57119cfb8f1db966bedd88c56f3/automations/upstream/retained-contracts.json) identifies the original client, test selectors and file hashes. Those desktop checks predate the macOS cutover. Use [the current client checks](../operations/commands-and-validation.md#focused-checks) for NSH. Verify the same user outcome in the app with a separate profile. Record the client revision, runtime identity and provider type separately. A loopback provider exercises the transport but cannot establish model quality, entitlement or provider billing.

## Separate evidence levels

| Evidence | What it establishes | What it does not establish |
| --- | --- | --- |
| Source/consumer reconciliation | A capability has a current owner or an explicit retirement | Successful execution |
| Focused unit or socket fixture | The checked local contract and failure case | An external provider or real desktop interaction |
| Component integrity and repair | Exact archive, OpenAI signing identities, executable, generated schema and cache recovery | All native behavior or a working public update feed |
| Installed-native isolated fixture | The named binary's behavior with the supplied synthetic environment | Every account, feature flag or platform |
| Signed desktop acceptance | The recorded artifact and exact interactions | Installation, notarization, public release or all UI surfaces |
| PR merge and remote readback | Code is in the specified main history | The user's installed app contains it |

## Current check owners

`Makefile.toml` defines workspace checks. Isolated native fixtures exercise a named Codex binary and must keep their declared environment and effect prerequisites. The signed bundle contract checks packaging, signatures and ABI compatibility; it does not exercise live microphone, network or focus behavior.

For native compatibility, record the upstream commit separately from the installed binary and generated schema. Test the actual consumer contract. A schema field or retained database row is not proof of a delivered UI or supported execution path.

`cargo +stable make test-automations` checks checkpoint behavior and the portfolio. Run `cargo +stable test --locked -p decodex-runtime --lib agent_api_pricing` for offline rate tests. Neither command contacts the pricing site or qualifies a runtime. The [daily maintainer](../operations/codex-upstream-autopilot.md#qualify-the-daily-alpha) checks the published rates separately. The current qualification records the executed repository checks and limits; Git retains earlier workflow receipts. Native definition readback is separate from repository validation, and neither resumes a paused schedule.

## Usage and model refresh

When an upstream change affects refresh behavior, use the `usage-and-model-refresh` entry in the [retained contracts](../../automations/upstream/retained-contracts.json) to find the upstream code and Decodex tests. Compare the named functions and their tests at the revision under review. Record the selected CLI separately in [qualification](../../automations/upstream/qualification.json).

- For [usage](../operations/accounts-and-routing.md#usage-refresh), compare the Codex TUI thresholds and when it starts the next wait. Check both quota windows, expiry, a change of active account and a slow request. Keep the lower background rate for inactive accounts.
- For the [model menu](../workflows/models-and-settings.md#model-catalog-and-startup), compare the native cache lifetime, notification triggers and list filters. Generate the schema from the selected CLI. Check the fallback for clients without the event. Verify that focus and timer expiry cause only one read.

Run `native_catalog_change_invalidates_the_picker_without_a_turn` with `DECODEX_TEST_CODEX_BINARY` set to the selected CLI. The [fixture](../../packages/decodex-runtime/src/account_launch/agent_process_native_model_access_tests.rs) changes the reasoning options in a shared cache. A native read loads the change. The test waits for the notification and reads the new options without another HTTP catalog request or a model turn. This checks the native connection. Desktop tests cover the menu policy separately.

## Current fixed development qualification

Use the [source review](../../automations/upstream/current-review.json) to find the last certified upstream commit. The [daily lock](../../codex-runtime.lock.json) identifies both the release commit and the included main revision. Review can advance before OpenAI publishes a suitable package.

Read the [component qualification](../../automations/upstream/qualification.json) for the Decodex revision, signed CLI and helper hashes, generated schema, executed checks and limits. Compare its upstream source with the end of the [source review](../../automations/upstream/current-review.json). If the review has advanced, use Git history to open both records at the revision that selected the runtime. Check delivery and installed acceptance separately.

**Native service checks**

Check the release-only changes between the included main revision and the tag. The [package evidence](../../automations/upstream/qualification.json#retained_source_inclusion) records that comparison. An upstream method still needs verification on the installed CLI.

Generate the schemas needed by the consumer with the selected executable. Compare native `model/list` with the previous package and the official Stable CLI. Use the same account, provider and directory. Check visible models, reasoning levels, defaults and service tiers. The client sends the numeric version without the Alpha suffix. A version gap can change the available levels. See the [catalog evidence](../../automations/upstream/qualification.json#model_catalog).

The selected stable schema exposes `thread/list.includedThreadIds` and `turn/start.clientUserMessageId`. Its experimental schema includes the `readStates` result, deferred item images and `thread/images/read`. The main timeline request has no `deferImages` field. Check the [read receipts](../../packages/decodex-runtime/src/account_launch/agent_process_native_read_state_tests.rs) and the [selected image](../../packages/decodex-runtime/src/account_launch/agent_process_native_tests.rs) after a cold restart. Neither read should start a model turn.

Test [native quota reads](../../packages/decodex-runtime/src/account_launch/agent_process_native_quota_tests.rs) with a loopback provider and distinct counts in the summary and detail responses. The quota fixture disables `statsig_gates` to isolate the startup evaluation request. It rejects every method except GET. Verify the [private sign-in home](../../packages/decodex-runtime/src/account_login_native_tests.rs) with an isolated temporary directory. These checks do not spend a credit or establish a live provider sign-in. Check the named selectors in the qualification record to see which fixtures ran for a package.

Before adopting a native write, check the effect of retries and redirects. The pinned queue can submit the next message after a turn stops for confirmation. The reset client can repeat a POST on HTTP 307 or 308. Keep [pending input](../architecture/chief-coordination.md#inbox-and-native-queues) and [redemption](../operations/reset-cards.md#ownership-and-safety) under their existing owners until these behaviors change.

The [Project restart fixture](../../packages/decodex-runtime/src/account_launch/agent_process_native_project_sync_tests.rs) names a persistent conversation before its first turn. After a restart, it checks the thread, Project, working directory and permission settings. To check file access on Unix, inspect the new session log, its directories and the title index in the disposable home while the fixture runs. Record the process creation mask and [observed file modes](https://github.com/acg-box/decodex/blob/a623cb0abfdad0df2157d37588f098d3194535eb/automations/upstream/qualification.json#session_file_modes) separately. This check cannot establish the permissions of older files.

The [official package test](../../apps/decodex-components/tests/official_release.rs) verifies the Code Mode host with the rest of the package. A different executable from the same publisher must fail that check. Exercise the selected host in native tests after a package change.

When a loaded conversation reports local workspace roots, the [fork client](../../packages/decodex-codex/src/app_server_client/thread_fork.rs) sends the exact list, including an empty list. It does not use remote roots or start an inactive parent to discover roots. The [native fork test](../../packages/decodex-runtime/src/account_launch/agent_process_native_fork_tests.rs) checks two local roots and the sandbox on ordinary forks and attached branches. It checks the roots again when it resumes the child after a restart. This test cannot establish which roots an unloaded parent would report.

The [running resume test](../../packages/decodex-runtime/tests/native_qualification/running_resume.py) resumes a turn after the first text fragment with `excludeTurns` enabled. It checks for one replay of the partial answer, one final answer and one provider request. This protocol check does not establish when the desktop displays the partial answer.

The [thread decoder](../../packages/decodex-codex/src/conversation.rs) accepts optional Git metadata. It checks the native thread ID on resume. The [history test](../../packages/decodex-runtime/src/account_launch/agent_process_native_tests.rs) reads two turns one entry at a time and compares the results before and after a restart. The reads must cause no additional model requests. To verify which branch Codex records when the branch changes during startup, inspect the native rollout header separately.

The [reviewer tests](../../packages/decodex-runtime/src/account_launch/agent_process_native_reviewer_tests.rs) switch between user approval and Guardian during a turn. The switch must leave a pending request open and preserve the default for the next turn. The tests use a local provider. They cannot verify a live enterprise account’s reviewer assignment or policy template.

The [cold restart test](../../packages/decodex-runtime/src/account_launch/agent_process_native_model_access_tests.rs) restarts Codex after each catalog change. It waits for a new fetch and checks the [model list](../../packages/decodex-runtime/src/agent_capabilities.rs) and the native cache. Both must distinguish a list of known access programs, an empty list and missing metadata. An extra field beside the list does not change this check. A catalog entry does not grant access.

The Agent integrations view requests full MCP status for the loaded thread. It follows each page cursor and identifies each server by its name and environment. A connector filter would hide tools from this inventory. [MCP status reader](../../packages/decodex-codex/src/app_server_client/integrations.rs)

The [MCP discovery fixture](../../packages/decodex-runtime/src/account_launch/agent_process_native_discovery_tests.rs) starts two environments with the signed CLI and executor. Both register a server named `notes`. The test checks that each row reports the correct environment and server identity. Both environments keep their original file systems. This test cannot verify that Codex discards cached plugin data when an executor changes under the same environment ID.

The voice start fixture checks that V3 calls defer voice selection to the backend and honor managed policy. The cold history fixture reads native turn boundaries and retained tool context before continuing the conversation. The [current qualification](../../automations/upstream/qualification.json) identifies the executions for the selected artifact.

The [fork history fixture](../../packages/decodex-runtime/src/account_launch/agent_process_native_history_recovery_tests.rs) keeps an intact archive copy of the parent record and shortens the active copy. After restart, an ordinary fork must show the same inherited turns. An attached branch must keep its empty visible history. Neither read can start inference. Only an explicit continuation sends the recovered parent context to the model. This fixture does not damage the SQLite index or test its reconstruction.

The Summary reader requests paginated display content for the selected conversation. The Decodex timeline shows the saved user and assistant messages from those pages. Exact history reads supply execution receipts. The signed Summary fixture checks that the same saved messages are available after a cold restart and that reading creates no inference request. [Summary reader](../../packages/decodex-codex/src/app_server_client/history_summary.rs), [timeline projection](../../packages/decodex-runtime/src/agent/timeline/summary.rs) and [native fixture](../../packages/decodex-runtime/src/account_launch/agent_process_native_summary_tests.rs).

Decodex accepts safety buffering updates for the matching live thread and turn. It clears the indicator when Codex sends a release and removes state when the turn ends. The signed CLI fixture uses one loopback provider request and checks that buffering starts and clears before successful turn completion. The adapter test also checks that saved history cannot restore the indicator. [Live state adapter](../../packages/decodex-codex/src/app_server_client/provider_wait.rs) and [signed CLI fixture](../../packages/decodex-runtime/tests/native_qualification/safety_buffering.py).

The [MCP server fixture](../../packages/decodex-runtime/src/agent/tests/native_form_server.py) sets the minimum, maximum and default of an integer field to `9007199254740993` (2⁵³ + 1). The [native form test](../../packages/decodex-runtime/src/agent/tests/native_mcp_forms.rs) checks all three values when the Agent receives the request, then declines the form. The [protocol test](../../packages/decodex-protocol/src/mcp_elicitation.rs) checks which integer answers Decodex accepts at each bound.

Typed responses validate the fields in ordinary native thread start and resume. Resume accepts `itemsRevision` as an optional opaque string. Both methods require JSON objects for the response and its thread. The decoder checks thread ownership and rejects an attached thread. The turn start response uses the native turn ID even when Codex returns a caller correlation ID. The saved-settings fixture checks the exact thread and directory before and after a native process restart. The cold runtime fixture also creates a conversation, submits a turn and reads the result through the signed component. [Conversation decoder](../../packages/decodex-codex/src/conversation.rs), [saved-settings fixture](../../packages/decodex-runtime/src/account_launch/agent_process_permission_tests.rs), and [cold runtime fixture](../../packages/decodex-runtime/src/account_launch/agent_process_native_cold_settings_tests.rs).

The Guardian adapter converts the native terminal-input approval's working directory to a file URI. It preserves literal tab and line-break characters so the native review keeps the same path. [Guardian approval adapter and tests](../../packages/decodex-codex/src/guardian/approval.rs).

The command approval fixture keeps the item ID from the original request. After the user declines the command and the native process restarts, the Decodex history reader must return that item with the status `declined`. This check uses the saved thread and turn IDs. [Reviewer fixture](../../packages/decodex-runtime/src/account_launch/agent_process_native_reviewer_tests.rs)

Two approval requests can refer to the same command item. The [request identity test](../../packages/decodex-runtime/src/agent/tests.rs) checks that resolving one request leaves the other pending. The [Agent](../../packages/decodex-runtime/src/agent.rs) matches the thread and the exact request ID. The test uses simulated requests. It does not run a command that needs broader permissions after a sandbox denial.

The Board fixture opens a topic, restarts the native process with the production arguments, and posts a reply from the same agent. The Decodex Board reader must return the reply after the saved cursor with the original topic ID and author thread ID. The fixture uses a loopback provider. The earlier two-agent desktop check has its own delivery record. [Board fixture](../../packages/decodex-runtime/src/account_launch/agent_process_native_project_work_tests.rs) and [two-agent delivery](https://github.com/acg-box/decodex/commit/fef60f2e92bf4fc2c091e3307f4413f3edb75d62).

The desktop sends only the root thread ID when it requests native deletion. The [fork fixture](../../packages/decodex-runtime/src/account_launch/agent_process_native_fork_tests.rs) checks that Codex refuses to delete a parent with a retained attachment. The [deletion fixture](../../packages/decodex-runtime/src/account_launch/agent_process_native_archive_tests.rs) checks that deleting an eligible conversation removes its local history and preserves an independent conversation after restart. Both fixtures use disposable native homes.

The compressed archive fixture lets native startup maintenance compress saved conversations. It compares transcripts before and after restoration and verifies deletion in both legacy and paginated history modes. The paginated check also reads the saved item's turn header and verifies its completed status while the conversation is still archived. [Compressed archive fixture](../../packages/decodex-runtime/src/account_launch/agent_process_native_archive_tests.rs)

The compaction failure fixture checks that the accepted prompt appears once after a cold read and that the read sends no new inference request. The Goal fixture reopens the native session, reads the persisted Goal and checks that the provider received no inference request.

Codex keeps `get_goal` as the hook name for a model call in the `goals` namespace. The isolated Goal hook fixture checks that trusted exact-match `PreToolUse` and `PostToolUse` hooks each receive `get_goal`. It also checks that the model receives the result for the saved Goal. [Goal hook fixture](../../packages/decodex-runtime/tests/native_qualification/goal_hooks.py)

Native deferred questions discovered through Code Mode use the same app-server callback as legacy questions. The Guardian fixture rejoins the native thread while a deferred question is pending. It checks that the original request stays live, that its answer returns to the originating call and that Guardian can recover the answer after compaction and a cold restart. [Guardian fixture](../../packages/decodex-runtime/src/account_launch/agent_process_native_guardian_evidence_tests.rs)

The app-server client admits replies for observed native requests on the same connection. Rejoining a thread can replay an identical pending request. The client delivers it once and rejects changed content under a live request ID. The loopback prompt fixture answers two tool approvals in reverse order. It also checks an empty turn-scoped grant after a decline, exact resolution after interruption, and continuation in the next turn. [Request admission](../../packages/decodex-codex/src/app_server_client/server_requests.rs) and [prompt routing fixture](../../packages/decodex-runtime/tests/native_qualification/prompt_routing.py).

The [temporary request fixture](../../packages/decodex-runtime/src/account_launch/agent_process_native_structured_tests.rs) uses a local provider to inspect a read-only recap and a title with a custom permission profile. Both requests must contain the supplied instructions, input and output schema. Neither request can contain tools or instructions from the home directory, project, configuration or model prompt file. The test also checks that the native configuration stays unchanged.

The [client tests](../../packages/decodex-codex/src/app_server_client/temporary_structured_tests.rs) verify that a missing or negative isolation response, a persistent thread or incorrect permissions stop the request before inference. They simulate a managed policy refusal. Use separate checks for a live enterprise policy and the quality of generated text.

Check the signed CLI schema for both account voice methods and the current realtime start shape. The isolated account fixture reads the native catalog, saves an advertised ID once, and checks that another native home connected to that account sees the change. A signed-out fixture with a legacy local voice must report settings as unavailable. The picker test exercises a lost save reply. These checks cover preference routing and confirmation. Audible output requires separate evidence. See the [voice preference contract](../integrations/subscription-voice.md#retained-voice-preferences-and-limitations).

The public reasoning fixture projects a summary from a loopback provider through the signed CLI. It reads the same summary after a cold restart and verifies that the provider received one inference request.

Use the [Seatbelt launch fixture](../../packages/decodex-runtime/tests/native_qualification/seatbelt_launch.py) to check local command permissions in a disposable macOS home. It checks denial under read-only permissions and a successful write to the subtree granted by a named command-directory profile. The native command hook fixture checks the working directory and one execution of the approved command.

The `installed_hook_settings_read_inherited_hooks_in_linked_worktree` fixture uses the retained Hook settings client with an exact signed CLI and a temporary Codex home. It creates a linked Git worktree and a regular `.codex` file at the primary checkout root. The native readback must include the inherited nested declaration with its exact source path and untrusted status. See [historical qualification](https://github.com/acg-box/decodex/blob/a623cb0abfdad0df2157d37588f098d3194535eb/automations/upstream/qualification.json#linked_worktree_hook_inventory).

The prompt-edit socket test selects an approvals reviewer, reverts the last turn of a paginated conversation, and checks the reviewer and restored draft. It resolves relative media paths from the conversation’s working directory. The signed CLI runs with a fixed policy. The [historical source test](https://github.com/acg-box/decodex/blob/7203631df0565accfadb7df01a333245dc920888/automations/upstream/qualification.json#prompt_revert) changed the reviewer allowlist during runtime replacement. See the [prompt-revert qualification](https://github.com/acg-box/decodex/blob/a623cb0abfdad0df2157d37588f098d3194535eb/automations/upstream/qualification.json#prompt_revert).

The supported native fork resolved [the provider recovery issue](https://github.com/acg-box/decodex/issues/2575). Keep the previous runtime when a required consumer or component check fails. Source review can continue independently. Earlier worker-permission tests apply only to their original source and helpers. Check the current qualification for tests that ran with the signed production artifact. The user [deferred HumanCommand support](https://github.com/acg-box/decodex/issues/2585). Decodex excludes this managed checkpoint from its advertised capabilities.

The retired Codex startup-configuration diagnostic is absent from the current router. Its earlier execution remains historical proof. Valid named-permission defaults and an owned Recap working directory repair fixture admission without weakening existing behavior assertions. The exact-artifact development cache test also corrupts the required standalone executor, checks that ordinary preparation rejects it, and restores it through explicit reinstallation.

The default execution scope is affected Decodex consumers against the prepared artifact and the applicable repository gate. Read relevant upstream implementation and test bodies for source review; execute upstream tests only for a concrete compatibility question or missing retained-fix proof. An unconsumed fixture failure remains a diagnostic limit and is not counted as passed. It does not create a Decodex repair item. This does not relax the evidence needed to advance the source-review cursor or qualify an artifact.

## Native answer display

The original-symptom regressions are `native_answer_display_applies_to_history_and_recap` and `native_answer_display_clears_streamed_and_completed_results`. They check restricted and unsupported decisions, readable legacy and `show` output, history and Recap input, completion evidence and replacement of previously streamed text with empty text. The regressions failed before the shared projection repair. The `retained_answer_display` entry in the [contract catalog](../../automations/upstream/retained-contracts.json) preserves that original qualification.

Use the [native service comparison](#current-fixed-development-qualification) for the source revisions. The local regressions also cover withheld replies in Markdown, Work history and delivery, child replies, task recovery, structured output, asynchronous questions and optional memory imports. The installed-runtime history fixture checks Markdown order and image placeholders before and after restart. The model request count must stay the same during these reads.

The reusable `answer_display.py` fixture uses the selected CLI and packaged helpers with a loopback provider and a disposable home. It checks native completion and cold item-history flags for `show`, `hide`, `block` and an unsupported version. The fixture compares the `moderated` flag and the complete `display` value in both reads. Other metadata can change independently. The local projection tests check how Decodex applies the decision to text. Read the [current qualification](../../automations/upstream/qualification.json) for later executions and exact artifact identities. These checks do not establish replacement-card interaction, a trusted-contact workflow, live-provider behavior or installed-desktop acceptance.

## Provider recovery qualification

The [original provider-recovery qualification](https://github.com/acg-box/decodex/blob/4c9b2c5fce988f038569a7a23092c8b97443b53f/automations/upstream/qualification.json) binds the focused local tests, exact candidate and baseline native tests, component signatures and regenerated schemas to the implementation commit. Native resume and input keep the saved configured provider after the default changes. New conversations use the new default. The [saved-provider qualification](https://github.com/acg-box/decodex/blob/52671664045f6af72230e96b828d0786eaf7c5da/automations/upstream/qualification.json#retained_consumers) used two loopback providers to verify routing, retained source history, the selected fork prefix and absence of inference during creation or resume. The explicit recovery action requires a native `modelProviderMismatch`. The destination-switch proof keeps its recorded artifact and limits.

The UI and receipt tests cover source identity, configuration changes, cancellation, the durable destination choice and preservation of unsent input. The historical public-socket refusal rehearsal requires an artifact that emits that mismatch; the current saved-provider behavior does not produce it from a changed default. Its setup check substitutes `/usr/bin/true` for the desktop and is separate from UI acceptance. The [interactive rehearsal command](../operations/commands-and-validation.md#rehearse-provider-recovery) uses a real desktop window and an isolated temporary profile; its two provider names share one local backend. Neither fixture qualifies live accounts, provider policy migration, installed-app behavior or performance. The provider follow-up alone did not change the runtime pin; the later migration has its own qualification. Neither result authorizes installation, release or schedule activation.

## Observed turn timings

The delivered response details show locally observed activity intervals and explicit unknown values. The [portable record](../../automations/upstream/retained-contracts.json) identifies the source, exact selected native artifact and test entrypoints. Its headless cohort passed 1891 tests, and two selected presentation tests passed. These results do not establish installed-app interaction or live-provider timing. Historical activity durations are available only when the native history or an exact saved observation contains them.

The selected CLI's generated schema exposes a nullable total turn duration but no full critical-path categories. The source research found experimental category totals in native analytics, with disabled, incomplete and complete states. Its tests used modified research source and synthetic services. They do not establish a supported client subscription, a qualified newer artifact or complete inference timing. Continue to show unavailable values as Unknown.

## Native MCP sharing qualification

Five historical socket cases ran against the then-selected unmodified CLI from upstream source `abf4bb91ec49fbf443ccec0069f9cab5dd1462d8`. Three passed: compatible modern sharing, concurrent input routing, and an explicitly marked legacy helper with the modern protocol feature disabled. Two failed at thread startup: an unmarked helper returned an empty discovery result, and a marked legacy helper was used with the modern protocol feature enabled. An empty successful discovery result is a synthetic compatibility case, not a conforming method-not-found error or proof of a legacy server.

Use the exact signed CLI and helpers to check shared child input, private fallback
for unmarked legacy helpers, and distinct environment identities for same-name
MCP registrations. For a change to sharing policy, read the feature state in an
isolated home and exercise `mcp_connection_sharing = false` as a private control.
See [current qualification](../../automations/upstream/qualification.json#local_mcp_sharing).

Check the protocol switch separately. The mixed test forces `mcp_2026_07_28` and requests a server with an explicit legacy protocol. Record a refusal at thread startup as a failure of that configuration. Do not infer that the default protocol failed, or that a result from a modified research binary applies to the selected product binary.

The two-proxy socket cases cover one app-server and one synthetic account home.
Cross-process sharing requires its own qualification. See [Decodex issue #2524](https://github.com/acg-box/decodex/issues/2524).

## TLS dependency qualification

The [workspace lockfile](../../Cargo.lock) selects `rustls` 0.23.49, `rustls-webpki` 0.103.17 and `webpki-root-certs` 1.0.12. Account refresh and component downloads use `reqwest` clients. The selected dependencies include certificate-distrust updates. The historical `workspace_dependencies` receipt in the [original retained evidence](https://github.com/acg-box/decodex/blob/6c61ec327fab0c3e5abe904b7a8751dc6bc4eac0/automations/upstream/retained-evidence.json) identifies its source, artifact checks and executed regressions. The current runtime qualification has a narrower scope. The [original TLS record](../../automations/upstream/retained-contracts.json) retains its earlier package identities and limits.

In the original macOS arm64 TLS batch, the baseline and candidate each passed a full workspace check and 36 account-login and component tests. The candidate passed 1,891 headless tests and strict lint for 11 packages. The official `rustls-webpki` source test `verify_cert::tests::distrusted_spki` executed once and passed with `ring` enabled. Earlier attempts with missing fixtures or no selected test remain separate from that pass. These checks do not qualify live HTTPS, other platforms, installation or release.

Four synthetic voice tests passed after the user handled the firewall prompt for the test executable. A later 40-execution stress run had 39 passes and one post-unmute audio-energy assertion failure. A separate interleaved comparison then passed 80 executions across the previous and candidate test executables. The isolated failure remains unexplained; see [issue #2529](https://github.com/acg-box/decodex/issues/2529). None of these results qualifies physical audio or installed-app interaction.

## WebRTC build archive

The default macOS build routes `webrtc-sys-build` 0.3.22 through the [Decodex archive guard](../../packages/decodex-webrtc-build/src/lib.rs) and selects the `webrtc-a6e4448` native release. Before extraction, the guard checks the complete ZIP against the pinned official SHA-256 and checks the local and central ZIP headers for consistency. A digest or header failure stops preparation before it replaces the existing build cache. The guard compares cached regular files with the verified archive, stages repairs and preserves the upstream owner-access behavior. An existing `LK_CUSTOM_WEBRTC` directory remains a developer-provided input; the official archive checks do not qualify it.

In the original guard qualification on macOS arm64, the default build retained the actual downloaded ZIP and checked its pinned digest. Its 38,722 extracted files matched that verified archive, and the static library matched the earlier qualified library. Both official macOS arm64 and x64 ZIPs passed their pinned digest and strict-header checks; native x64 execution was not tested. Six local guard tests passed, including incorrect digest, inconsistent headers, cache repair and file permissions. The full workspace check, strict lint for 13 packages and four synthetic voice tests passed. Two voice tests each passed 20 repeated executions. Every iteration and the final summary were inspected because the observed Nextest 0.9.143 can return zero after an earlier failure with fail-fast disabled.

That original full Rust style audit reported the same 163 findings on its exact main snapshot and branch. The three new source files had no findings in their focused audit. Eleven selected upstream ZIP tests passed in the [previous delivery](https://github.com/acg-box/decodex/pull/2530); one intentionally demonstrates the earlier default behavior without strict header enforcement. The previous builder deleted its downloaded ZIP before its digest was observed. Its extracted files matched a separate verified archive, but that earlier result does not identify the deleted ZIP bytes. The [stable contract catalog](../../automations/upstream/retained-contracts.json) retains this original qualification and its limits.

The historical `workspace_dependencies` qualification separately records both selected
official ZIPs, their headers and compiled trust-anchor probes, the linked arm64
library, and the signed real WebRTC transport lane. The retained public certificate
fixtures verify that the retired AAA root occurs in the qualified old library but
is absent from both new libraries, while a control root remains. The [reproducible
procedure](../operations/commands-and-validation.md#qualify-native-dependency-artifacts)
does not require an old disposable build directory. Static artifact inspection
does not execute a TURN/TLS handshake. Workspace dependency results do not migrate
the separately qualified Codex CLI or extend installed-app acceptance.

These checks do not qualify arbitrary malformed archives, unpinned default targets, physical audio, live providers, installed-app behavior or release. They do not establish the cause of the earlier [unmute assertion](https://github.com/acg-box/decodex/issues/2529).

## Signed native WebRTC tests

The separate `native-voice-test-development-signing` contract qualifies the explicit `test-native-voice` command on the measured macOS arm64 host, development certificate and stable test path. After the first user-confirmed firewall allow, the original and rebuilt test executables each passed four real WebRTC regressions. Their code hashes differed, their designated requirements matched, and both test windows contained known allow decisions without queued or prompt events. Two task reruns passed the same four tests, for 16 post-consent executions. The first pre-consent ICE timeout remains failed. Certificate, path, OS and policy changes and a locked session remain unmeasured. This result does not resolve the older post-unmute assertion or qualify physical audio, a provider or the installed app. See [the signed test procedure](../integrations/subscription-voice.md#run-native-webrtc-tests-with-a-development-signature).

The database regression `automatic_export_advances_past_reserved_turns_after_restart` checks two completed exchanges across store reopen. Both unknown and acknowledged export receipts exclude the reserved exchange, allow the next exchange and leave no duplicate export candidate. It reproduces the former mismatch between a serialized operation key and a nested JSON array.

## Selected read-only views

The approved views add native memory inspection, collaboration reply/contribution history and retained Agent/Work usage. Their current contract and portable proof are under `selected_read_views` in the [stable contract catalog](../../automations/upstream/retained-contracts.json). Public delivery is tracked in [PR #2508](https://github.com/acg-box/decodex/pull/2508); inspect its current head and checks separately from local qualification.

| Evidence | Qualified behavior and limits |
| --- | --- |
| Native source and schema | Official source `970111f6cb62cc02fe36a82ea7d71b37a2889c97`, selected CLI and both helpers were identified. A fresh experimental schema was generated and hashed. The upstream memory implementation and test bodies were read; upstream Rust tests were not executed in this qualification. |
| Exact-artifact memory fixture | Native version selection, disabled/missing/blank summaries and an unstarted thread were checked without fallback or model requests. The read does not resume a cold context, write memory or generate a summary. |
| Exact-artifact usage fixture | Two controlled responses across native process restart retain input 30/output 6 and two native durations without counting cumulative usage twice. This does not measure live-provider billing. |
| Local collaboration regressions | Saved local answers use exact Agent/thread/question identity. Delivery, receiving-turn completion and resolution stay distinct. Independent request repair cycles retain their own immutable instruction and assessment. Unknown external answer bodies remain unknown. |
| Local usage regressions | Exact Agent/thread/turn identities deduplicate retained totals after store reopen. Missing usage remains unknown; turns linked to several Works are excluded from Work totals. Preview limits do not limit aggregate totals. |
| Historical desktop regressions | Four selected tests check exact memory copy, draft preservation and binding invalidation, answered-question sources, separate repair cycles and usage labels/limits. They establish fixture interaction, not installed-app acceptance. |

The full workspace run passed 2,998 tests and skipped 1,222. It preceded one added memory copy/display test; the later four-test UI cohort includes that test. Two exact-artifact native tests, four selected UI tests and 28 Python tests passed, with zero unmatched native/UI selectors. Strict Clippy passed for five changed packages; formatting and the schema59/90-table database gate passed. The gate inventory was repaired to match the existing canonical migration ledger; no migration was added.

The full vstyle audit failed with 16,517 findings at implementation commit `1beae0c0415c28ef45d8afaa1bd8117832c62c25`. This qualification does not exempt those findings or classify them all as inherited. The independent repository-wide style cleanup retains that work. Exact selectors, entrypoints, commands and selected source digests remain in the portable index after local products are removed.

A Work result or delivery identifies a linked native turn; it does not prove that every action in the turn belongs to that Work. Input includes cached input, and output includes reasoning. Missing historical or child receipts remain unknown. Summed native duration can overlap and is not Work elapsed time. No complete Work cost, monetary allocation, installed-app interaction, real-provider acceptance, app installation or release is claimed. The selected runtime baseline, upstream review cursor and automation schedule do not change. The user later selected attached branches; Guardian V3 waits for upstream maturity and custom managed configuration is deferred. A rebuilt runtime requires new artifact/helper/schema observations and affected regressions; it is not the original deleted artifact.

## Separate-question popover qualification

This section records the historical manual popover, which is now removed. The [original separate-question record](https://github.com/acg-box/decodex/blob/6c61ec327fab0c3e5abe904b7a8751dc6bc4eac0/automations/upstream/retained-evidence.json#quick_separate_questions) identifies source `b26ecc90d27116263afd8312ac1b8f54efe97699`, the retained UI contract, exact test names, commands and source/test-artifact digests.

The historical cohort passed 28 desktop and loopback tests. It checked selection, draft preservation, stale sources, cancellation and one-request readback. The [archived record](https://github.com/acg-box/decodex/blob/6c61ec327fab0c3e5abe904b7a8751dc6bc4eac0/automations/upstream/retained-evidence.json) retains the build limits.

The original popover run used a different build configuration. [PR 2570](https://github.com/acg-box/decodex/pull/2570) resolved the default-build and lint issues separately.

## Side chat question actions

Current client checks cover Unicode excerpts, preservation of existing drafts and a change of source before the side chat is ready. Check the selected text and destination again after navigation. The earlier desktop and loopback-wire fixtures do not establish installed NSH behavior, live inference, latency or provider cost. Native sampling has separate tests.

The [original Side chat question-entry receipt](https://github.com/acg-box/decodex/blob/6c61ec327fab0c3e5abe904b7a8751dc6bc4eac0/automations/upstream/retained-evidence.json#side_chat_question_entry) records a separate real-provider check in an isolated, signed debug preview. Response and selection actions staged unsent references. A child answered a source-only marker, then retained a child-only marker through continued questions, tab closure and a GUI restart. The retained child reopened from the Side chats list. The source draft remained intact. The header plus opened an empty child with no model turn.

The first live fork exposed a creation-default model regression. The repair passes the source's current native model, reasoning effort and service tier through the bounded fork bridge. The same live flow then passed. The receipt identifies the selected native executable and generated schema separately from the reviewed upstream main revision. Local protocol checks retain the target-provider defaults for explicit provider recovery.

Affected tests, strict lint, formatting and checkpoint checks passed. The optional whole-workspace style audit still fails; the baseline comparison does not classify all current findings as inherited. This acceptance covers one model and one subscription account with an idle source. It does not qualify performance, other providers, an upstream test suite, installation, notarization or release. The preview reused compatible installed framework libraries and left the normal installed app unchanged.

## Automatic conversation title qualification

Title regressions cover bounded Unicode metadata, credential rejection, recent-message prompt bounds, duplicate completion coalescing and cancellation of older jobs. The shared message reader excludes raw tool and reasoning frames; title reads also exclude explicit commentary. Database checks retain the title through reopen, count completed user exchanges, reject foreign bindings, preserve Agent identity, and keep title observations out of transcript pages.

The historical desktop checks kept Main fixed, shared topics with the browser and sidebar, updated Side chat labels after a new topic, and preserved Agent identity. The native adapter checks private event routing, overflow, cancellation, cleanup and manual-name invalidation before a guarded write. A private user-message frame must leave a foreground question guard live, while foreground events still reach the public stream. The opt-in native recap fixture exercises the shared structured path with both legacy and paginated history. It performs a guarded native rename, verifies that settings and the completed Recap remain current, then verifies that new user input invalidates the Recap. These tests do not judge title quality for every model or language.

For fresh model-quality acceptance, use an isolated product and native home with a supported account. Complete one user exchange and inspect the generated native title. Complete seven exchanges on the same topic and verify that a successful review keeps it. Complete seven exchanges on a sustained new topic and verify that the next successful review changes it. Reopen the service and verify persistence, unchanged Agent identity, fifteen source turns and no unresolved title events. Keep real-provider results and artifact identities in the delivery receipt, separately from synthetic checks.

Offscreen header captures can check Main, Side chat topics and narrow tab geometry. The existing fixture's storage warning and clipped full transcript do not qualify ordinary storage or complete responsive layout. A disabled-composer layout assertion must be reported separately if it also fails on the base revision. Neither a focused pass nor a baseline comparison certifies a clean full UI suite or an installed application.

## Side chat tab qualification

The [original Side chat record](https://github.com/acg-box/decodex/blob/6c61ec327fab0c3e5abe904b7a8751dc6bc4eac0/automations/upstream/retained-evidence.json#side_chat_tabs) binds source `84349473fc6cb1402f6962d49b86d3eeeacd097f` to exact source and artifact hashes, commands, test identities and limits. Nineteen selected desktop checks passed, with 1,191 skipped and no unmatched selector. The checks cover confirmed attachment grouping, source changes, draft and viewport preservation, close and reopen behavior, narrow-header geometry and the attached confirmation boundary.

The default application build, strict desktop Clippy across all targets and features, Rust formatting and whitespace checks passed. Offscreen synthetic captures cover dark, light and narrow header layouts. Each capture uses an explicit system-temporary draft root that is removed afterward. The fixture has no connected profile; its storage warning and clipped full-content capture do not qualify ordinary conversation storage or complete responsive layout. A separate desktop assertion checks the header at a 650-point viewport.

This presentation reuses the retained attached-fork runtime qualification. No native or upstream test was executed for this batch, and no runtime artifact, helper, schema or review cursor changed. The selected upstream protocol, processor and two attached-thread test bodies were read. Neither these reads nor the offscreen captures establish live-provider, physical-keyboard, installed-app, latency or performance acceptance. No application installation or release was performed.

## Current desktop feedback qualification

NSH owns [reply link hints](../architecture/conversation-presentation.md#prose-links-and-formulas). Check pointer movement, scrolling, selection and explicit opening in the current client. The archived host checks cannot establish the final destination after a redirect.

`desktop_feedback_scope` in the [original portable evidence index](https://github.com/acg-box/decodex/blob/6c61ec327fab0c3e5abe904b7a8751dc6bc4eac0/automations/upstream/retained-evidence.json) qualifies the selected conversation changes at source `cfa54c6f2689cf5b2f4e1f09afbcc1664396eb31`. The cohort executed 25 distinct Decodex tests: 19 desktop and six runtime projection tests, with no unmatched selector. Four upstream test functions were read; no upstream suite was executed. A function-level comparison with the original dispatcher reproduces the reconnect waiting failure, and the repaired source passes with the original key, pending-approval pause and later-edit preservation.

The 25 test assertions passed. One pure layout-state case received a nextest process-cleanup marker in the combined run; its exact isolated repeat passed without the marker. The exit-delay cause remains unmeasured. Four affected Rust packages passed repository Clippy deny flags with all features and targets. Nightly format, 14 architecture/gate tests and the menu-bar Swift build passed.

At that qualification, the selected native source was `33d306d457a4632b22bebf214e0c25d91f90f6e8`. The CLI, Code Mode helper and `rg` byte digests still match the earlier qualification. The previously generated exact-artifact schema document passed its canonical digest check and contains the nullable model/effort metadata. This work made no runtime migration or provider request. An offscreen native workspace-loading capture shows the cloud mark. Installed interactions, physical display timing, native child-window focus and packaged SwiftUI rendering remain unmeasured. Find covers loaded retained text and explicit earlier pages; shortened output remains incomplete.

The standalone Codex startup-configuration diagnostic capability and its dedicated helper are retired. Historical executions of that control remain evidence at their original source revision and create no current validation requirement. Decodex product/integration diagnostics and normal warning presentation remain supported. That retirement does not advance the source-review cursor or change the native schedule.

## Conversation-list branch qualification

The original list entry was delivered in [PR #2559](https://github.com/acg-box/decodex/pull/2559). The `conversation_list_branch` entry in the [original portable evidence index](https://github.com/acg-box/decodex/blob/6c61ec327fab0c3e5abe904b7a8751dc6bc4eac0/automations/upstream/retained-evidence.json) binds source `5f2fbffac0a5590affd76dcdc3bc73ff83b3cefe` to eight executed desktop tests with zero unmatched selectors. They check the latest completed turn, its own user input, exact source identity, unmanaged-row refusal, draft preservation, cancellation and the existing explicit native branch confirmation without sending input. Strict desktop Clippy and nightly formatting passed.

This change adds a Decodex entry and reuses the retained native fork contract within its recorded limits. Relevant upstream protocol and implementation were read; the active-turn rejection test was inspected only in part. No upstream tests or exact-artifact native tests ran in this batch. The runtime selection and source-review cursor did not change. Physical keyboard behavior, app startup, installed-app and live-provider acceptance remain unmeasured. No installation, release or schedule activation occurred.

## List status filter qualification

The `status_list_filters` entry in the [original portable evidence index](https://github.com/acg-box/decodex/blob/6c61ec327fab0c3e5abe904b7a8751dc6bc4eac0/automations/upstream/retained-evidence.json) binds source `5c95cf7a8c283369e14b6de9c171d3bc563bbb9c` to five executed desktop checks with zero unmatched selectors. Three click-through fixtures check combined status, Project and search filtering, changed native status labels, separate Work/conversation choices, exact row opening and retained drafts. Two existing browser regressions check preview reuse and opening closed work without losing other drafts. Strict desktop Clippy with all features and targets, nightly formatting and whitespace checks passed.

The archived tests used synthetic snapshots. They do not start a service or native process or write host preferences. Production preference persistence reuses the existing macOS NSUserDefaults owner; a physical application restart and installed UI were not exercised. No native artifact, upstream test, live provider, installation, release or schedule activation is qualified by this presentation change. The source-review cursor and selected runtime remain unchanged.

## Native history, resources and estimate qualification

The `history_resource_cost` entry in the [original portable evidence index](https://github.com/acg-box/decodex/blob/6c61ec327fab0c3e5abe904b7a8751dc6bc4eac0/automations/upstream/retained-evidence.json) retains the exact source, commands, test identities, selected component/helper digests and qualification limits for items 35, 43, 67 and 72. It separates 19 distinct qualified Rust checks, two Menu Bar tests and 14 existing architecture/gate checks from four upstream test bodies read but not executed. Strict Clippy for the five affected packages and nightly formatting passed. The prior cohort retains its source and behavior limits. One added UI regression first reproduced an unavailable navigation action, then passed with exact current-thread admission and reference copying; strict desktop Clippy passed again for this repair.

One Rust check runs the exact selected native artifact in a system-temporary private store with two synthetic Responses turns. It checks an exact same-turn history anchor, matching registered resource owners, archived filtering and an empty unmatched lookup. The lookup makes no additional model request. A reusable repository fixture preserves this proof after local logs are removed. Socket and desktop checks separately cover opaque continuations, source changes, selected-child identity and collapsed output counts.

At that qualification, the selected native source was `33d306d457a4632b22bebf214e0c25d91f90f6e8`. CLI and helper digests were read back, and its experimental schema was generated again. This is no runtime migration or source cursor advance. The tests do not establish live provider billing, full account usage, cross-store discovery, historical upload search or packaged Menu Bar interaction. Installed-app acceptance stays separate. That historical batch did not install or release an application or resume the paused automation.

## Native item navigation presentation repair

The `history_anchor_navigation` entry in the [original portable evidence index](https://github.com/acg-box/decodex/blob/6c61ec327fab0c3e5abe904b7a8751dc6bc4eac0/automations/upstream/retained-evidence.json) binds source `af989d83632b50adc83c420ddc60778cfd7b0885` to 19 executed desktop checks: six item-navigation cases, four existing Find cases and nine viewport cases. All passed, 1134 tests were skipped, and each of the three selectors matched. The ordinary-message button regression first failed on the completed main baseline with only the new test overlaid, then passed after repair. Strict desktop Clippy with all features and targets, nightly format and whitespace checks passed.

Rendered and same-UID wire fixtures cover direct loaded-item location and temporary unfolding, exact unloaded turn/item reads in the main transcript, native continuation cursors, failed-page retention, a fixed return action, the prior scroll offset, retained drafts, selected-child identity and late-source rejection. For the current client, check the [context reader](../../apps/decodex-client/src/timeline/find/context.rs) and the original draft separately. Item pages remain bounded and separate from canonical timeline ordinals. Find and Latest return to the ordinary conversation.

This is a presentation repair of the existing item reader. The selected native runtime, helpers and schema are unchanged, and their earlier qualification retains its original limits. One upstream paging test body was read; no upstream or native artifact test was executed for this repair. Installed-app, live-account, physical display, provider and performance acceptance remain unmeasured. No installation, release, review-cursor advance or schedule activation is implied.

## Persistent attached branches

`retained_attached_forks` in the [stable contract catalog](../../automations/upstream/retained-contracts.json) records qualification against native source `970111f6cb62cc02fe36a82ea7d71b37a2889c97`, with separate CLI, Code Mode helper, `rg`, source archive and generated-schema digests. Local protocol is 3.2; the database remains schema59. The two relevant upstream test functions, containing five cases, were read but were not executed.

Five exact-artifact native tests passed: the public-socket fork workflow, source-provider fork control, archive roundtrip, parallel Code Mode tool control and startup configuration control. The startup-configuration control is now retired; its execution remains a historical receipt. The fork control exercises legacy and paginated native history, Goal exclusion, provider preservation, restart, archive/restore and refusal to delete a parent with attached children. The public-socket case creates nine source turns and checks all three explicit branch choices, saved-choice retries, retained exact-source listing and canonical draft recovery. Creating or discovering a branch makes no model request. A separate explicit send adds one request to the attached branch and leaves the source history unchanged.

Current compatibility keeps the original source boundary as provenance but validates an empty child-visible history for attached creation. Native inference retains the source context, subsequent child turns are independent, and the original history is unchanged. Attachment requires paginated source history. The raw legacy negative control and ordinary legacy fork controls remain explicit. These current checks supersede the historical child-prefix expectation without extending its installed-app scope.

The focused local cohorts passed 57 backend tests and six UI tests with zero unmatched selectors. The complete workspace run passed 3006 tests with 1227 skipped and one passed-test LEAK in the streamed-draft composer test. That test then passed cleanly in the focused UI cohort. The final affected checks also passed strict Clippy for five packages, nightly formatting, 28 Python tests, the schema59 database gate and a 1076-file style audit with zero findings. The complete workspace run preceded later test-fixture diagnostics and formatting; final affected and native checks followed those changes. These cohorts overlap and do not explain the earlier cleanup marker.

The native provider is synthetic. Transport fixtures cover uncertain creation and recovery; no physical crash was injected. The newest-100 query bound was reviewed in source without a 101-record stress run. `rg` integrity was verified but this cohort did not invoke it. External native branch adoption, automatic follow-up, scheduling, result merge and deletion controls are outside this feature. Archived branches retain native restoration. No installed desktop interaction or real-account acceptance was performed. No installation, release, runtime migration, review-cursor advance or schedule change is implied. Use the [portable runner](../operations/commands-and-validation.md#attached-branch-native-regression-fixtures) to reconstruct affected proof after local cleanup.

## Historical receipts

The original source run retained a count of 153 tests. Its full list of names is unavailable. The later reconciliation found 181 distinct names across runs. Those names do not establish which tests ran in the original set. See the [historical reconciliation](https://github.com/acg-box/decodex/blob/fed8ccd2dd9c9e986d2f41ccf7c898ad61a2a5bf/automations/upstream/qualification.json#consumer_audit).

The separate consumer audit checks account refresh, thread recovery, model and permission settings, approvals, MCP and plugin inventory. Its plugin checks cover local observations and policy. They do not change the marketplace or test a live account. See the [original audit](https://github.com/acg-box/decodex/blob/fed8ccd2dd9c9e986d2f41ccf7c898ad61a2a5bf/automations/upstream/qualification.json#consumer_audit) for the artifact, test names, results and limits. Keep these results separate from the original run.

Past experiments remain in Git history with their original revision and limitations. Do not repeat a dated test count as current validation or turn an old unresolved experiment into a new requirement. New acceptance reports must identify the checked artifact, inputs, observed outcome and remaining uncertainty.

The embedded MCP HTML viewer and local plugin management are retired. Their old acceptance records do not require reintroducing those features. Voice still needs separate physical capture, subscription transport and transcript checks. See [current scope](../decisions/upstream-product-scope.md) and [subscription voice](../integrations/subscription-voice.md).

## Proportionate validation

Choose the smallest test that can fail for the changed behavior. Preserve complete failure output and the actual artifact identity. Do not rerun long desktop or physical-provider flows to remove every historical open statement. Use isolated, task-owned fixtures that satisfy the runtime path rules, and remove owned test processes and data when done. Documentation consolidation alone does not justify a fresh model call, application launch or complete Rust rebuild.

## Official package selection

The [selector tests](../../apps/decodex-components/src/pin.rs) separate Alpha and Stable, reject malformed or older candidates and check incomplete assets. Release tags can have different version commits. Check their common main history against the installed source and review cursor. Check any tag-only changes separately.

Verify both outcomes on a real package. A new eligible package must produce a complete lock. With no eligible upgrade, the output must equal the approved daily lock. An invalid explicit request must fail and preserve the previous output. Never promote a stale candidate after a failed command.

## Component migration

The [component tests](../../apps/decodex-components/src/install.rs) cover interrupted downloads, invalid hashes, publication, replacement and cache damage. The ignored [official package test](../../apps/decodex-components/tests/official_release.rs) fetches a real signed package in an isolated store. It checks failed first access, retry, offline reuse, signature rejection, damaged schemas and explicit reinstallation. It leaves the installed application and other versions alone.

Run the affected consumer fixtures against the verified executable and matching helpers. Record the source, release, component and schema identities. The same version string or schema cannot establish behavior on a different artifact.

During a component migration, record whether a failed fixture reached its behavior assertions. Preserve full failure output and each exact executable identity. Compare the previous and proposed components under the same fixture limits. Resolve startup failures before reporting the affected behavior as qualified; a shared initialization timeout does not establish its cause.

For formal releases, check the exact approved daily lock or a qualified Stable that covers it. Test the newer Stable against retained behavior before distribution. See [package selection](../operations/codex-upstream-autopilot.md#select-a-package-for-formal-release).

The signed stage test checks that the app contains the runtime requirement and Sparkle, excludes bundled Codex executables and schemas, and rejects a missing production pin before changing an existing stage. It does not install the app, prove a public update feed, or establish live provider and physical audio acceptance.

## Source fixture scope

The [current qualification record](../../automations/upstream/qualification.json) identifies the selected artifact, helper hashes, named consumer executions and limits. The [stable contract catalog](../../automations/upstream/retained-contracts.json) identifies retained consumer requirements and original feature limits. The [current router](../../automations/upstream/retained-evidence.json) links the selected qualification. Native run receipts retain raw output; Git retains replaced compact records.

The original source cohort used `dev-small` helpers. Nextest can replace requested `CARGO_BIN_EXE_*` paths with source build outputs. Only the separate Decodex native cohort and standalone probes establish exact production CLI behavior. The direct signed Code Mode helper test bypasses Nextest path replacement. Git retains the original qualification and assertions; the current record links that history separately from its affected native checks. Older source fixtures that require private startup arguments retain their own launcher and build limits in Git history. Passing a source fixture does not establish behavior through a production API. Test supported production inputs against the exact selected CLI and helpers as a separate step.

Earlier conditional remote-credential snapshot cases failed because the host resolver returned a reserved address or could not resolve a fixture hostname. Native address protection remained enabled. Current Decodex runtime consumers use app-server stdio and do not provision a remote executor. The record qualifies retained consumers within that scope; it does not qualify the failed conditional remote behavior. Reopen that qualification only when a concrete retained consumer or required retained-fix proof makes it applicable. A fixture environment becoming available alone does not create daily maintenance work. Preserve the failure evidence, original assertions and native policy.

## Terminal errors and external context

The terminal projection retains the native turn status and bounds its error details. Capacity retry requires an exact failed-turn readback with `serverOverloaded`. The `quota_other_errors_and_missing_history_do_not_schedule_capacity_retries` test includes `other` and `policyCapacityUnavailable`; neither selects an overload retry. The `failed_turn_keeps_public_reason_and_explicit_bounds` test checks the public failure reason and its size and privacy limits.

The native capacity fixture checks separate errors for API key, project and organization spend limits. It sends one loopback SSE failure per scope. It checks the same error in the native terminal event, the stored Decodex event and the failed turn read after app-server restarts. The capacity retry queue stays empty for each of these failures.

The exact-artifact `model_errors.py` probe covers HTTP 404, SSE `error` and SSE `response.failed` carrying `model_not_found`. Each candidate case makes one request without retry and preserves `modelNotFound` plus the provider message in live, stored and cold history. The native capacity fixture also checks that Decodex does not schedule another attempt. Source tests cover additional HTTP and WebSocket mappings; these source cases are not additional artifact transport executions.

The same model-error probe checks `policy_capacity_unavailable` over HTTP 503 and SSE `response.failed`. Native `policyCapacityUnavailable` and the provider message survive live, stored and cold reads. The HTTP fixture permits three native requests with `request_max_retries=2`; the SSE case permits one. Native transport retry is distinct from a Decodex continuation, and no Decodex automatic retry is added. Bare SSE `error` policy classification is outside the upstream change and this qualification.

`large_catalog.py` checks native discovery from an explicitly configured synthetic catalog larger than 1 MiB. `response_identity.py` checks that a provider message without an ID keeps one native identity through live events, storage and cold read. The identity probe passes on both the previous and candidate artifacts; it does not establish a reproduced defect in the previous artifact.

`inject_external_context` sends a `function_call_output` through `thread/inject_items`. The `uncertain_context_injection_or_following_turn_is_not_replayed_after_restart` test checks a lost injection response and a lost follow-up response. Recovery keeps the outcome unknown and does not replay either request.

These local tests use synthetic transport. For a runtime change to incomplete responses or final recording, also qualify the selected native runtime. Count provider requests and inspect the terminal status for ordinary sampling and compaction. Cover SSE and WebSocket responses, and keep interrupted-response and content-filter controls separate. Use the upstream regression test to check input that arrives while a turn records its final batch. Keep these results separate from installed-app acceptance.

Keep reported spending and current context separate. The Agent stores cumulative token counters and derives turn usage from their differences. Context comes from the native last-request counters. Keep provider-reported spending separate from native context estimation. The native owner retains the last usable usage boundary and counts later retained reasoning for automatic compaction, including incomplete and usage-less responses. Missing or malformed usage must not become an estimated charge. The `installed_unreported_reasoning_triggers_compaction_before_continuation` regression in `agent_process_native_unreported_usage_tests.rs` checks incomplete responses with and without usage and a completed response without usage. It verifies compaction before continuation and the resulting native checkpoint. Compare the previous component and the proposed component with the same fixture when this consumer is affected.

## Token usage and compaction progress

A token count can change when Codex trims audio history. The [runtime](../../packages/decodex-runtime/src/agent/observations.rs) records token usage separately from the completion of a `contextCompaction` item. Use the item events to verify a compaction. A token update alone cannot confirm it.

The [automatic compaction fixture](../../packages/decodex-runtime/src/account_launch/agent_process_native_compaction_tests.rs) checks that the start and completion events have the same turn and item IDs. It restarts the server, checks the replayed usage and continues from the checkpoint. This scenario uses text. For audio trimming, check the separate [source review](../../automations/upstream/current-review.json).

## Failed compaction and cold resume

`installed_native_discards_partial_compaction_output_after_restart` selects an absolute CLI path through `DECODEX_TEST_CODEX_BINARY`. Its loopback Responses provider uses the local compaction path. The provider sends a partial assistant summary and then `response.incomplete`. After the failed turn, the fixture restarts app-server and retries compaction. It checks that the retry retains the original assistant evidence and excludes the failed summary from durable history.

Run the same fixture against the previous component and the proposed component, and record each executable hash with the result:

```sh
DECODEX_TEST_CODEX_BINARY="$QUALIFIED_CODEX_BINARY" cargo +stable nextest run \
  --locked --all-features -p decodex-runtime --lib --run-ignored only \
  -E 'test(installed_native_discards_partial_compaction_output_after_restart)'
```

The fixture is ignored by default. It checks the named CLI with synthetic input and a system-temporary home. The separate compaction fixtures check successful checkpoint continuation and preservation of the incoming prompt after a failure. These checks do not establish all provider paths, installed-app acceptance or a release. Keep dated execution and artifact receipts in the native automation directory.

After successful automatic compaction, restart the selected app-server and resume the paginated thread with `excludeTurns`. Before sending new input, the compaction fixture checks that the returned turn list is empty and that `thread/tokenUsage/updated` identifies the compacted turn and reports its last token count. The fixture then sends the next turn and checks that the model receives the saved checkpoint. See the [current qualification](../../automations/upstream/qualification.json#retained_consumers).

To check a long message near the compaction threshold, run [`installed_native_compacts_before_sending_pending_work_input`](../../packages/decodex-runtime/src/account_launch/agent_process_native_compaction_tests.rs). The loopback provider reports usage below the limit. The next user message is large enough to cross it. Check that Codex summarizes the earlier history first. The summary request must exclude the pending message, Work identity and application instruction. The next model request must contain each of them once. This test uses synthetic token counts. See the [comparison with the previous CLI](https://github.com/acg-box/decodex/blob/a623cb0abfdad0df2157d37588f098d3194535eb/automations/upstream/qualification.json#baseline_comparison).

The background compaction fixture also checks the order of an automated Work wake. After a user receives an answer, the fixture sends the Work identity and application instructions with the next wake. It captures the model input before and after foreground compaction. Both context entries must follow the answered user input and retain their order. The transient wake output has its normal native retention policy. See the [fixture](../../packages/decodex-runtime/tests/native_qualification/async_compaction.py) and the [protocol checks](../../automations/upstream/qualification.json#direct_protocol_regressions).

### Steering receipts

An Agent can send a follow-up to its current native turn. The steering fixture sends the same text as the initial prompt with a distinct client message ID. It checks that a live notification or a cold history read resolves the saved attempt exactly once, with no second turn or replay. The compaction fixture separately checks checkpoint recovery and token usage. Use the [component qualification](../../automations/upstream/qualification.json) to identify the fixtures that ran on the selected CLI. The [source review](../../automations/upstream/current-review.json) lists upstream tests read separately from executed checks. [Steering fixture](../../packages/decodex-runtime/src/account_launch/agent_process_native_steer_tests.rs).

### Pending native completion messages

Native Codex preserves an unsampled worker `FINAL_ANSWER` message across bounded compaction and cold continuation. The summary precedes pending mail and later caller input. Compactor output does not acknowledge that mail; an ordinary inference request supplies the sampling boundary. Decodex reuses this native ownership and adds no mailbox or retention policy.

The reusable `pending_mail.py` probe checks repeated manual compaction and cold continuation with legacy and paginated history, through local and remote compaction. It checks exact message identity, order, route and removal after ordinary inference has sampled the completion. The [original qualification](https://github.com/acg-box/decodex/blob/d5f2386e1be6aa887ef16f11272a3e7b69211ae1/automations/upstream/qualification.json) retains its artifact identities and results; current qualification lists later named executions separately. This loopback fixture uses idle injected completion messages. It does not qualify ordinary agent-message retention, mid-turn preemption or live-provider behavior.

The `interrupted_mail.py` probe holds a model request open and interrupts the exact parent turn after app-server acknowledges an injected child result. It checks the saved result when the interrupted terminal event arrives, with the interruption marker disabled. After a cold resume, it checks that the next model request contains one copy of that result. The probe uses a loopback Responses provider and paginated history.

## Saved settings and diagnostic storage

The reusable `thread_settings.py` probe selects a service tier and reasoning summary through native `thread/settings/update`. It completes one turn, closes the native process, changes the global defaults and resumes the same task without overrides. It checks the resumed tier and the next provider request in both legacy and paginated history. Each case permits exactly two inference requests, so recovery cannot hide the result by replaying a turn.

Two further settings cases inject stale turn context after an acknowledged permission update. Fork and cold resume retain the acknowledged on-request policy, automatic reviewer and read-only permissions in both history modes, with one inference request each. A separate unchanged-settings case checks that cold resume adds no checkpoint. The startup probe checks that both a missing `.env` and a directory at `.env` exit `--version` promptly.

The `log_storage.py` probe checks the default diagnostic database, an explicit `log_dir`, and an environment-selected state directory with a separate diagnostic directory. A fourth case verifies that an unavailable diagnostic directory does not prevent unauthenticated `login status`. These cases use system-temporary homes. Managed storage precedence is covered by the recorded source tests; this probe does not qualify NFS or migrate existing databases.

Set `QUALIFIED_CODEX_BINARY`, `QUALIFIED_CODEX_SOURCE_COMMIT` and `DECODEX_QUALIFICATION_OUTPUT` as described in [Commands and validation](../operations/commands-and-validation.md#qualify-retained-native-behavior), then run:

```sh
python3 packages/decodex-runtime/tests/native_qualification/thread_settings.py
python3 packages/decodex-runtime/tests/native_qualification/log_storage.py
python3 packages/decodex-runtime/tests/native_qualification/dotenv_startup.py
```

The retained historical receipts bind executed probes to their exact CLI and packaged helpers. Consult the current qualification for later named executions. The [earlier storage before/after receipt](https://github.com/acg-box/decodex/blob/f6640838f0997493704ff87e46205b46a700eef2/automations/upstream/qualification.json) retains its original artifact scope; later artifact results must be read from their own named qualification. The checked-in probe implementations remain available after local build products are removed. A rebuilt artifact requires its own identity and qualification; these results do not establish installed-app or real-provider acceptance.

## Context defaults and selected retention

Settings tests cover the shared configuration contract, not a separate local compaction engine:

| Check owner | Contract |
| --- | --- |
| `context_preferences_tests` | Omitted values use native `defaultEnabled`; explicit effective configuration wins; a threshold-only async table does not itself enable the feature; only a versioned boolean edit for the two supported preferences is admitted |
| `context_settings_bind_source_version_and_report_uncertain_readback` | A changed source or stale review cannot write; async tables retain their threshold; saved user off remains distinct from an effective project override; failed readback does not trigger another write |
| `context_picker_sends_once_then_reads_effective_override_after_lost_reply` | The legacy desktop check sent once. The lost reply led to a settings read and uncertain feedback instead of automatic replay |
| `installed_native_context_preferences_share_config_and_preserve_thresholds` | The named native binary, production launch arguments and an isolated home share one config file; omitted values match the native catalog; explicit off, boolean/table forms, threshold preservation and stale manual-edit refusal are checked |

The last fixture requires `DECODEX_TEST_CODEX_BINARY` and is ignored by default. Its name does not establish installed-app acceptance. It reads and writes only its system-temporary configuration. The preferences apply to new conversations; loaded conversations keep their settings. No configuration fixture establishes a real-provider speed or cost benefit.

`delegated_instructions_keep_tool_authority_on_creation_and_followup` checks that initial delegation and explicit follow-up use empty user input and a `work_instruction` tool output with `retain: true`. Direct user input keeps its user role. The dispatch encoder leaves wakes, capacity retries and other external results unselected. The uncertain-delegation and injection tests check that lost results are not replayed as user input after recovery.

For native retention qualification, use the exact selected artifact and include disabled-feature and unselected-output controls, compaction, cold resume, tool provenance and duplicate-insertion checks. Native configuration, eligibility and budget still own preservation. For background compaction, also check reuse of prepared work, newer suffixes, cancellation and cold recovery. Keep these native behavior results separate from local configuration tests and real-provider latency or request-cost measurements. Record dated results and artifact identities in the native automation directory.

## Native branch and credential fixtures

The native 401 fixture uses a signed app server, a temporary registry and a loopback provider. A ready process can use the saved successor. A stopping process receives a refusal without a second inference request. See [Account lifecycle](../specifications/account-lifecycle-authority.md).

The ignored local-socket fixture can select native branch qualification with `DECODEX_TEST_NATIVE_FORK`. It requires an explicitly selected native binary, matching isolated `HOME` and `DECODEX_TEST_ACCOUNT_HOME`, and its fixture marker. The provider and accounts are synthetic. It checks an empty branch before the first input, an inclusive branch after that turn, preserved source history, distinct native identities, repeated-command readback and canonical draft handback. It asserts that branch creation and recovery do not add model requests.

For the ordinary Conversation selected-directory path, place the selected workspace under the operating-system user's home, outside Codex-owned roots. Use an existing task-owned workspace for this boundary and keep disposable account homes and other fixture data in system-temporary directories. Overriding `HOME` does not change the operating-system account home used by the selected-working-directory check. A fixture under `/tmp` can therefore fail before creating a conversation. Direct native read-state and prediction fixtures use system-temporary directories and do not invoke that ordinary Conversation directory selector. Keep local socket paths short enough for the platform. Do not loosen product path checks to make a test run.

PAT tests separately cover versioned import, native identity hydration, optional OAuth-only fields, exact child environment binding and shared-auth Route. Synthetic credentials do not prove the entitlement or validity of a production PAT. Never use production account data to repair a fixture setup failure.

## Native additions and limits

The [native read-state tests](../../packages/decodex-runtime/src/account_launch/agent_process_native_read_state_tests.rs) use the same checks for durable user conversations and standalone chats that an Agent creates (`agent_created_thread`). For each source, the tests require a receipt notification before the turn completes. They check that a new result changes the revision, a stale mark fails, and an explicit unread mark survives a cold restart. Reading the receipt leaves it unchanged and sends no model request. An ephemeral thread has no receipt.

The [read status panel](../../apps/decodex-client/src/tabs/options.rs) offers **Mark as read** or **Mark as unread** only when the connected root conversation has a native receipt. A native Subagent does not qualify. The [runtime](../../packages/decodex-runtime/src/agent_read_state.rs) checks the conversation source and revision before it sends the mark. The isolated tests cover the bridge. They do not exercise the installed desktop controls.

The ignored prediction fixture checks parent context and tool-catalog inheritance, cancellation before inference, cleanup, absence from durable history and unchanged parent metadata. Prediction inherits tools and permissions; it is not the isolated recap path. This capability does not add automatic suggestions or a new product entrypoint.

Run the prediction compaction fixture against the selected CLI when the native compaction policy changes. Its local provider reports token use above the background threshold for a sample, a prediction fork and the ordinary source thread. The prediction continues after a tool call and starts another turn with its inherited context. In legacy and paginated history, only the source must send a background compaction request. Provider context-limit errors and explicit model-requested resets need separate checks. See the [fixture](../../packages/decodex-runtime/tests/native_qualification/prediction_compaction.py) and the [current qualification](../../automations/upstream/qualification.json#direct_protocol_regressions).

The native launch fixture checks boolean and table forms of the user’s multi-agent selection. It tests explicit opt-in, opt-out and unset values for context limits, settings tools and fork prefixes. It also checks the [launch exceptions](../workflows/models-and-settings.md#native-launch-defaults). Test the effects separately. Check that a model change reaches the next step of the same turn, a mixed MCP result retains its image and caption, an idle parent wakes once and a Board reply keeps its original topic after restart. Semantic prefix preservation does not prove provider cache savings. Synthetic context-limit and compaction probes do not prove real-provider latency or cost improvements. The pinned CLI uses gRPC over standard input and output for the packaged Code Mode host. Check the [native Code Mode qualification](https://github.com/acg-box/decodex/blob/a623cb0abfdad0df2157d37588f098d3194535eb/automations/upstream/qualification.json#code_mode_host) for the exact helper and exercised paths.

## Question routing, completion and cancellation

The [retained coordination evidence](../../automations/upstream/retained-contracts.json) links the bounded historical real-model evaluations for self-resolution, peer coordination, parent escalation, user decisions and persistent Agent completion. Those evaluations cover the legacy managed-worker contract for exact inbox receipts, separate child-goal resolution and an idle-only Busy refusal. In that legacy continuation path, Busy means the instruction was not sent or queued, so the caller waits for the same worker. The new default uses native Subagents; independent Collaboration Requests have their own durable busy queue and acceptance contract. Do not apply the legacy Busy refusal as the current peer-queue behavior. The historical evaluations used one model and effort with controlled scenarios and predefined user choices. The [earlier signed child-approval fixture](https://github.com/acg-box/decodex/blob/7203631df0565accfadb7df01a333245dc920888/automations/upstream/qualification.json#retained_consumers) checks a synthetic approval round trip. Consult the current qualification for the fixtures run against the selected CLI.

The [original retained evidence](https://github.com/acg-box/decodex/blob/6c61ec327fab0c3e5abe904b7a8751dc6bc4eac0/automations/upstream/retained-evidence.json) preserves historical cancellation receipts for the former Ask separately panel. In that UI, closing the panel hid presentation, while Cancel answer targeted the exact native sampling request. The manual panel is removed; next-message suggestions retain native sampling and exact-request cancellation. A cancellation request, native acknowledgement and a result that wins a race are different outcomes. Preserve exact request ownership and uncertain-state readback. This is not cancellation of the parent conversation or a general scheduler. These receipts do not establish installed-app acceptance.

These fixture definitions specify what can be checked. They do not claim a new execution result from this documentation refresh, installed-app acceptance, or release delivery.

## Project, Agent, Work and global Guardian

The `retained_project_agent_work` entry in the [stable contract catalog](../../automations/upstream/retained-contracts.json) is the reconstruction authority for this change. It records contracts, current source symbols and digests, tests read separately from tests executed, exact selectors/entrypoints, artifact/helper/schema identities and public delivery. Detailed raw receipts stay in the native automation directory. Missing old local products do not erase certified earlier ranges; a rebuilt artifact needs its own identity and qualification.

The original Project, Agent and Work qualification used official source `970111f6cb62cc02fe36a82ea7d71b37a2889c97`; current runtime qualification is separate. The package passed explicit `cargo +stable make prepare-codex` component, helper and schema verification. It did not replace the installed application or advance the upstream source-review cursor.

The following table preserves the original architecture qualification and its separate media follow-up.

| Executed check | Recorded outcome |
| --- | --- |
| Workspace check, strict lint, format | Passed; lint covered 13 packages. |
| Database suite and schema gate | 188 passed; schema 56, 89 tables and integrity checks passed. |
| Exact packaged native matrix | 13 passed; 985 excluded; zero unmatched selected tests. |
| Transport/current Work receipts | 28 passed; 970 excluded. |
| Focused rendered UI and runtime | 6 passed. |
| Python and CLI diagnostics | 40 and 2 passed. |
| Original complete workspace/all-targets/all-features | 2918 executed: 2916 passed, 2 failed, 1154 skipped. One passed test had a LEAK marker. |
| Later current-main complete workspace | 2918 executed and passed, 1154 skipped, no LEAK. |
| Later repeated native media pair | 40 executions passed per source on current main and the pre-change baseline; zero retries and unmatched selectors. |

Counts overlap. The original two full-suite failures are `native_call_exchanges_audio_captions_mutes_and_releases_buffers` and `remote_channel_loss_reports_failure_and_releases_buffers`, both native ICE connection timeouts. Their failed receipt remains intact. The later `native_media_followup` compares identical audio source, dependency and WebRTC feature identities across current main and the pre-change baseline. Historical macOS firewall traces queued inbound flows without a verdict during both architecture failures; later passing runs had known allow verdicts. This supports an external firewall admission cause, with no identified architecture-induced audio change. Recovered session events place both failures within the locked interval. The already-allowed package-only baseline passed in that same interval. The workspace binary received its prompt and known allow verdict after unlock. A new controlled lock or firewall-denial comparison was not run. See the [native media diagnosis](../integrations/subscription-voice.md#diagnose-native-media-ice-timeouts). The original leaky pass was `ui_working::tests::appearance_and_disappearance_share_one_continuous_fade`; its cause remains unknown. No product source, test assertion, deadline or runner policy changed.

The native matrix covers production-bridge Project idempotency, reviewer routing and private observations; V1 helper attribution; V2 idle-owner wake with both feature settings; child approval and MCP identity/policy; saved/live native permissions; failed compaction and restart; large Guardian actions; Code Mode yields and parallel dynamic-tool order. The reusable Python `project_guardian.py` adds a synthetic exact-CLI Project/private-review probe. It uses `QUALIFIED_CODEX_BINARY` and `DECODEX_QUALIFICATION_OUTPUT` as described in the [command guide](../operations/commands-and-validation.md#qualify-retained-native-behavior).

The [Guardian probe](../../packages/decodex-runtime/tests/native_qualification/project_guardian.py) requires the private reviewer response to contain the test verdict. The parent history must contain the public reply and exclude the verdict, both as text and as an object. An empty history fails this check. The original probe searched serialized JSON, where escaped quotation marks could hide the verdict. Its historical pass cannot establish that the verdict stayed private.

The retained large-action Guardian fixture supplies its policy through `auto_review.policy` and uses the native template. It checks the complete action in both review events and model input, including payloads larger than 256 KiB. It also checks the policy text, absence of the raw policy placeholder, denial, request count and separation from parent dynamic tools. This fixture does not depend on a custom experimental template. Read the current qualification for its executed artifact and before/after evidence; the loopback result does not establish live-provider or installed desktop acceptance.

Local regressions cover one Agent across four Works in two Projects, wrong-Work Result refusal, current-requirement guards, requirement changes, scoped Collaboration/repair/cancellation, exact command retry, lost delivery, source/digest verification, paused Work, restart and selected evidence paging. The SQL scope defect was reproduced before repair: unrelated earlier records hid the Agent's own Work. The repaired test also verifies that only granted Materials enter a bounded peer read.

### Native Project and nested Work follow-up

The portable `native_project_and_work_followup` entry binds the repairs to the same source, CLI, helpers and generated schema. Before-repair tests reproduced unassigned retained Project membership and missing Work attribution for permitted V2 nesting. V1 nested attribution passed unchanged.

| Executed check | Follow-up result |
| --- | --- |
| Exact-artifact native cohort | 7 passed, 996 excluded, zero unmatched selectors. |
| Database suite and gate | 189 passed; schema 57, 90 tables and integrity checks passed. |
| Focused Work/identity guards | 4 passed, 999 excluded. |
| Workspace check, strict lint, format | Passed; lint covered 13 packages; Nextest TOML format also passed. |
| Python and CLI diagnostics | 40 and 2 passed. |
| Same UI artifact in isolation | Five passes per affected sample, ten executions in total. |
| Final complete workspace | 2921 passed, 1157 skipped, no LEAK. |

Counts overlap. The native Project test reuses the catalog, attaches a retained unassigned conversation, restarts the actual app-server and verifies unchanged conversation, directory and permissions. It preserves an externally conflicting Project and proves an independent queued Agent still runs. This qualifies native data and membership; official desktop saved-Project/sidebar presentation remains unmeasured.

The nested V2 test uses native configuration that explicitly permits Code Mode collaboration. It saves real native child input before binding, reconstructs the durable point before parent attribution and reopens the store. `work_read` recovers from retained input and actual history without extra model or spawn requests. This is a store-reopen reconstruction, not a physical machine crash. V1 nested and existing direct paths are separate native cases.

The first full follow-up run had three failures and a passed resume-test LEAK. The two UI source files matched main, and the same executable passed ten isolated runs. Existing Nextest resource reservation now covers those short-frame samples with their assertions and deadlines intact. The third failure was an old fixture missing native `projectId`, corrected to match the actual response. The first LEAK cause remains unknown. Its receipt stays distinct from the clean final run.

### Check first use and feedback in the desktop app

Use an isolated signed-in profile. Record the installed component revision and the actual model for each turn. Ask for a museum label in a new chat. Verify that the user can send the request without setting up an Assistant or choosing an owner. Leave a follow-up in the draft. Open **View** → **All tasks** and choose **New task…** from the title menu. If required, select **Set up Assistant**. Verify that setup preserves the draft and sends no request. With an eligible owner, select **Save task** and verify that the task has no assignment. Use **Start task** to assign it once. For a second task, select **Save and start**. Check the owner, assignment and result of each task.

Open an approval while a chat draft exists. Inspect the command and its scope. Verify that a decision closes only that request and restores the draft. After a restart, check the original reply, the file digest and the acceptance record. If one owner reply supplies the text, verify that the first view contains the actual answer. A missing or incomplete item must not appear as the complete reply.

Supply a later measurement after delivery. Inspect the editable draft. The review history must stay unchanged until the user saves. Plan a comparison before obtaining the new observation. If a method passes, apply it to a fresh goal. Verify the example and scope that the owner used. Repeat with a preference and check that a new task starts only after the user submits it.

See [local Work checks](../operations/commands-and-validation.md#check-a-watched-work-and-delivery-acceptance) for recovery, input changes and evidence checks. Record source builds, installed builds and long-running schedules separately.

### Source-built real-provider acceptance

The `live_acceptance` entry under `retained_project_agent_work` records the later lifecycle repairs. Its source-built bundle identifies the clean committed source `3cd19db77a8c68d141a155e65e7860e6dd598e0f`. The native runtime remains `970111f6cb62cc02fe36a82ea7d71b37a2889c97`; its CLI, both helpers and freshly generated schema match the retained identities. This acceptance used `gpt-6-astra` at Medium, without Ultra, in isolated product and native data.

| Executed check | Observed result |
| --- | --- |
| Two Projects and four Works | Two independent Agents each owned two Works. Discussion preceded assignment. All four completed under their current requirements. |
| Change and peer repair | Market attendance changed from 60 to 80. The same request received a second instruction. Mandatory cost was 1160, optional transport 160, combined cost 1320 against a 1200 budget. The trip stayed at 240. |
| Results and restart | Fourteen Results were retained; all twelve file-backed Result digests matched. Agent/native identities, current Work states, the recovered binding, Results and Guardian details survived service restart. |
| Native helper recovery | The new prepared native task name recovered its existing child and parent activity without another spawn. Later inspection recovered the native owners and exact encrypted delivery of the two old helpers; their formal Work bindings remain unconfirmed. |
| Global Guardian | A pending Ask Me approval survived a switch to Automatic Review and required its original human response. Automatic Review then executed authorized harmless probes. Five private output records were retained, including a probe on the clean committed source bundle after restart. |
| Source-built interface | Work, requirements, same-request repair, Material and Result file reveals, global settings and selected private identities were opened. This was a source bundle, not the installed application. |
| Final repository checks | 2924 workspace tests passed, 1159 skipped, no LEAK. Nine exact-artifact native tests passed with 998 skipped and zero unmatched selectors. Strict lint passed for 13 packages; format and schema59 integrity checks passed. |

Counts overlap. An earlier complete run passed its assertions with two LEAK markers in unchanged tests; both passed isolated controls. The later clean run does not establish the cause of those earlier markers.

The [reusable scenario](../../packages/decodex-runtime/tests/fixtures/project_work_acceptance.json) retains input tables, discussion and assignment prompts, the change request and expected arithmetic. Detailed receipts stay in the native automation directory. Rebuilds need their own component identity and qualification; they are not the original artifact.

This was one controlled real-provider scenario, not general model-quality acceptance. Native Project API identity and membership passed separately. Official Codex Project presentation remains unobserved: the available UI tool denies access, and the user saw the isolated official app at onboarding. No installation, release, controlled lock-screen test or audible acceptance was performed.

The later `controls_followup` record adds the following live checks without changing the four original Works or their Result records:

| Control | Observed result |
| --- | --- |
| Pause and restart | The actual Pause Work button set a user hold. It remained visible after service and UI restart. A real Agent could not prepare a helper or complete the Work with valid Result evidence. |
| Resume | The actual Resume Work button released the hold. The owner then completed only the disposable control Work. |
| Full Access | The same write outside the Project failed under Workspace permissions, succeeded under Full Access, succeeded after restart without an override, and failed after Workspace permissions were restored. Global Guardian preference remained separate. |
| Old encrypted helpers | Native parentage and identical encrypted send/receive payloads identify the venue and lodging children. Their own returned messages name the expected contributions. The exact prepared plaintext remains unproved, so no strong Work binding was written. |

The follow-up passed three selected native permission tests, one selected database hold test, strict lint for 13 packages and formatting. It did not rerun the earlier full workspace suite. An initial missing binary environment variable and an outdated per-thread reviewer fixture failed separately. That historical fixture correction set global Automatic Review and preserved its original permission, directory and request-count assertions. Current fixtures use conversation-owned permissions and keep optional review records separate. Cold profile controls can remain unavailable until the native context loads; this does not authorize an implicit resume. See the exact selectors, artifact references and limits in the [stable contract catalog](../../automations/upstream/retained-contracts.json).

### Local hardware capture follow-up

The later `media_hardware_followup` record uses the unchanged product source at `2da218b63ef39fc6dc98e518dff975852bd78929`. Three existing opt-in tests passed with an authorized physical USB microphone: deferred Live capture, repeated capture across dictation and Live modes with timely release, and native PCM delivery to a local peer across dictation. The two synthetic ICE/media tests passed separately. Each selected test ran once with no retry; the cohorts skipped 1018 and 1019 tests respectively. They are separate from earlier full-suite counts.

No microphone audio was saved or uploaded, and no system route was changed. The output route was virtual, so physical-speaker output, speech intelligibility and audible quality remain unmeasured. No controlled lock-screen or firewall-denial test was performed. Provider entitlement, a live provider voice session and installed-app behavior remain separate. See [local hardware commands](../integrations/subscription-voice.md#authorized-local-hardware-checks).

The temporary acceptance directory, test application copies, authentication copies and exact-owned helper processes were removed after the accepted database, native source history and file digests were preserved in private receipts. The user's installed applications and unrelated processes were not changed. No product or test code changed for this follow-up; no installation or release occurred.

### Installed development acceptance

The separate `installed_acceptance` entry qualifies the signed development application built from clean source `f84ba26f415d589a7b7c8cb6c7aedb4563635162`. It records application and service digests separately from the unchanged selected Codex CLI, helpers and schema. Later evidence-only commits do not change that artifact identity. This local installation was authorized separately; it was not a public release.

| Contract | Observed result |
| --- | --- |
| Business lifecycle | Two independent Agents completed four Works across two Projects, with six Materials, eight Results and three prepared native contributions. Earlier Results survived changed requirements, same-request repair and current owner assessment. |
| Conversation ownership | Two original UI defects were reproduced and repaired. Independent Agents retain composer and approval controls; input targets the selected Agent. Final typed input received the second Agent's reply, and its actual Allow once click produced the exact test file. |
| Controls and restart | Actual Pause/Resume, held preparation and valid-evidence completion refusal, installed-app restart, global Guardian and the Workspace/Full Access write sequence passed. |
| Project presentation | Decodex displayed both Projects and four completed Works. Read-only native Project and thread calls verified identities and membership without inference. Official Codex desktop Project presentation remains unobserved. |
| Saved user data and cleanup | Normal replacement and restarts preserved the measured core rows, held input dispositions, draft bytes and configuration. Test processes ended normally; temporary data, authentication copies, stages and Materials were removed after private evidence was saved. Recoverable app and data backups remain private. |

The final UI package passed 1025 tests with 1031 skipped and no unmatched selector. Its complete runs also reported cleanup markers in three unchanged tests; all three isolated controls passed without a marker. Their cause remains unknown. Twelve selected exact-artifact native regressions passed with 995 skipped and zero unmatched selectors on the recorded runtime-consumer baseline. Strict lint for 13 packages and formatting passed. The earlier 2924-test workspace receipt remains separate. No assertion, deadline or runner policy was weakened.

This is one bounded real-provider scenario, not general model-quality acceptance. Data readback does not certify every preference or window position. The user removed controlled lock-screen testing and declined another official login. No microphone audio was uploaded. That installed run did not qualify audible output or live provider voice. The later synthetic online checks below have their own limits. The old encrypted prepared-plaintext/Work-binding gaps remain unmeasured. Exact test identities, reusable fixture, source digests and reproducible commands remain available in the retained index after temporary products are removed.

### Synthetic online voice and audible playback

The separate `online_voice_acceptance` entry binds the ignored tests at source `4497c626c` to the unchanged installed service and selected native artifact. The final run used fresh product and native homes. Explicit preparation reached Ready, and actual CLI, Code Mode helper and search-helper bytes matched the retained identities. The production transport body was unchanged; only a test module was added.

Both pre-cutover online tests passed with 1023 skipped and no unmatched selector, retry or LEAK. Subscription dictation returned the expected synthetic words without changing Agent history. Native WebRTC returned final assistant-role text and nonzero decoded audio, and explicit Stop reached Ended. The final fixture had no open call, active Agent turn or Work. Strict lint passed for 13 packages and formatting passed. The [input generator](../../scripts/macos/prepare_voice_acceptance.py) and [test implementation](../../apps/decodex-client/src/composer/voice/native_voice_online_tests.rs) retain the reusable fixture; see the [entrypoint and prerequisites](../operations/commands-and-validation.md#synthetic-online-voice-acceptance).

The user separately heard an actual reply played through the current output route and reported low volume. The route used a virtual bridge. The test player used 0.5 and then 1.0 gain, while system volume and routing stayed unchanged. This observes audibility; it does not identify every downstream device or qualify broad loudness, intelligibility, echo cancellation or the installed UI's microphone-to-device-ADM path. No real microphone audio was saved or uploaded. One tested connection is not an entitlement guarantee for other accounts.

Temporary homes, credential copies, component copies and generated audio were removed after private domain/history records and digests were saved. One initial synthetic trial in the normal native home is confirmed archived, with its inactive history kept under native ownership. The final isolated run is separate proof. Official Codex Project presentation remains unobserved, and controlled lock-screen testing remains excluded. This follow-up needed no production voice repair, installation or release. It does not explain earlier complete-suite cleanup markers.

### Qualified native and presentation limits

The native backend comes from model catalog metadata plus configuration. The matrix uses V2 `gpt-5.6-sol` and V1 `gpt-5.6-luna` at Medium. Disabling a V2 feature alone does not select V1. V2 native completion can wake an idle owner; V1 requires the native wait tool for required Results. These are synthetic provider decisions, not a measurement of live model autonomy or Ultra.

Work attribution uses an exact direct native call, verified input delivery or prepared native task identity joined with one unique parent activity. V2 canonical child history omits inbound Agent messages. Visible input can prove the exact prompt and receiving turn. Native task-name recovery proves the route through parent metadata, root turn and activity, not encrypted prompt content. Unnamed, missing or ambiguous assignment evidence stays Unknown without duplicate execution. Script text, output text or timing cannot replace native identity. V2 remains direct-only by default; qualification explicitly sets native `multi_agent_v2.non_code_mode_only=false`. Decodex does not change that policy.

Conversation permission changes apply through native thread settings. Defaults apply to newly created conversations, and native children inherit their parent settings. Active turns and already-pending human approvals keep native ownership. Global Guardian now controls optional review records only; it does not override a conversation reviewer. Reviewer selection alone never grants Full Access. Private details retain verified native assistant output and item-free terminal metadata only. They exclude raw reasoning frames and do not enter parent canonical history, complete Work or replay actions. Exact action Review association is unavailable in this runtime and remains explicit. Optional records are limited to 128 at 64 KiB each, with 32 short overview previews; reconnect gaps remain visible. After a completed review, history recovery examines up to 32 same-directory private candidates and five turns each, verifying the parent before retention. The selected runtime cannot subscribe to raw events on resume.

Agent/Material scope precedes SQL page limits. Work/evidence views keep at most 100 records per category and expose additional retained data. Selected evidence uses digest-checked 8 KiB pages up to 32 MiB. Work association does not move the native conversation to another execution directory or create another sandbox. Pause does not roll back existing native actions.

The synthetic cohorts do not establish installed-app, live-account, general model-quality, audible-quality or public release acceptance. The controlled real-provider acceptance above has only its stated scope. Native provenance and local guards do not prove semantic correctness. Keep these limits when reusing qualification after cache or run-directory cleanup.

## Assistant lifecycle boundary

The Assistant extension reuses the selected Codex runtime. Its opt-in `installed_assistant_renews_fresh_contexts_with_original_dialogue_and_isolated_memory` fixture uses an explicit binary with an isolated native home and loopback Responses provider. It verifies three successive clean contexts, recent original dialogue across context boundaries, no fork ancestry, one model request per user turn and no native Memory injection in successor contexts. An unrelated control retains native memory settings. The [earlier qualification](https://github.com/acg-box/decodex/blob/562371054960947e2e973c425047a17907aa0577/automations/upstream/qualification.json#retained_consumers) identifies that fixture execution and its artifact separately from the original Assistant delivery. Read the current qualification for the tests selected for each later runtime; a retained fixture is not a claim that it ran in every batch. This test does not qualify a live provider or long-duration conversation quality.

SQLite tests cover independent team membership and wakes, archive cancellation, exact delegated creation and linked authority, pending input, immutable native-context receipts and queued/unknown external imports across reopen. The desktop transition test covers drafts, loaded history, reading state, old native source IDs and pagination cursor rebasing. RAGFlow's loopback HTTP fixture checks explicit Memory/Agent/user scopes and rejects nonzero business codes even with HTTP 200. HTTP Memory setup fixtures cover default-model selection, recovery after a lost creation reply, origin-bound private credentials and missing-model failure without publishing a Memory credential. An idle Assistant setup fixture confirms atomic personal initialization and no fabricated first user message. The first-message fixture checks displayed model and effort, normal permission and speed defaults, and preservation of the previous Agent and draft. Shared component UI fixtures check installed readback, busy controls, disclosure and inline feedback. A queued extraction response is not proof that the memory is searchable.

Managed-service fixtures check unavailable engine or Compose prerequisites without storage changes, image pulls or service startup. They also check loopback-only API exposure, absence of a model runtime and model volume, custom endpoint paths and model names, loopback host translation, private installation receipts and an Uninstall command scoped to the owned project without volume removal. Model fixtures check independent Base URLs and keys even when model IDs match, both verifications before provider updates, failure without receipt replacement, retained embedding instance identity, and rejection of indexed embedding changes. The model editor checks a shared Base URL and key with separate model IDs, blank saved-key fields, endpoint-bound key retention, required-field gating, input-driven updates, explicit URL validation, source invalidation and draft preservation. Status-light fixtures distinguish installed, disabled, ready, working and failed components. The service read checks the public API without credentials or model work. These checks use in-process and command fixtures, not real Docker images. Actual acceptance must separately verify the nightly version, native verification against a controlled compatible API, automatic Memory configuration, rejection of invalid credentials without replacing saved configuration, a synthetic scoped write/search, retained model settings and data across Update, Uninstall and reinstall, and the installed App controls.

Automatic-memory fixtures check that new ordinary Agent contexts receive neither Assistant tools nor RAGFlow instructions, and that another Agent cannot invoke the Assistant back end. Recall fixtures keep current user input unchanged, use native untrusted additionalContext, omit recalled context on capacity retries and credential-bearing input, and continue when the optional service is unavailable. HTTP tests check the exact Memory, Assistant and user scope. Recall projection tests preserve source identifiers, bound Unicode text and exclude vectors and recognized credentials.

Completed-dialogue tests exclude reasoning, tool results and intermediate commentary. Database tests prevent automatic relearning of a forget turn and duplicate learning of an explicit remember turn. The selected-native fixture also checks role-specific context and unavailable recall in the actual model request without an additional inference call. These tests qualify the integration and failure behavior; they do not establish long-term memory quality or a successful live extraction.

For installed acceptance, use the complete signed desktop and the normal local service. Open the fixed Assistant and create independent Chats with and without a selected folder. Check the project case separately. For a newly allocated folder, compare native `thread.cwd` with `pwd -P` from a completed turn. For an adopted thread, compare its exact native ID, original directory and prior history before and after adoption. Start a real Work, attach a second client and close one client. Identify the same native turn at completion and check its command exit status. For folder repair, read the same thread after selecting its replacement directory. A missing or moving path requires a separate observation from a change to the new-chat configuration.

These source and selected-native checks do not establish a real RAGFlow deployment, extraction quality, machine sleep behavior or installed desktop visual acceptance. See [Assistant lifecycle](../decisions/assistant-lifecycle.md) and [commands](../operations/commands-and-validation.md) for owners and repeatable checks. The earlier qualification records above retain their own artifacts and counts.
