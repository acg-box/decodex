<div align="center">

# Decodex

A local macOS workspace for conversations, accounts and ongoing work with Codex.

[![License](https://img.shields.io/badge/License-GPLv3%20or%20later-blue.svg)](LICENSE)

[Quick start](#quick-start) · [Conversations and Work](#conversations-and-work) · [Development](#development)

</div>

## Quick Start

<a id="start-here"></a>

Use **New chat** to talk to Codex. Open **Assistant** for personal follow-up.
A Project can group conversations and designate one Agent as its lead. Each Agent
keeps its own native conversation. Only the selected Assistant can use personal
RAGFlow Memory.

Use **Save response as Work** when an answer needs a decision, evidence or a
later check. A Work record can refer to another result or require a specific
decision before work can proceed. The Agent graph shows who worked together.
Work inputs show which conclusions depend on each other.

- [OpenWiki quickstart](openwiki/quickstart.md)
- [Product direction](openwiki/decisions/product-direction.md)
- [Projects, Agents and Work](openwiki/decisions/project-agent-work.md)
- [Accounts and routing](openwiki/operations/accounts-and-routing.md)
- [Conversation recovery](openwiki/workflows/conversations-and-recovery.md)

## Conversations and Work

<a id="usage"></a>

### Working with Agent

The macOS client and CLI use the same local service. Use the CLI to check
current work, find decisions, and inspect results that need a later review.

```sh
decodex agent status
decodex agent work --filter decision
decodex agent work --filter due
decodex agent work --id WORK_ID
decodex agent start --root-id personal-agent --model MODEL --effort high --cwd /absolute/project --read-only "Coordinate this goal"
decodex agent send --root-id personal-agent "Report the remaining decisions"
decodex agent ingest --work-id WORK_ID --source-event-id SOURCE_EVENT_ID "Automation result"
decodex agent request --event-id EVENT_ID
```

Use a stable source event ID for automation results. Repeated delivery of the same
event does not create another inbox item. Check an uncertain dispatch before you
retry it. Answer a Work question in the corresponding review. Native execution
approval requires a separate response to the exact pending request.
See [Agent coordination](openwiki/architecture/chief-coordination.md).

### Reset Cards

In Accounts, open an account's menu and select **Reset Cards**. Choose a card and
confirm **use 1 card**. The service records the request before redemption and
restores its status after restart. **Refresh** only reads status. An uncertain
result blocks another redemption; it does not cause an automatic retry.

The explicit `decodex reset-card list`, `use`, and `status` commands share this
service. See [Reset Card operation](openwiki/operations/reset-cards.md).

## Development

Use `cargo make lint` to apply automatic fixes and `cargo make fmt` to format the source.

Run `cargo make check-deps` to check Rust dependencies with `cargo-machete` and
`cargo-deny` and to audit the npm lockfile without running install scripts.

`rust-toolchain.toml` selects the stable Rust toolchain. Rust formatting uses
the unversioned nightly channel through the repository formatting tasks.

Use the site versions in `site/.nvmrc` and `site/package.json`. Run
`cargo make prepare-node` after checkout or a site lockfile change. Run
`cargo make check` for local work. It verifies the lockfile before it builds
and checks the site. Run `cargo make check-full` to include installation
and the online dependency audits. The automation checks retain their audits.

```sh
python3 scripts/vnext/local_database_gate.py
python3 -m unittest tests/scripts/test_vnext_architecture.py
cargo test -p decodex-database --all-targets
cargo test -p decodex-cli --all-targets
DECODEX_APP_SIGN_IDENTITY="4EBCADF6B4D513E45CE33EC6934C08DBB0F03D7F" \
DECODEX_APP_SIGN_TEAM_IDENTIFIER="4N949UKQ55" \
  scripts/macos/test_decodex_app_stage.sh
cargo make check
```

Run these checks locally. Only an annotated `vX.Y.Z` tag on a commit from
`main` starts the [Release workflow](.github/workflows/release.yml). It publishes
a signed and notarized Apple Silicon ZIP with the CLI inside the app and a
SHA-256 checksum. Download updates from GitHub Releases.

The active vNext CLI
does not provide repository commit, landing, or Git-hook commands. Use the reviewed
Git/GitHub workflow for those actions, with exact base/head object IDs and authoritative
merge readback where required.

Use a full Xcode installation to build and package the macOS client. The packaging
scripts use the developer directory selected by `xcode-select`. Set `DEVELOPER_DIR`
to use a different installation for a build.

See [Commands and validation](openwiki/operations/commands-and-validation.md)
for the current checks.

### Current architecture

- `decodex serve` is the sole product-state and side-effect owner. The same `decodex`
  executable also provides the short-lived CLI commands.
- A bundled SQLite database at `~/.decodex/server/decodex.sqlite3` is the only normal
  product store.
- `packages/decodex-database/` owns the current schema, verification, storage APIs, transfer tooling, and
  restart tests.
- Account credentials are stored in a narrow owner-private SQLite table. They are
  available only to the service credential adapter and never enter protocol output.
- Codex app-server remains the provider runtime. Agent threads share a retained,
  account-bound process. The service owns its lifecycle and correlated event stream;
  one worker finishing does not terminate peer threads. Ordinary Conversations retain
  their existing RuntimeSession account and thread bindings.
- The desktop client and ordinary CLI commands connect to the service over a Unix
  WebSocket as the same OS user. The service owns the product database and credentials.
- The macOS client uses the AppKit backend of Longbridge Native Shell (NSH).
  One `decodex-client` process owns the workspace and the menu bar.
  `Decodex.app` includes the signed `Contents/Helpers/decodex` service for local profiles.
  NSH renders the interface. The native library handles microphone access, dictation and updates.
- The desktop client first tries to connect to the local service. If the endpoint is
  unavailable, the bundled app can start `Contents/Helpers/decodex serve` as an
  independent process. An explicit `DECODEX_CLIENT_PROFILE` requires a running service.
  If the protocol versions differ, restart the service with the matching build.
- The app installer links `~/.local/bin/decodex` to the bundled helper.
  The standalone local-service installer instead places one regular `decodex` executable at
  that path for pure CLI and LaunchAgent operation. These installation modes are mutually
  exclusive; neither installer adds coexistence machinery. Running `decodex` without a
  subcommand displays help, and serving is always explicit.
- **Show Decodex in the menu bar** is a local macOS preference. **Launch at login**
  uses the macOS login item for Decodex. Closing the main window hides Decodex.
  **Quit Decodex** disconnects the client.
  The local service continues active turns and retains pending approvals. Reopening the app
  attaches to the same service and loads current progress.

### Local data

The app and service require the same local protocol version. The service opens
only the current [SQLite schema](packages/decodex-database/schema.sql). To retain accounts when
preparing an existing store for the new Work records, follow the
[offline copy procedure](openwiki/operations/local-database.md) before launch.

<a id="workspace-posture"></a>

### Project Layout

- `packages/decodex-database/`: SQLite authority and one-shot account transfer.
- `packages/decodex-core/`: mechanism-neutral domain types and fixed local paths.
- `packages/decodex-codex/`: Codex app-server contracts.
- `packages/decodex-runtime/`: service composition and Conversation orchestration.
- `packages/decodex-protocol/`: bounded same-UID protocol.
- `packages/decodex-account-login/` and `packages/decodex-webrtc-build/`:
  account login and native build support.
- `apps/decodex-components/` and `apps/decodex-pro-bridge/`:
  Codex package management and the browser research bridge.
- `apps/decodex-publisher/` and `apps/radar/`: publication and automation tools.
- `apps/decodex-cli/`: the `decodex` composition root, explicit service command, diagnostics,
  and product command client.
- `apps/decodex-client/`: the Rust client for macOS and the packaging source for `Decodex.app`.
- `openwiki/`: current product, architecture, operations, and evidence authority.

<a id="appreciation"></a>
<a id="additional-acknowledgements"></a>

## Acknowledgements

Decodex uses [Codex](https://github.com/openai/codex) for conversations. See the [third-party licenses](assets/licenses/) for the components distributed with the app.

## Support Me

If you find this project helpful and would like to support its development, you can buy me a coffee!

Your support is greatly appreciated and motivates me to keep improving this project.

- **Fiat**
    - [Ko-fi](https://ko-fi.com/hack_ink)
    - [Afdian](https://afdian.com/a/hack_ink)
- **Crypto**
    - **Bitcoin**
        - `bc1pedlrf67ss52md29qqkzr2avma6ghyrt4jx9ecp9457qsl75x247sqcp43c`
    - **Ethereum**
        - `0x3e25247CfF03F99a7D83b28F207112234feE73a6`
    - **Polkadot**
        - `156HGo9setPcU2qhFMVWLkcmtCEGySLwNqa3DaEiYSWtte4Y`

Thank you for your support!

---

<div align="right">

### License

<sup>Licensed under [GPL-3.0-or-later](LICENSE).</sup>

</div>
