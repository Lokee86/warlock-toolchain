use warlock_cli_support::Topic;

pub const VALUE_FLAGS: &[&str] = &[
    "--repo",
    "--docs-root",
    "--arcana",
    "--changed-from",
    "--limit",
    "--from",
    "--lines",
    "-l",
    "--debounce",
    "--source",
    "--link",
    "--reason",
    "--target",
];

const COMMON: &str = "--repo <path>  Checkout (default current directory)\n--json         Print JSON instead of text";
const GRAPH: &str = "--repo <path>   Checkout (default current directory)\n--arcana <dir>  Also check an Arcana snapshot\n--json          Print JSON instead of text";
const OUTPUT: &str = "[--repo <path>] [--json]";
const SNAPSHOT: &str = "--repo <path>   Checkout (default current directory)\n--arcana <dir>  Required Arcana snapshot directory\n--json          Print JSON instead of text";

pub const TOPICS: &[Topic] = &[
    Topic::new(
        "",
        "<command> [options]",
        "Check, maintain and search repository documentation.\nStart with check --no-write-cache for read-only validation or sync --dry-run to preview edits.",
        "--version  Print the installed version",
        "scribe check --no-write-cache",
    ),
    Topic::new(
        "init",
        "[--repo <path>] [--docs-root <dir>] [--force] [--json]",
        "Create archivist.toml, the docs and state directories, and a state ignore rule.",
        "--repo <path>      Checkout (default current directory)\n--docs-root <dir>  Relative docs directory (default docs)\n--force            Allow replacing configuration\n--json             Print created paths as JSON",
        "scribe init --repo .",
    ),
    Topic::new(
        "new",
        "<document_type> <path> [--repo <path>] [--force] [--json]",
        "Create a Markdown file and parent directories using the document type's headings.\n<path> is relative to docs_root (default docs).",
        "--repo <path>  Checkout (default current directory)\n--force        Allow replacing an existing document\n--json         Print creation details as JSON",
        "scribe new guide howto.md",
    ),
    Topic::new(
        "check",
        "[--repo <path>] [selectors] [options]",
        "Report documentation problems and return 1 for errors. Writes a validation cache by default.",
        "--repo <path>         Checkout (default current directory)\n\
         --no-write-cache      Leave the cache unchanged\n\
         --arcana <dir>        Verify code references against this snapshot\n\
         --changed-from <ref>  Check documentation drift since a Git revision\n\
         --coverage            Check code map coverage\n\
         --all                 Check every subsystem, including generated indexes\n\
         --docs                Check documents, links and indexes\n\
         --frontmatter, --format, --links, --indexes, --reverse  Select individual checks\n\
         --json                Print structured diagnostics",
        "scribe check --links --no-write-cache",
    ),
    Topic::new(
        "sync",
        "[--repo <path>] [--dry-run] [selectors] [options]",
        "Update managed indexes, repair unambiguous links and refresh search state.",
        "--repo <path>      Checkout (default current directory)\n\
         --dry-run          Preview updates without writing\n\
         --fix-frontmatter  Also normalize enabled frontmatter\n\
         --all              Include every subsystem, including the reverse index\n\
         --docs, --frontmatter, --format, --links, --indexes, --reverse  Select subsystems\n\
         --json             Print the report as JSON",
        "scribe sync --dry-run --indexes",
    ),
    Topic::new(
        "mv",
        "<source> <destination> [--repo <path>] [--json]",
        "Move a Markdown file and rewrite relative links in a recorded transaction.",
        COMMON,
        "scribe mv docs/start.md docs/guide/start.md",
    ),
    Topic::new(
        "undo",
        OUTPUT,
        "Restore the last recorded change if affected files still match the saved hashes.",
        COMMON,
        "scribe undo --repo .",
    ),
    Topic::new(
        "search",
        "<query> [--repo <path>] [--limit <n>] [--json]",
        "Rank matching Markdown sections. Refresh and save the search index when documents change.",
        "--repo <path>  Checkout (default current directory)\n--limit <n>    Maximum hits (default 10)\n--json         Print hits as JSON",
        "scribe search installation --limit 5",
    ),
    Topic::new(
        "get",
        "<path> [--repo <path>] [--from <line>] [--lines <n>] [--json]",
        "Read a line range from one document without changing it.",
        "--repo <path>     Checkout (default current directory)\n--from <line>     First line (default 1)\n-l, --lines <n>   Line count (default 40)\n--json            Print the slice as JSON",
        "scribe get docs/INDEX.md --from 1 --lines 10",
    ),
    Topic::new(
        "status",
        OUTPUT,
        "Inspect configuration, search index and undo history.",
        COMMON,
        "scribe status --json",
    ),
    Topic::new(
        "config",
        "<command> [options]",
        "Inspect effective configuration and local paths.",
        "",
        "scribe config paths",
    ),
    Topic::new(
        "config paths",
        OUTPUT,
        "List resolved checkout, document, configuration, ignore and state paths.",
        COMMON,
        "scribe config paths --json",
    ),
    Topic::new(
        "config show",
        OUTPUT,
        "Print the effective configuration as TOML or JSON.",
        COMMON,
        "scribe config show",
    ),
    Topic::new(
        "schema",
        "<command> [options]",
        "Manage document type schemas.",
        "",
        "scribe schema init",
    ),
    Topic::new(
        "schema init",
        "[--repo <path>] [--force] [--json]",
        "Write starter TOML schemas. Existing files are preserved by default.",
        "--repo <path>  Checkout (default current directory)\n--force        Replace existing starter schemas\n--json         List written and skipped files as JSON",
        "scribe schema init --repo .",
    ),
    Topic::new(
        "codemap",
        "<command> [options]",
        "Inspect, validate and repair links between documentation and code.",
        "",
        "scribe codemap check",
    ),
    Topic::new(
        "codemap inspect",
        "[--repo <path>] [--arcana <dir>] [--json]",
        "List authored code references and optional graph diagnostics.",
        GRAPH,
        "scribe codemap inspect --json",
    ),
    Topic::new(
        "codemap check",
        "[--repo <path>] [--arcana <dir>] [--json]",
        "Check referenced paths on disk and optionally verify graph targets. Return 1 for errors.",
        GRAPH,
        "scribe codemap check --repo .",
    ),
    Topic::new(
        "codemap fix",
        "[--repo <path>] [--arcana <dir>] [--dry-run] [--json]",
        "Rewrite managed code maps to remove stale targets. Records changes for undo.",
        "--repo <path>   Checkout (default current directory)\n--arcana <dir>  Also check graph targets\n--dry-run       Preview without writing\n--json          Print update counts as JSON",
        "scribe codemap fix --dry-run",
    ),
    Topic::new(
        "codemap verify",
        "--arcana <dir> [--repo <path>] [--json]",
        "Verify authored code references against an Arcana snapshot.",
        SNAPSHOT,
        "scribe codemap verify --arcana snapshots/current",
    ),
    Topic::new(
        "codemap recommend",
        "<path> --arcana <dir> [--repo <path>] [--json]",
        "Suggest up to ten code targets for a document without editing it.",
        SNAPSHOT,
        "scribe codemap recommend docs/guide.md --arcana snapshots/current",
    ),
    Topic::new(
        "codemap reverse-index",
        OUTPUT,
        "Print references grouped by code target as Markdown or JSON.",
        COMMON,
        "scribe codemap reverse-index",
    ),
    Topic::new(
        "codemap reverse",
        OUTPUT,
        "Alias for codemap reverse-index. Print references grouped by code target.",
        COMMON,
        "scribe codemap reverse --json",
    ),
    Topic::new(
        "review",
        "<command> [options]",
        "Review ambiguous links and manage repair decisions.",
        "",
        "scribe review list",
    ),
    Topic::new(
        "review list",
        OUTPUT,
        "List queued broken links and possible repairs.",
        COMMON,
        "scribe review list --json",
    ),
    Topic::new(
        "review clear",
        OUTPUT,
        "Empty the review queue without editing documents.",
        COMMON,
        "scribe review clear",
    ),
    Topic::new(
        "review decline",
        "--source <file> --link <raw> --reason <text> [--repo <path>] [--json]",
        "Save a declined repair and the reason for rejecting it.",
        "--source <file>  Source document\n--link <raw>     Original link destination\n--reason <text>  Reason to save\n--repo <path>    Checkout (default current directory)\n--json           Print JSON",
        "scribe review decline --source docs/guide.md --link old.md --reason obsolete",
    ),
    Topic::new(
        "review declined",
        OUTPUT,
        "List declined links with their saved reasons.",
        COMMON,
        "scribe review declined",
    ),
    Topic::new(
        "review reconsider",
        "--source <file> --link <raw> [--repo <path>] [--json]",
        "Remove a saved rejection so the link can be reviewed again.",
        "--source <file>  Source document\n--link <raw>     Original link destination\n--repo <path>    Checkout (default current directory)\n--json           Print JSON",
        "scribe review reconsider --source docs/guide.md --link old.md",
    ),
    Topic::new(
        "review select",
        "--source <file> --link <raw> --target <path> [--repo <path>] [--json]",
        "Replace an ambiguous link with the selected target and record the edit for undo.",
        "--source <file>  Source document\n--link <raw>     Original link destination\n--target <path>  Replacement destination\n--repo <path>    Checkout (default current directory)\n--json           Print JSON",
        "scribe review select --source docs/guide.md --link old.md --target new.md",
    ),
    Topic::new(
        "watch",
        "[--repo <path>] [--once] [--debounce <ms>]",
        "Continuously reconcile documentation, links and search state. Stop with Ctrl+C.",
        "--repo <path>    Checkout (default current directory)\n--once           Run one cycle and exit\n--debounce <ms>  Polling interval (default 500 ms)",
        "scribe watch --once",
    ),
    Topic::new(
        "demon",
        "<command> [options]",
        "Inspect or stop a documentation watcher.",
        "",
        "scribe demon status",
    ),
    Topic::new(
        "demon status",
        OUTPUT,
        "Read saved watcher status and cycle counts.",
        COMMON,
        "scribe demon status --json",
    ),
    Topic::new(
        "demon stop",
        OUTPUT,
        "Record a stop request for the watcher.",
        COMMON,
        "scribe demon stop",
    ),
    Topic::new(
        "version",
        "",
        "Print the installed version.",
        "",
        "scribe version",
    ),
];
