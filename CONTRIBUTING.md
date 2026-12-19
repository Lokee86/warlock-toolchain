# Contributing to the Warlock Toolchain

Issues, design proposals, documentation improvements, and pull requests are welcome.

[CodeRabbit](.coderabbit.yaml) gives advisory feedback on non-draft pull requests to `main` and follow-up commits. It checks for dependency cycles and adapter regressions. If CodeRabbit asks for a manual trigger, select **Trigger review** or comment `@coderabbitai review` on the pull request. Maintainers decide what needs fixing before merge.

## License

This repository is licensed under the [Apache License, Version 2.0](LICENSE.md). By submitting a pull request or other contribution for inclusion, you agree that your contribution is licensed under the Apache License 2.0 (Section 5 — inbound = outbound), with no separate CLA required.

## Review your change with Warlock

Use [Warlock self-review](docs/development/warlock-self-review.md) to find callers and tests before editing. Build from this checkout once and rebuild after changing an analyzer or adapter. The build replaces the generated `build/` directory.

```bash
python scripts/workflow.py build --jobs 4
python scripts/self_review.py --base origin/main
```

Open `report.md` in the run directory printed by the command under `.warlock/self-review/`. In the PR, mention affected callers, tests run and any new findings. CI publishes the same summary and a `warlock-self-review` artifact. Resolve new dependency knots, complexity regressions, swallowed errors, unobserved outcomes and documentation findings. Keep the base comparison intact.

## Verification before submitting a pull request

GitHub Actions tests every pull request and push to `main` on Linux x86-64, Windows x86-64, and both Apple Silicon and Intel Macs. To reproduce a job locally, install the [build prerequisites](docs/development/release-workflow.md#requirements) and run these commands from the repository root.

```bash
python scripts/workflow.py smoke
python -u scripts/workflow.py test --components-only --jobs 4
```

Use `--jobs 3` to match the Apple Silicon runner. On Windows, use a short temporary directory for `TEMP` and `TMP` if the dependency index tests report a missing path.

Linux checks Rust formatting. Every platform treats Clippy warnings as errors. Use stable Rust for both the root workspace and the separately packaged Rust adapter.

```bash
cargo fmt --all -- --check
cargo fmt --manifest-path lexicon/adapters/rust/Cargo.toml --all -- --check
cargo clippy --workspace --all-targets --locked --jobs 4 -- -D warnings
cargo clippy --manifest-path lexicon/adapters/rust/Cargo.toml --all-targets --locked --jobs 4 -- -D warnings
```

Before adding a dependency between tools, check the [approved direct imports](tools/pitlord/imports.json). Explain any proposed change to those boundaries in the PR. The separate [architecture job](docs/development/architecture-verification.md#workflow-integration) checks both Cargo declarations and the Rust graph. See [documentation verification](docs/documentation-procedure.md#verification) for the change-impact checks.
