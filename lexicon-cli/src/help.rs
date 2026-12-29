use warlock_cli_support::Topic;

pub const VALUE_FLAGS: &[&str] = &[
    "--repo",
    "--adapters",
    "--languages",
    "--language",
    "--debounce",
    "--reconcile",
    "--snapshot",
    "--output",
    "--retain",
    "--name",
    "--command",
    "--arg",
    "--timeout",
    "--kind",
    "--lang",
    "--path",
    "--in",
    "--limit",
];

const REPO: &str =
    "--repo <path>  Select a checkout (default: discover from the current directory)";
const RELATION_OPTIONS: &str = "\
--repo <path>    Select a checkout
--snapshot <id>  Read a published snapshot (default: CURRENT)
--no-refresh     Skip the working tree refresh before reading CURRENT
--limit <n>      Return up to this many results (default: 20, maximum: 200)
--json           Print JSON";

pub const TOPICS: &[Topic] = &[
    Topic::new(
        "",
        "<command> [options]",
        "Index source code and search repository snapshots.\nStart with init, then use find to locate a declaration.",
        "",
        "lexicon find parse_config --kind function",
    ),
    Topic::new(
        "init",
        "[--repo <path>] [--languages <list>] [--adapters <path>]",
        "Configure the checkout and publish its first source snapshot.\nWrites .warlock/lexicon by default and saves the adapter location for later scans.",
        "--repo <path>       Checkout to index (default: discovered root or current directory)
--languages <list>  Comma-separated languages (default: all supported languages)
--adapters <path>   Override LEXICON_ADAPTERS and automatic adapter discovery",
        "lexicon init --repo . --languages rust,python",
    ),
    Topic::new(
        "scan",
        "[--repo <path>]",
        "Refresh the snapshot after edits and notify registered consumers.\nUnchanged files reuse existing analysis. Consumers can run external programs.",
        REPO,
        "lexicon scan --repo .",
    ),
    Topic::new(
        "rebuild",
        "[--repo <path>] [--languages <list>]",
        "Reanalyze selected languages and publish a snapshot.\nRegistered consumers can run after publication.",
        "--repo <path>       Checkout to rebuild
--languages <list>  Comma-separated subset (default: all enabled languages)",
        "lexicon rebuild --languages rust",
    ),
    Topic::new(
        "demon",
        "[--repo <path>] [--debounce <duration>] [--reconcile <duration>]",
        "Watch for edits and publish updates until interrupted.\nScans can run registered consumers. Stop with Ctrl+C.",
        "--repo <path>           Checkout to watch
--debounce <duration>   Wait for changes to settle (default: 150ms)
--reconcile <duration>  Check for missed events (default: 30s)",
        "lexicon demon --debounce 500ms",
    ),
    Topic::new(
        "languages",
        "[list|set] [options]",
        "Read or change enabled languages. With no subcommand, list them.",
        REPO,
        "lexicon languages list",
    ),
    Topic::new(
        "languages list",
        "[--repo <path>]",
        "Read the saved language selection.",
        REPO,
        "lexicon languages list --repo .",
    ),
    Topic::new(
        "languages set",
        "--languages <list> [--repo <path>]",
        "Save a new language selection and scan immediately.\nDisabled languages leave the new snapshot. Consumers can run.",
        "--languages <list>  Comma-separated languages or all
--repo <path>       Checkout to update",
        "lexicon languages set --languages rust,python",
    ),
    Topic::new(
        "status",
        "[--repo <path>]",
        "Read the current snapshot ID, languages and registered consumers.",
        REPO,
        "lexicon status --repo .",
    ),
    Topic::new(
        "doctor",
        "[--repo <path>]",
        "Check state, adapter runtimes and consumer configuration.",
        REPO,
        "lexicon doctor --repo .",
    ),
    Topic::new(
        "inspect",
        "--language <lang> <file>... [options]",
        "Inspect adapter output for files without publishing a snapshot.",
        "--language <lang>  Adapter language
--repo <path>      Root for relative file names (default: checkout or current directory)
--adapters <path>  Override adapter discovery
--json             Print JSON",
        "lexicon inspect --language rust src/main.rs --json",
    ),
    Topic::new(
        "find",
        "<query> [options]",
        "Find declarations by name or qualified name.\nReading CURRENT may refresh the snapshot and run consumers unless --no-refresh is set.",
        "--kind <kind>           Filter by declaration kind
--lang, --language <id>  Filter by language
--path <path>           Filter by source path
--all                   Include local declarations
--repo <path>           Select a checkout
--snapshot <id>         Select a published snapshot (default: CURRENT)
--no-refresh            Skip the working tree refresh
--limit <n>             Return up to this many matches (default: 20, maximum: 200)
--json                  Print JSON",
        "lexicon find parse_config --lang rust --limit 5",
    ),
    Topic::new(
        "show",
        "<selector> [options]",
        "Show one declaration by name or ID.\nReading CURRENT may refresh the snapshot and run consumers.",
        "--repo <path>    Select a checkout
--snapshot <id>  Read a published snapshot (default: CURRENT)
--no-refresh     Skip the working tree refresh
--json           Print JSON",
        "lexicon show parse_config --no-refresh",
    ),
    Topic::new(
        "refs",
        "<selector> [options]",
        "List incoming and outgoing references to a declaration.\nReading CURRENT may refresh the snapshot and run consumers.",
        RELATION_OPTIONS,
        "lexicon refs parse_config --limit 10",
    ),
    Topic::new(
        "calls",
        "<selector> [options]",
        "List callers and callees of a declaration.\nReading CURRENT may refresh the snapshot and run consumers.",
        RELATION_OPTIONS,
        "lexicon calls parse_config --json",
    ),
    Topic::new(
        "grep",
        "<pattern> [options]",
        "Search indexed source lines and group matches by symbol.\nReads a snapshot without refreshing it. Skips changed or unavailable files.",
        "--repo <path>       Select a checkout
--snapshot <id>     Read a published snapshot (default: CURRENT)
--in, --path <path> Restrict to a repository-relative path
-F, --fixed         Match literal text instead of a regular expression
-i, --ignore-case   Match either case
--limit <n>         Return up to this many hits (default: 300, range: 1–1000)
--json              Print JSON",
        "lexicon grep -F parse_config --in src",
    ),
    Topic::new(
        "export",
        "--output <path> [options]",
        "Write normalized facts to a separate directory without updating the snapshot.",
        "--output <path>     Destination directory
--repo <path>       Select a checkout
--snapshot <id>     Read a published snapshot (default: CURRENT)
--languages <list>  Comma-separated subset (default: all)",
        "lexicon export --output ./facts",
    ),
    Topic::new(
        "gc",
        "[--repo <path>] [--retain <n>] [--dry-run]",
        "Delete unreferenced objects and old snapshots.\nDeletion is the default. Preview it with --dry-run first.",
        "--repo <path>  Select a checkout
--retain <n>   Number of snapshots to keep (default: 20)
--dry-run      Report proposed deletions without removing anything",
        "lexicon gc --dry-run",
    ),
    Topic::new(
        "consumer",
        "<command> [options]",
        "Manage external programs that run after snapshot publication.",
        "",
        "lexicon consumer list",
    ),
    Topic::new(
        "consumer list",
        "[--repo <path>]",
        "List saved consumers without running them.",
        REPO,
        "lexicon consumer list --repo .",
    ),
    Topic::new(
        "consumer add",
        "--name <name> --command <path> [options]",
        "Save a program to run after snapshot publication.\nRegister only trusted executables.",
        "--name <name>     Consumer identifier
--command <path>  Executable to run
--arg <value>     One literal argument (repeatable)
--timeout <time>  Execution timeout (default: 30m)
--repo <path>     Select a checkout",
        "lexicon consumer add --name arcana --command /opt/warlock/bin/arcana --arg sync",
    ),
    Topic::new(
        "consumer remove",
        "--name <name> [--repo <path>]",
        "Remove a consumer registration and keep its executable.",
        "--name <name>  Consumer to unregister
--repo <path>  Select a checkout",
        "lexicon consumer remove --name arcana",
    ),
    Topic::new(
        "consumer run",
        "--name <name> [--snapshot <id>] [--repo <path>]",
        "Execute a registered consumer now. It may write its own state.",
        "--name <name>    Consumer to run
--snapshot <id>  Published snapshot to process (default: CURRENT)
--repo <path>    Select a checkout",
        "lexicon consumer run --name arcana",
    ),
    Topic::new(
        "version",
        "",
        "Print the installed Lexicon version.",
        "",
        "lexicon version",
    ),
];
