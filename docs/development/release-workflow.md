# Release workflow

Parent index: [Development Documentation](INDEX.md)

## Purpose

Define the build, test, packaging, installation, verification, and GitHub release workflow for the Warlock Toolchain.

## Overview

The [0.8 bundle](../../README.md#tools) contains four commands. Arcana includes the Lexicon language adapters. Pitlord, Archivist (`scribe`) and `warlock-mcp` ship alongside it. Build the optional `warlock` CLI and `warlock-ui` separately. The 0.7.3 bundle contains Lexicon, Arcana, Pitlord, Scribe and Warlock MCP.

Grimoire, its MCP/discovery runtime, its skill, Lodestone, and the retired legacy Go Lexicon engine/adapters are not active release inputs.

## Requirements

A complete source build expects:

- Python 3.12 or newer;
- Go 1.26 or newer for `lexicon/adapters/go-semantic/`;
- Rust 1.90 or newer;
- .NET 8 SDK (for `lexicon/adapters/csharp/`);
- Node.js 22 (for `lexicon/adapters/typescript/`).

Use `py -3` instead of `python` when that is the configured Windows launcher.

## CPU bounds

The root workflow defaults to one worker across Go and Cargo:

```bash
python scripts/workflow.py test
python scripts/workflow.py build --version 0.8.0 --jobs 1
python scripts/workflow.py release --version 0.8.0 --output dist
```

Increase concurrency only deliberately:

```bash
python scripts/workflow.py test --jobs 2
python scripts/workflow.py release --version 1.2.3 --jobs 2
```

`build` also accepts repeatable component selectors:

```bash
python scripts/workflow.py build --version dev --component arcana
python scripts/workflow.py build --version dev --component arcana --component pitlord
```

Select `arcana`, `pitlord`, `scribe` or `warlock-mcp`. Omit selectors to build the full bundle. Build `warlock` and `warlock-ui` separately with Cargo.

## Tests

`python scripts/workflow.py test` checks repository policy and documentation, exercises external helpers and runs the adapter, Arcana, Pitlord, Archivist and Warlock client test suites. Use `--jobs 1` on constrained machines.

The deterministic packaging/install smoke suite is:

```bash
python scripts/workflow.py smoke
python scripts/test_workflow.py
```

It verifies component selection, archive layout, checksums, adapter installation, version validation, protocol capability checks, and concurrency bounds. The Windows bundle fixture uses Windows executable names for both packaging and installation on every runner.

## Pull request checks

[`ci.yml`](../../.github/workflows/ci.yml) runs four independent platform jobs on every pull request and push to `main`. Each job runs the packaging smoke tests and `test --components-only`. A separate Linux [self-review](warlock-self-review.md) builds one candidate bundle for both revisions and smoke-tests its packaged C# adapter against a restored SDK project, asserting real `analysis_mode=msbuild` output so a missing Roslyn `BuildHost-*` runtime directory cannot ship silently. Documentation and [pinned architecture checks](architecture-verification.md#workflow-integration) run separately. Local `test` and `release` retain the repository policy and documentation checks. The release build step uses the runner temp directory for `TEMP` and `TMP` so Windows test fixtures stay within path-length limits. A failure on one platform leaves the other jobs running.

Linux checks formatting with rustfmt. All four platform jobs run Clippy across all targets and fail on warnings. Both checks cover the root workspace and the standalone Rust adapter. See the [local verification commands](../../CONTRIBUTING.md#verification-before-submitting-a-pull-request). On pull requests, dependency review checks newly introduced dependencies for high and critical vulnerabilities.

| Platform | GitHub runner | Workers | Timeout |
| --- | --- | ---: | ---: |
| Linux x86-64 | `ubuntu-latest` | 4 | 25 min |
| Windows x86-64 | `windows-latest` | 4 | 25 min |
| macOS Apple Silicon | `macos-15` | 3 | 25 min |
| macOS Intel | `macos-15-intel` | 4 | 40 min |

See [Contributing](../../CONTRIBUTING.md#verification-before-submitting-a-pull-request) for the local commands. The [release workflow](#github-release-workflow) builds the actual bundles and tests the extracted macOS binaries on each architecture.

## Build layout

A complete build produces:

```text
build/
  VERSION
  bin/
    arcana(.exe)
    pitlord(.exe)
    warlock-mcp(.exe)
    scribe(.exe)
  share/man/man1/
    <one .1 file per built command>
  adapters/
    <Lexicon runtime adapters>
  skills/
    lexicon-arcana/
      SKILL.md
```

The build sets `ARCANA_RELEASE_VERSION`, `PITLORD_VERSION`, `SCRIBE_VERSION` and `WARLOCK_MCP_VERSION` for the corresponding binary. Each defaults to its Cargo package version. The MCP handshake reports the catalog version.

Build and release directories carry a local `.warlock-generated` marker. Repeated runs replace only unchanged output created at that path. Modified, unrecognized or linked directories are refused. Choose a fresh output path or move the existing directory aside to preserve its contents. An interrupted build can be retried when its recorded partial output remains unchanged.

The workflow checks `arcana.query.v1` capabilities and the managed lifecycle on a temporary Rust repository. Initialization must produce a complete pair. A no-op reuses that pair and an edit updates it. These checks run with the packaged adapters and the single Arcana command.

## Local installation

Install the combined build from the repository root.

```bash
python scripts/workflow.py install --source build --bin-dir /path/on/your/PATH
```

Install a single product:

```bash
python scripts/workflow.py install --source build --bin-dir /path/on/your/PATH --component arcana
```

The workflow uses the same installer as `python scripts/install.py --source build`. On every platform it installs the selected [manual pages](../reference/installation.md#manual-pages) by default. Use `--man-dir <DIR>` to choose their destination or `--skip-man` to omit them.

Selecting Arcana installs the adapter tree and the production `lexicon-arcana` skill. The default skill roots are `~/.agents/skills` and `~/.hermes/skills`. Use repeatable `--skills-dir` options or pass `--skip-skills`. Configure clients with an authorized checkout. See [Warlock MCP setup](../reference/warlock-mcp.md).

## Release packaging

```bash
python scripts/workflow.py release --version 1.2.3 --output dist
```

The combined archive includes every command in the [build layout](#build-layout), Lexicon’s adapter runtimes and the agent skill.

The release directory contains:

```text
dist/1.2.3/
  arcana-1.2.3-<platform>-<arch>.zip
  pitlord-1.2.3-<platform>-<arch>.zip
  warlock-bundle-1.2.3-<platform>-<arch>.zip
  release-manifest.json
  SHA256SUMS.txt
```

The combined bundle contains:

```text
bin/
adapters/
skills/
  lexicon-arcana/
    SKILL.md
install.py
VERSION
LICENSE.md
LICENSING.md
THIRD_PARTY_NOTICES.md
```

Archives use sorted entries and fixed timestamps for deterministic packaging. Local release commands create files only; they do not publish, tag, or push.

## GitHub release workflow

`.github/workflows/release.yml` builds combined bundles on version tags or manual dispatch (default `0.8.0`). The matrix runs natively on Windows and Linux x86-64, macOS Apple Silicon (`darwin-aarch64`), and macOS Intel (`darwin-x86_64`). It checks out only this repository, installs Go 1.26 (for `lexicon/adapters/go-semantic/`), .NET 8 SDK (for `lexicon/adapters/csharp/`), Node 22 (for `lexicon/adapters/typescript/`), and Rust (for the bundled executables), runs the same root release workflow, and uploads `warlock-bundle-*` artifacts.

Each release job runs the MCP stdio contract fixture, installs the combined ZIP into a temporary directory, checks bundled command versions, runs `warlock-mcp doctor` on the installed bundle and compares the installed skill with the source. The macOS jobs also run the extracted binaries directly. Historical artifact builds check `scribe` and `warlock-mcp` when present. The publish job attaches four ZIPs and a combined SHA-256 manifest to the GitHub release.

### Distribution manifests and Hermes pin

`scripts/sync_distribution.py` deterministically renders the package-manager manifests from a release `SHA256SUMS.txt` (failing closed when any of the four required targets is missing or malformed) and can re-pin the Hermes plugin:

```bash
python scripts/sync_distribution.py --version 0.8.0 --checksums dist/SHA256SUMS.txt [--check]
python scripts/sync_distribution.py --version 0.8.0 --checksums dist/SHA256SUMS.txt --sync-hermes --hermes-plugin-version auto
```

The 0.7.3 manifests list five commands. They exclude the unified CLI, desktop app and Cerberus. The 0.8 manifests also drop the standalone Lexicon executable.

It writes `packaging/homebrew/warlock-toolchain.rb` (macOS arm/intel + Linux x86-64, `libexec` layout keeping `bin`/`adapters` co-located), `packaging/scoop/warlock-toolchain.json`, and `packaging/winget/Lokee86.WarlockToolchain.yaml` (manifest 1.6 singleton). `--check` verifies committed manifests without writing and exits 1 on drift. `--sync-hermes` updates `WARLOCK_VERSION` in `integrations/hermes/launch.py` and `tests/test_hermes_warlock.py`, refreshes the pinned `v<version>`/`warlock-mcp <version>` strings in the Hermes README, and optionally bumps the plugin `"version"` in `integrations/hermes/plugin.json` and the README.

Only `--sync-hermes` updates the [Hermes release file](../../packaging/hermes/release.json), which supplies the pinned version and all four archive digests to CI. Package-only refreshes leave that file and the installed launcher pin alone. Use `--sync-hermes --hermes-plugin-version auto` to increment the plugin patch number once when the stable bundle advances. Repeating a release preserves the plugin version. Automatic sync rejects a downgrade. Pass an exact plugin version instead for a deliberate version choice, or omit the plugin option for a bundle-only edit. Repeat the sync command with `--check` to verify all files without writing.

The `publish` job in `release.yml` checks out `scripts/`, runs `sync_distribution.py --version <VER> --checksums dist/SHA256SUMS.txt --out-dir dist/packaging`, zips the result as `warlock-packaging-<VERSION>.zip`, and uploads it with the four platform ZIPs and `SHA256SUMS.txt`. The stable release sync updates the checked-in manifests after publication. Both `v0.7.2-rc1` and `v0.7.2.rc1` are prereleases and skip the automatic sync. Re-uploading a release replaces its assets.

### Post-release distribution sync

After a stable release, `sync-distribution` checks out `main`, downloads the published checksums and runs the automatic sync and read-only check above. When files change, the job pushes `chore/sync-distribution-<tag>` and opens or reuses a Warlock PR through `scripts/open_sync_pr.py`. The branch updates the `packaging/` manifests, `packaging/hermes/release.json`, `integrations/hermes/launch.py`, `integrations/hermes/plugin.json`, `integrations/hermes/README.md` and `tests/test_hermes_warlock.py`. Review that file list before merging. The optional unified `warlock` CLI and GUI stay separate source builds, and Cerberus is not a release package input; the generated manifests exclude them (including the `warlock` entry removed for the 0.7.2 re-cut). A retry reuses an identical branch. Inspect any different existing branch before reconciling it, as the job refuses to overwrite it.

The sync job requests `contents: write` and `pull-requests: write` and sets `GH_TOKEN` for `scripts/open_sync_pr.py` to `secrets.WARLOCK_RELEASE_TOKEN || github.token`. The built-in token needs **Settings → Actions → General → Allow GitHub Actions to create and approve pull requests**; without that repository setting GitHub rejects `gh pr create` even when the job declares `pull-requests: write`. Alternatively set the `WARLOCK_RELEASE_TOKEN` Actions secret to a credential with read access to Warlock and permission to create pull requests. A dedicated credential also lets the opened PR trigger CI. The checkout still uses the built-in token for the branch push. A successful asset upload alone does not update the checked-in pins.

If PR creation is denied, the job fails after the branch push and writes the comparison link and the exact manual `gh pr create` command to the job summary. The pushed branch remains available for review. After reviewing the diff, open or reuse the PR without republishing artifacts by running the same script locally with an authenticated `gh` CLI (`gh auth login` or `GH_TOKEN`):

```bash
python scripts/open_sync_pr.py --tag v0.8.0
```

The script reuses an existing open PR for the branch, or creates the PR against `main` when none exists. Alternatively run the `gh pr create` command from the job summary. After fixing the repository setting or `WARLOCK_RELEASE_TOKEN`, re-run the failed `sync-distribution` job instead of rebuilding or republishing the release; the retry reuses an identical branch and opens the PR. Do not dispatch a new release run or republish artifacts just to retry manifest sync.

After merge, the [Hermes catalogue handoff](hermes-plugin.md#catalogue-submission) runs on `main` after the platform tests pass. The upstream project reviews the separate submission.

`install.sh` (POSIX) and `install.ps1` (PowerShell) are the one-command installers: OS/arch detection, bundle + `SHA256SUMS.txt` download, fail-closed SHA-256 verification, extraction, and `install.py` forwarding (`--bin-dir`, `--adapters-dir`, `--component`, `--skip-skills`). They support `--version`/`latest`, `--repo`, `--base-url` (mirrors and tests), and `--dry-run`. `scripts/test_distribution.py` covers manifest rendering, `--check` drift detection, `--sync-hermes`, and live local-HTTP installer runs including checksum-tamper failures.

### Build provenance and optional signing

The `publish` job runs `actions/attest-build-provenance` over every `dist/*.zip` before the GitHub Release upload, so each published bundle carries a verifiable build-provenance attestation. Consumers verify an artifact with:

```bash
gh attestation verify warlock-bundle-<VERSION>-<TARGET>.zip --repo Lokee86/warlock-toolchain
```

The `build` job includes conditional signing hooks that run after packaging and before the bundle upload. When the corresponding repository secrets are not configured, each hook prints a `::notice::` and publishes the unsigned bundle — no job failure:

- **macOS (`macos-15`, `macos-15-intel`):** set `MACOS_CERT_P12` (base64 `.p12`), `MACOS_CERT_PASSWORD`, and `MACOS_SIGN_IDENTITY` to import the certificate into an ephemeral keychain and `codesign --options runtime --timestamp` every Mach-O file under `bin/` and `adapters/`. When `APPLE_ID`, `APPLE_TEAM_ID`, and `APPLE_APP_PASSWORD` are also set, the re-zipped bundle is submitted via `xcrun notarytool ... --wait`.
- **Windows (`windows-latest`):** set `WINDOWS_CERT_PFX` (base64 `.pfx`) and `WINDOWS_CERT_PASSWORD` to `signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256` every `.exe` under `bin/` and `adapters/` (locating `signtool.exe` via PATH or the Windows Kits `10/bin/*/x64` directory), then re-zip.

Signed bundles replace their ZIP in place before smoke tests and artifact upload, so attestations and `SHA256SUMS.txt` always describe the final signed bytes.

Set the optional `artifact_tag` input to build from an existing version tag without publishing.

```bash
gh workflow run release.yml -f artifact_tag=v0.4.0
```

GitHub releases are titled `Warlock Toolchain <version>`.

## Hermes plugin verification

The `hermes-plugin.yml` workflow verifies the pinned Warlock archive digest from `packaging/hermes/release.json` on Windows and Linux x86-64, Apple Silicon, and Intel Mac. The smoke suite exercises the bundled stdio server in stock Hermes and tests form approval. The catalogue validator runs on Linux. [Hermes Warlock plugin](hermes-plugin.md)

`scripts/test_distribution.py` additionally verifies that the committed `packaging/` manifests byte-for-byte match the `sync_distribution.manifests()` renderer at the version and SHA-256 digests extracted from the committed manifests themselves, so release bumps do not require manual test edits. It also covers `scripts/open_sync_pr.py` PR reuse, creation, permission-failure fallback output, and the `release.yml` sync PR wiring.

## Release verification

Before publishing, inspect `release-manifest.json` and verify `SHA256SUMS.txt`. Run the four [version probes](../reference/installation.md#verify-the-installation). Verify that `skills/lexicon-arcana/SKILL.md` matches the installed copy. In a disposable checkout, initialize Arcana, run a bounded query, edit a file and scan again. Verify that lookups and graph queries refer to the same new generation. Test the platform-specific helper runtimes before release.

## Code map

| Release concern | Primary implementation | Related tests or gates |
| --- | --- | --- |
| Root workflow | `scripts/workflow.py` | `scripts/test_workflow.py` |
| Bundle installer | `scripts/install.py` | workflow smoke checks |
| One-command installers and package manifests | `install.sh`, `install.ps1`, `scripts/sync_distribution.py`, `packaging/` | `scripts/test_distribution.py` |
| Pull request checks | [.github/workflows/ci.yml](../../.github/workflows/ci.yml) | Root smoke and component tests on all four release targets |
| GitHub release and post-release distribution sync | [.github/workflows/release.yml](../../.github/workflows/release.yml) (`publish`, `sync-distribution` jobs), `scripts/open_sync_pr.py` | release tag; `chore/sync-distribution-<tag>` PR; `scripts/test_distribution.py` |
| Provenance attestations and optional macOS/Windows signing | [.github/workflows/release.yml](../../.github/workflows/release.yml) (`publish` attest step, `build` signing hooks) | `gh attestation verify` on published bundles |
| Repository policy/docs | [tools/pitlord](../../tools/pitlord), `scripts/check_docs.py` | root test workflow |
| Bundle and adapter packaging | `scripts/workflow.py` | `scripts/test_workflow.py` |
| Arcana artifact/protocol | `arcana/Cargo.toml`, `arcana/build.rs`, `arcana/src/` | Cargo tests and protocol capability check |

## Related docs

- [Installation](../reference/installation.md)
- [Component architecture](../architecture/components.md)
- [ADR 0006](../decisions/0006-retire-grimoire-lead-with-lexicon-arcana.md)
- [Lexicon release packaging](../../lexicon/docs/RELEASE_PACKAGING.md)

## Notes

The shared workflow composes independently owned artifacts. It does not restore Grimoire runtime behavior or redefine Lexicon/Arcana internal contracts.
