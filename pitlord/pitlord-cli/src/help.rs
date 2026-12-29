use warlock_cli_support::Topic;

// --ratchet is a filename for scan but a switch for check.
pub fn value_flags(args: &[String]) -> &'static [&'static str] {
    let command = args
        .iter()
        .find(|arg| !arg.starts_with('-'))
        .map(String::as_str);
    match command {
        Some("scan") => &[
            "--repo",
            "--snapshot",
            "--analyzers",
            "--guard-analyzers",
            "--jobs",
            "--format",
            "--timeout",
            "--arcana",
        ],
        _ => &[
            "--repo",
            "--snapshot",
            "--format",
            "--timeout",
            "--arcana",
            "--policy",
            "--homunculus-manifest",
            "--homunculus-mutation",
            "--baseline",
            "--output",
            "--before-snapshot",
            "--after-snapshot",
            "--scope",
            "--scope-exclude",
            "--ownership-kinds",
            "--relations",
            "--example-limit",
            "--limit",
            "--min-community-size",
            "--changed-from",
            "--docs-root",
            "--ddocs-root",
            "--ddocs",
            "--reference",
            "--manifest",
            "--baseline-snapshot",
            "--mutated-snapshot",
        ],
    }
}

// --ratchet is a filename for scan but a switch for check.
pub fn literal_value_flags(args: &[String]) -> &'static [&'static str] {
    let command = args
        .iter()
        .find(|arg| !arg.starts_with('-'))
        .map(String::as_str);
    match command {
        Some("scan") => &["--path-prefix", "--ratchet"],
        Some("schema") => &["--kind"],
        _ => &["--path-prefix"],
    }
}

pub const TOPICS: &[Topic] = &[
    Topic::new(
        "",
        "<command> [options]",
        "Find architecture problems and enforce repository policies.\n\
         Start with scan for a report, or check to enforce a policy. Graph queries use the current Arcana snapshot by default.",
        "--version  Print the installed version",
        "pitlord scan --repo .",
    ),
    Topic::new(
        "scan",
        "[--repo <path>] [--analyzers <list>] [options]",
        "Find problems without a policy. By default, scan runs the architecture analyzers.\n\
         Returns 1 for guard findings. Ratchet writes require --ratchet plus --ratchet-seed or --ratchet-tighten.",
        "--repo <path>           Checkout (default .)\n\
         --snapshot <dir>        Arcana snapshot (default current)\n\
         --verify-current        Verify the explicit snapshot against the checkout\n\
         --path-prefix <path>    Restrict analysis (default .)\n\
         --analyzers <list>      Comma-separated architecture, semantic, clippy, all or analyzer IDs\n\
         --guard-analyzers <ids> Treat findings from these analyzers as failures\n\
         --jobs <n>              Workers (default available CPUs, up to 8)\n\
         --timeout <duration>    Scan timeout (default 4m)\n\
         --ratchet <file>        Report only regressions against this file\n\
         --ratchet-seed          Record current findings\n\
         --ratchet-tighten       Lower allowances after a clean scan\n\
         --format <format>       text (default), json or sarif\n\
         --json                  Equivalent to --format json",
        "pitlord scan --analyzers architecture,semantic --jobs 1",
    ),
    Topic::new(
        "check",
        "(--policy <file> | --homunculus-manifest <file>) [options]",
        "Enforce a policy or fixture expectations. A clean run can tighten policy limits.\n\
         Use --no-tighten to preserve the policy. Baseline changes are separately controlled by --ratchet.",
        "--policy <file>               Policy to enforce\n\
         --homunculus-manifest <file>  Derive policy from a Homunculus fixture instead\n\
         --repo <path>                 Checkout (default .)\n\
         --snapshot <dir>              Select an Arcana snapshot\n\
         --no-tighten                  Disable automatic policy tightening\n\
         --baseline <file>             Suppress previously accepted findings\n\
         --ratchet                     Tighten the baseline after a clean check\n\
         --format <format>             text (default), json or sarif\n\
         --json                        Equivalent to --format json",
        "pitlord check --policy tools/pitlord/policy.json --no-tighten",
    ),
    Topic::new(
        "validate",
        "<input> [--json]",
        "Validate exactly one policy, baseline or Homunculus input without modifying it.",
        "--policy <file>                Check a policy\n\
         --baseline <file>              Check a saved baseline\n\
         --homunculus-manifest <file>   Check a fixture manifest\n\
         --homunculus-mutation <file>   Check a mutation manifest\n\
         --json                         Print the validation result as JSON",
        "pitlord validate --policy tools/pitlord/policy.json",
    ),
    Topic::new(
        "schema",
        "[--kind <kind>]",
        "Print an embedded JSON Schema without reading repository state.",
        "--kind <kind>  policy (default) or baseline",
        "pitlord schema --kind baseline",
    ),
    Topic::new(
        "baseline",
        "(--policy <file> | --homunculus-manifest <file>) [options]",
        "Capture current violations as a JSON baseline without tightening the policy.",
        "--policy <file>               Policy to evaluate\n\
         --homunculus-manifest <file>  Evaluate fixture expectations instead\n\
         --repo <path>                 Checkout (default .)\n\
         --snapshot <dir>              Select an Arcana snapshot\n\
         --output <file>               Write the baseline here (default stdout)",
        "pitlord baseline --policy tools/pitlord/policy.json --output baseline.json",
    ),
    Topic::new(
        "diff",
        "--before-snapshot <dir> --policy <file> [options]",
        "Compare policy findings between two graph snapshots. Complexity rules need live source and cannot be diffed.",
        "--before-snapshot <dir>  Original snapshot\n\
         --after-snapshot <dir>   Comparison snapshot (alias --snapshot, default current)\n\
         --policy <file>          Apply this policy to both snapshots\n\
         --repo <path>            Checkout (default .)\n\
         --full                   Evaluate the full policy instead of scoping to changed files\n\
         --format <format>        text (default), json or sarif\n\
         --json                   Equivalent to --format json",
        "pitlord diff --before-snapshot snapshots/base --policy boundaries.json",
    ),
    Topic::new(
        "analyze",
        "--policy <file> [options]",
        "Report area ownership, dependency edges and cycles without changing the policy.",
        "--policy <file>           Policy defining at least one area\n\
         --repo <path>             Checkout (default .)\n\
         --snapshot <dir>          Select an Arcana snapshot\n\
         --scope <paths>           Comma-separated paths (default .)\n\
         --scope-exclude <paths>   Omit these paths\n\
         --ownership-kinds <list>  Node kinds (default file)\n\
         --relations <list>        Filter graph relations\n\
         --example-limit <n>       Maximum examples (default 20)\n\
         --format <format>         text (default), json or dot\n\
         --json                    Equivalent to --format json",
        "pitlord analyze --policy tools/pitlord/policy.json --format dot",
    ),
    Topic::new(
        "inspect",
        "[--repo <path>] [options]",
        "Explore communities, dependency knots and hubs in an Arcana snapshot.",
        "--repo <path>             Checkout (default .)\n\
         --snapshot <dir>          Select a snapshot (default current)\n\
         --path-prefix <path>      Restrict analysis (default .)\n\
         --relations <list>        Comma-separated relations\n\
         --min-community-size <n>  Smallest group to show (default 2)\n\
         --limit <n>               Result limit (default 20)\n\
         --json                    Print JSON instead of text",
        "pitlord inspect --limit 10",
    ),
    #[cfg(feature = "docs")]
    Topic::new(
        "docs",
        "--changed-from <ref> [options]",
        "Find documentation drift by comparing code changes with the documentation provider's coverage.",
        "--changed-from <ref>  Git revision to compare against\n\
         --repo <path>         Checkout (default .)\n\
         --snapshot <dir>      Select an Arcana snapshot\n\
         --docs-root <path>    Documentation root\n\
         --ddocs <path>        Documentation provider executable\n\
         --timeout <duration>  Provider timeout (default 2m)\n\
         --json                Print JSON instead of text",
        "pitlord docs --changed-from origin/main --json",
    ),
    Topic::new(
        "calibrate",
        "--reference <file> [options]",
        "Compare analyzer output with a reference after verifying the checkout revision.",
        "--reference <file>     Calibration reference\n\
         --repo <path>          Checkout (default .)\n\
         --snapshot <dir>       Select an Arcana snapshot\n\
         --skip-revision-check  Skip revision and worktree verification\n\
         --fail-on-mismatch     Return 1 on differences\n\
         --timeout <duration>   Scan timeout (default 4m)\n\
         --json                 Print JSON instead of text",
        "pitlord calibrate --reference calibration.json --fail-on-mismatch",
    ),
    Topic::new(
        "verify-mutation",
        "--manifest <file> --baseline-snapshot <dir> [options]",
        "Check expected mutation effects against two snapshots. Return 1 on mismatch.",
        "--manifest <file>          Mutation expectations\n\
         --baseline-snapshot <dir>  Snapshot before mutation\n\
         --mutated-snapshot <dir>   Snapshot after mutation (alias --snapshot, default current)\n\
         --repo <path>              Checkout (default .)\n\
         --json                     Print JSON instead of text",
        "pitlord verify-mutation --manifest mutation.json --baseline-snapshot snapshots/base",
    ),
    Topic::new(
        "generate",
        "--homunculus-manifest <file> [--output <file>]",
        "Derive a policy from a Homunculus fixture manifest.",
        "--homunculus-manifest <file>  Fixture manifest\n\
         --output <file>               Write policy to a file (default JSON on stdout)",
        "pitlord generate --homunculus-manifest fixture.json",
    ),
    Topic::new(
        "version",
        "",
        "Print the installed version.",
        "",
        "pitlord version",
    ),
];
