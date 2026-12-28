# Release workflow

Parent index: [Development Documentation](INDEX.md)

## Purpose

Define the build, test, packaging, installation, verification, and GitHub release workflow for the Warlock Toolchain.

## Overview

The shared workflow builds the five [Warlock v0.7.0 tools](../../README.md#tools) plus the unified `warlock` command: Lexicon and its external adapter runtimes (`go-semantic`, `csharp`, `typescript`), Arcana, Pitlord, Archivist (`scribe`), Warlock MCP and the unified `warlock` CLI. All six executables report the requested bundle version. The [desktop app](../reference/warlock-manual.md#optional-native-gui-warlock-ui) builds separately.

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
python scripts/workflow.py build --version 0.7.0-dev
python scripts/workflow.py release --version 0.7.0 --output dist
```

Increase concurrency only deliberately:

```bash
python scripts/workflow.py test --jobs 2
python scripts/workflow.py release --version 1.2.3 --jobs 2
```

`build` also accepts repeatable component selectors:

```bash
python scripts/workflow.py build --version dev --component lexicon
python scripts/workflow.py build --version dev --component arcana
python scripts/workflow.py build --version dev --component lexicon --component arcana
```

Select `lexicon`, `arcana`, `pitlord`, `scribe`, `warlock-mcp` or `warlock`. Omit selectors to build the full bundle.

## Tests

`python scripts/workflow.py test` checks the repository Pitlord policy and documentation, then tests the Go semantic helper and the C# and TypeScript adapters. It runs locked Cargo tests for Lexicon, Lexicon CLI, the standalone Rust adapter, Arcana, Archivist, Pitlord, Warlock operations, and Warlock MCP. Build Pitlord first with `cargo build --locked -p pitlord-cli`.

The deterministic packaging/install smoke suite is:

```bash
python scripts/workflow.py smoke
python scripts/test_workflow.py
```

It verifies component selection, archive layout, checksums, adapter installation, version validation, protocol capability checks, and concurrency bounds. The Windows bundle fixture uses Windows executable names for both packaging and installation on every runner.

## Pull request checks

[`ci.yml`](../../.github/workflows/ci.yml) runs four independent platform jobs on every pull request and push to `main`. Each job runs the packaging smoke tests and `test --components-only`. A separate Linux [self-review](warlock-self-review.md) builds one candidate bundle for both revisions and smoke-tests its packaged C# adapter against a restored SDK project, asserting real `analysis_mode=msbuild` output so a missing Roslyn `BuildHost-*` runtime directory cannot ship silently. Documentation and [pinned architecture checks](architecture-verification.md#workflow-integration) run separately. Local `test` and `release` retain the repository policy and documentation checks. A failure on one platform leaves the other jobs running.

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
  bin/
    lexicon(.exe)
    arcana(.exe)
    pitlord(.exe)
    warlock-mcp(.exe)
    scribe(.exe)
    warlock(.exe)
  share/man/man1/
    <one .1 file per built command>
  adapters/
    <Lexicon runtime adapters>
  skills/
    lexicon-arcana/
      SKILL.md
```

The build sets `LEXICON_VERSION`, `ARCANA_RELEASE_VERSION`, `PITLORD_VERSION`, `SCRIBE_VERSION`, `WARLOCK_MCP_VERSION` and `WARLOCK_VERSION` for the corresponding binary. Each defaults to its Cargo package version. The MCP handshake reports the catalog version.

After Arcana is built, the workflow creates a minimal temporary snapshot and requires compatible `arcana.query.v1` capability negotiation. Combined builds also run the built Lexicon on a temporary Rust repository, require a snapshot with a dependency index, and require the built Arcana to sync that snapshot and publish the same snapshot ID.

## Local installation

Install the combined build from the repository root.

```bash
python scripts/workflow.py install --source build --bin-dir /path/on/your/PATH
```

Install a single product:

```bash
python scripts/workflow.py install --source build --bin-dir /path/on/your/PATH --component lexicon
python scripts/workflow.py install --source build --bin-dir /path/on/your/PATH --component arcana
```

The workflow uses the same installer as `python scripts/install.py --source build`. It installs the selected [manual pages](../reference/installation.md#manual-pages) by default on all platforms. Use `--man-dir <DIR>` to choose their destination or `--skip-man` to omit them.

Selecting Lexicon also installs its runtime adapter tree. When Lexicon and Arcana are installed together, the installer writes the production `lexicon-arcana` skill to `~/.agents/skills` and `~/.hermes/skills` by default. Use repeatable `--skills-dir` options to choose other roots or `--skip-skills` to omit it. Installing only one component does not install the combined skill. The default install includes `scribe`, `warlock-mcp` and `warlock` when present. Configure the client with the executable path and an authorized checkout. [Warlock MCP setup](../reference/warlock-mcp.md)

## Release packaging

```bash
python scripts/workflow.py release --version 1.2.3 --output dist
```

The combined archive includes every command in the [build layout](#build-layout), Lexicon’s adapter runtimes and the agent skill.

The release directory contains:

```text
dist/1.2.3/
  lexicon-1.2.3-<platform>-<arch>.zip
  arcana-1.2.3-<platform>-<arch>.zip
  pitlord-1.2.3-<platform>-<arch>.zip
  lexicon-arcana-bundle-1.2.3-<platform>-<arch>.zip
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

`.github/workflows/release.yml` builds combined bundles on version tags or manual dispatch (default `0.7.0`). The matrix runs natively on Windows and Linux x86-64, macOS Apple Silicon (`darwin-aarch64`), and macOS Intel (`darwin-x86_64`). It checks out only this repository, installs Go 1.26 (for `lexicon/adapters/go-semantic/`), .NET 8 SDK (for `lexicon/adapters/csharp/`), Node 22 (for `lexicon/adapters/typescript/`), and Rust (for all six executables), runs the same root release workflow, and uploads `lexicon-arcana-bundle-*` artifacts.

Each release job runs the MCP stdio contract fixture, installs the combined ZIP in a temporary directory, checks all six executable versions and compares the installed skill with the source. The macOS jobs also run the extracted binaries directly. Historical artifact builds check `scribe` and `warlock-mcp` when present. The publish job attaches four ZIPs and a combined SHA-256 manifest to the GitHub release.

### Distribution manifests and Hermes pin

`scripts/sync_distribution.py` deterministically renders the package-manager manifests from a release `SHA256SUMS.txt` (failing closed when any of the four required targets is missing or malformed) and can re-pin the Hermes plugin:

```bash
python scripts/sync_distribution.py --version 0.7.1 --checksums dist/SHA256SUMS.txt [--check]
python scripts/sync_distribution.py --version 0.7.1 --checksums dist/SHA256SUMS.txt --sync-hermes --hermes-plugin-version auto
```

It writes `packaging/homebrew/warlock-toolchain.rb` (macOS arm/intel + Linux x86-64, `libexec` layout keeping `bin`/`adapters` co-located), `packaging/scoop/warlock-toolchain.json`, and `packaging/winget/Lokee86.WarlockToolchain.yaml` (manifest 1.6 singleton). `bundle_tools` selects the executable set declared in those manifests: released bundles ship the five toolchain commands, while the unified `warlock` CLI and `warlock-ui` are source builds that never appear in manifests. The unified 0.8 line carries its own program contract on its release branch. `--check` verifies committed manifests without writing and exits 1 on drift. `--sync-hermes` updates `WARLOCK_VERSION` in `integrations/hermes/launch.py` and `tests/test_hermes_warlock.py`, refreshes the pinned `v<version>`/`warlock-mcp <version>` strings in the Hermes README, and optionally bumps the plugin `"version"` in `integrations/hermes/plugin.json` and the README.

Only `--sync-hermes` updates the [Hermes release file](../../packaging/hermes/release.json), which supplies the pinned version and all four archive digests to CI. Package-only refreshes leave that file and the installed launcher pin alone. Use `--sync-hermes --hermes-plugin-version auto` to increment the plugin patch number once when the stable bundle advances. Repeating a release preserves the plugin version. Automatic sync rejects a downgrade. Pass an exact plugin version instead for a deliberate version choice, or omit the plugin option for a bundle-only edit. Repeat the sync command with `--check` to verify all files without writing.

The `publish` job in `release.yml` checks out `scripts/`, runs `sync_distribution.py --version <VER> --checksums dist/SHA256SUMS.txt --out-dir dist/packaging`, zips the result as `warlock-packaging-<VERSION>.zip`, and uploads it with the four platform ZIPs and `SHA256SUMS.txt`. The stable release sync updates the checked-in manifests after publication. Both `v0.7.2-rc1` and `v0.7.2.rc1` are prereleases and skip the automatic sync. Re-uploading a release replaces its assets.

### Post-release distribution sync

After a stable release, `sync-distribution` checks out `main`, downloads the published checksums and runs the automatic sync and read-only check above. When files change, the job pushes `chore/sync-distribution-<tag>` and opens or reuses a Warlock PR. A retry reuses an identical branch. Inspect any different existing branch before reconciling it, as the job refuses to overwrite it.

The built-in token needs **Settings → Actions → General → Allow GitHub Actions to create and approve pull requests**. Alternatively set the `WARLOCK_RELEASE_TOKEN` Actions secret to a credential with read access to Warlock and permission to create pull requests. A dedicated credential lets the PR trigger CI. The checkout still uses the built-in token for the branch push. If PR creation fails, use the comparison link in the job summary and check the credential or setting before retrying. A successful upload alone does not update the checked-in pins.

After merge, the [Hermes catalogue handoff](hermes-plugin.md#catalogue-submission) runs on `main` after the platform tests pass. The upstream project reviews the separate submission.

`install.sh` (POSIX) and `install.ps1` (PowerShell) are the one-command installers: OS/arch detection, bundle + `SHA256SUMS.txt` download, fail-closed SHA-256 verification, extraction, and `install.py` forwarding (`--bin-dir`, `--adapters-dir`, `--component`, `--skip-skills`). They support `--version`/`latest`, `--repo`, `--base-url` (mirrors and tests), and `--dry-run`. `scripts/test_distribution.py` covers manifest rendering, `--check` drift detection, `--sync-hermes`, and live local-HTTP installer runs including checksum-tamper failures.

### Build provenance and optional signing

The `publish` job runs `actions/attest-build-provenance` over every `dist/*.zip` before the GitHub Release upload, so each published bundle carries a verifiable build-provenance attestation. Consumers verify an artifact with:

```bash
gh attestation verify lexicon-arcana-bundle-<VERSION>-<TARGET>.zip --repo Lokee86/warlock-toolchain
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

`scripts/test_distribution.py` additionally verifies that the committed `packaging/` manifests byte-for-byte match the `sync_distribution.manifests()` renderer at the version and SHA-256 digests extracted from the committed manifests themselves, so release bumps do not require manual test edits.

## Release verification

Before external publication:

1. inspect `release-manifest.json`;
2. verify `SHA256SUMS.txt`;
3. exercise `lexicon version`;
4. exercise `arcana --version`;
5. run a representative Lexicon scan;
6. synchronize Arcana from the resulting Lexicon snapshot and run a bounded protocol query;
7. exercise `pitlord version`, `scribe --version`, `warlock-mcp --version` and `warlock --version` from the combined bundle;
8. confirm `skills/lexicon-arcana/SKILL.md` is present in the combined bundle and is installed byte-identically to a selected skill root.

## Code map

| Release concern | Primary implementation | Related tests or gates |
| --- | --- | --- |
| Root workflow | `scripts/workflow.py` | `scripts/test_workflow.py` |
| Bundle installer | `scripts/install.py` | workflow smoke checks |
| One-command installers and package manifests | `install.sh`, `install.ps1`, `scripts/sync_distribution.py`, `packaging/` | `scripts/test_distribution.py` |
| Pull request checks | [.github/workflows/ci.yml](../../.github/workflows/ci.yml) | Root smoke and component tests on all four release targets |
| GitHub release and post-release distribution sync | [.github/workflows/release.yml](../../.github/workflows/release.yml) (`publish`, `sync-distribution` jobs) | release tag; `chore/sync-distribution-<tag>` PR |
| Provenance attestations and optional macOS/Windows signing | [.github/workflows/release.yml](../../.github/workflows/release.yml) (`publish` attest step, `build` signing hooks) | `gh attestation verify` on published bundles |
| Repository policy/docs | [tools/pitlord](../../tools/pitlord), `scripts/check_docs.py` | root test workflow |
| Lexicon packaging | `lexicon/tools/package_release.py` | Lexicon packaging tests |
| Arcana artifact/protocol | `arcana/Cargo.toml`, `arcana/build.rs`, `arcana/src/` | Cargo tests and protocol capability check |

## Related docs

- [Installation](../reference/installation.md)
- [Component architecture](../architecture/components.md)
- [ADR 0006](../decisions/0006-retire-grimoire-lead-with-lexicon-arcana.md)
- [Lexicon release packaging](../../lexicon/docs/RELEASE_PACKAGING.md)

## Notes

The shared workflow composes independently owned artifacts. It does not restore Grimoire runtime behavior or redefine Lexicon/Arcana internal contracts.
