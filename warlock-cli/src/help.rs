use warlock_cli_support::Topic;

pub const VALUE_FLAGS: &[&str] = &[
    "--repo",
    "--bundle",
    "--mcp",
    "--client",
    "--data-dir",
    "--write",
    "--server-name",
    "--command",
    "--policy",
    "--baseline",
    "--snapshot",
    "--generation",
    "--format",
    "--analyzers",
    "--kind",
    "--lang",
    "--language",
    "--path",
    "--limit",
    "--state",
    "--relation",
    "--max-depth",
    "--node",
    "--name",
    "--graph",
    "--catalogue",
    "--debounce",
];

const REPO_OPTIONS: &str = "\
--repo <path>    Target checkout (default: current directory)
--bundle <path>  Use commands from this bundle
--json           Print a machine-readable result";

pub const TOPICS: &[Topic] = &[
    Topic::new(
        "",
        "[--bundle <path>] <command> [options]",
        "Index code, explore dependencies, and check repository changes.\n\
         Start with doctor to inspect the installation. Run init in a trusted checkout to build its index.\n\
         Use help <command> to see flags, examples and what the command writes.",
        "--bundle <path>  Resolve tools in this bundle (default: WARLOCK_BUNDLE, then sibling tools or PATH)\n\
         -V, --version    Print the Warlock version",
        "warlock doctor --repo .\nwarlock help init",
    ),
    Topic::new(
        "init",
        "[--repo <path>] [--bundle <path>] [--json]\n       warlock init --mcp <client> [options]",
        "Index a trusted checkout and build its dependency graph.\n\
         Writes the index and graph under .warlock/arcana/. May initialize Archivist when docs/ exists.\n\
         With --mcp, render client configuration instead of indexing. Use warlock mcp init --help for all clients.",
        "--repo <path>    Target checkout (default: current directory)\n\
         --bundle <path>  Use this tool bundle\n\
         --mcp <client>   Generate MCP configuration, e.g. codex or claude-code\n\
         --data-dir <dir> Store MCP data outside the checkout\n\
         --write <path>   Write generated configuration to a file (default: stdout)\n\
         --force          Allow replacement of the configuration file\n\
         --json           Print a machine-readable result",
        "warlock init --repo .\nwarlock init --mcp codex --repo .",
    ),
    Topic::new(
        "sync",
        "[--repo <path>] [--bundle <path>] [--json]",
        "Refresh an initialized checkout after edits.\n\
         Runs arcana scan. Updates the index and graph and runs registered consumers.\n\
         For a new checkout, run warlock init first.",
        REPO_OPTIONS,
        "warlock sync --repo . --verbose",
    ),
    Topic::new(
        "status",
        "[--repo <path>] [--bundle <path>] [--json]",
        "Show index, graph, documentation and policy status.\n\
         Probes Arcana, runs scribe check (which can update its cache) and looks for a Pitlord policy.",
        REPO_OPTIONS,
        "warlock status --repo . --json",
    ),
    Topic::new(
        "doctor",
        "[--repo <path>] [--bundle <path>] [--json]",
        "Check installed tools, version compatibility and optional runtimes.\n\
         Add --repo to inspect an existing checkout without creating an index.",
        "--repo <path>    Also check this repository's state\n\
         --bundle <path>  Check tools in this bundle\n\
         --json           Print the installation report as JSON",
        "warlock doctor --repo .",
    ),
    Topic::new(
        "review",
        "[--repo <path>] [--policy <file>] [--json] [pitlord options]",
        "Check code and documentation against repository policy.\n\
         Runs pitlord check with an explicit or detected policy, otherwise pitlord scan, then scribe check.\n\
         Policy tightening and the documentation cache can write files. Returns 1 if either check fails.",
        "--repo <path>    Target checkout (default: current directory)\n\
         --bundle <path>  Use this tool bundle\n\
         --policy <file>  Override policy discovery\n\
         --no-tighten     Disable automatic policy tightening in check mode\n\
         --json           Print both reports as JSON",
        "warlock review --repo . --json",
    ),
    Topic::new(
        "watch",
        "[--repo <path>] [--debounce <duration>]",
        "Watch for file changes and republish the Arcana index and graph.\n\
         Runs arcana watch until interrupted. Registered consumers can run after each publication.",
        "--repo <path>          Target checkout (default: current directory)\n\
         --debounce <duration>  Settle time after a change (default: 150ms)",
        "warlock watch --repo . --debounce 250ms",
    ),
    Topic::new(
        "find",
        "<query> [options]",
        "Find declarations by name in the Arcana index.\n\
         Can refresh changed files before searching. Use --no-refresh to query the published snapshot directly.",
        "--repo <path>      Target checkout (default: current directory)\n\
         --snapshot <id>    Select a published snapshot\n\
         --lang <language>  Filter by language\n\
         --kind <kind>      Filter by symbol kind\n\
         --path <path>      Restrict the search path\n\
         --all              Include local symbols\n\
         --limit <n>        Limit results\n\
         --no-refresh       Skip automatic refresh\n\
         --json             Print results as JSON",
        "warlock find parse_config --kind function --limit 10",
    ),
    Topic::new(
        "impact",
        "(--name <symbol> | --node <id> (--generation <id> | --snapshot <dir>)) [options]",
        "Trace dependents without updating the graph. A numeric node ID belongs to one generation.",
        "--name <symbol>    Resolve a starting node by name
--node <id>        Start from a numeric node ID
--generation <id>  Pin a managed generation (required with --node unless using --snapshot)
--repo <dir>       Select a checkout (default: current directory)
--state <dir>      Override the managed state directory
--snapshot <dir>   Read a standalone artifact instead of managed state
--kind <kind>      Disambiguate a name by kind
--path <path>      Disambiguate a name by source path
--relation <rel>   Restrict traversed relationships (repeatable)
--max-depth <n>    Limit traversal depth
--limit <n>        Limit results
--json             Print results as JSON",
        "warlock impact --name parse_config --max-depth 2",
    ),
    Topic::new(
        "query",
        "--name <name> [options]",
        "Inspect neighbors by exact name. The default source is the current managed graph.\nFor a packed graph, provide both --graph and --catalogue without other graph selectors.",
        "--name <name>       Exact symbol name
--repo <dir>        Select a checkout (default: current directory)
--state <dir>       Override the managed state directory
--generation <id>   Select a managed generation
--snapshot <dir>    Read a standalone artifact instead of managed state
--graph <file>      Packed graph.arcana file
--catalogue <file>  Matching TSV catalogue
--reverse           Show incoming edges
--relation <rel>    Filter edges by kind",
        "warlock query --name parse_config\nwarlock query --graph graph.arcana --catalogue debug.tsv --name parse_config",
    ),
    Topic::new(
        "ui",
        "[--repo <path>] [--bundle <path>]",
        "Launch the optional native GUI.\n\
         Browse code and graph data. Starting a sync in the app writes repository state.",
        "--repo <path>    Checkout to open (default: current directory)\n\
         --bundle <path>  Use the GUI and backend tools from this bundle",
        "warlock ui --repo .",
    ),
    Topic::new(
        "version",
        "",
        "Print the installed Warlock version.",
        "",
        "warlock version",
    ),
    Topic::new(
        "arcana",
        "<command> [options]",
        "Build and query repository graphs.",
        "",
        "warlock arcana scan --help",
    ),
    Topic::new(
        "cerberus",
        "<command> [options]",
        "Forward to a separately built Cerberus executable.",
        "",
        "warlock cerberus --help",
    ),
    Topic::new(
        "pitlord",
        "<command> [options]",
        "Scan architecture and enforce policies.",
        "",
        "warlock pitlord check --help",
    ),
    Topic::new(
        "scribe",
        "<command> [options]",
        "Check, search and maintain documentation.",
        "",
        "warlock scribe check --help",
    ),
    Topic::new(
        "mcp",
        "[command] [options]",
        "Configure or serve MCP clients over stdio.",
        "",
        "warlock mcp init --help",
    ),
];
