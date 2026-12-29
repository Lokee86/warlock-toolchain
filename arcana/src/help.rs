use warlock_cli_support::Topic;

pub const VALUE_FLAGS: &[&str] = &[
    "--repo",
    "--state",
    "--lexicon",
    "--snapshot",
    "--facts",
    "--adapter",
    "--adapter-version",
    "--output",
    "--base",
    "--changed",
    "--graph",
    "--catalogue",
    "--node",
    "--name",
    "--relation",
    "--kind",
    "--path",
    "--max-depth",
    "--limit",
    "--endpoint",
    "--batch-size",
    "--batch-concurrency",
    "--expected-snapshot",
    "--query",
    "--tier",
    "--topology",
    "--queries",
    "--samples",
    "--seed",
    "--csv",
    "--work-dir",
];

pub const TOPICS: &[Topic] = &[
    Topic::new(
        "",
        "<command> [options]",
        "Build and query a repository graph from Lexicon snapshots.\nAfter lexicon init, run arcana sync to create the graph.",
        "-V, --version  Print the Arcana version",
        "arcana sync --repo .",
    ),
    Topic::new(
        "sync",
        "[--repo <dir>] [--lexicon <dir>] [--state <dir>] [options]",
        "Synchronize the graph with Lexicon's current snapshot.\nWrites graph files and advances Arcana CURRENT after verification.",
        "--repo <dir>      Use the checkout's stores instead of environment defaults
--lexicon <dir>   Select the input store (default: .warlock/lexicon)
--state <dir>     Select the graph store (default: .warlock/arcana)
--register        Register Arcana to run after Lexicon publishes a snapshot
--fail-on-warnings  Stop before publication on compatibility warnings",
        "arcana sync --repo . --register",
    ),
    Topic::new(
        "status",
        "[--repo <dir>] [--state <dir>] [--json]",
        "Read the current graph's snapshot path and synchronization status.",
        "--repo <dir>   Select a checkout (default: current directory)
--state <dir>  Override the graph store (default: .warlock/arcana)
--json         Print JSON, including the snapshot directory",
        "arcana status --repo . --json",
    ),
    Topic::new(
        "impact",
        "(--node <id> | --name <name>) --state <snapshot> [options]",
        "Find dependents of a graph node without changing the graph.\nUse the snapshot directory printed by arcana status.",
        "--node <id>       Target a numeric node ID
--name <name>     Resolve the first exact match, optionally narrowed by --path or --kind
--state <dir>     Snapshot directory containing repository.manifest
--repo <dir>      Select the checkout's default Arcana directory if --state is omitted
--kind <kind>     Restrict name resolution to a node kind
--path <path>     Restrict name resolution to one source file
--relation <rel>  Traverse only this relation (repeatable)
--max-depth <n>   Bound traversal depth
--limit <n>       Bound returned dependents
--json            Print JSON",
        "arcana impact --state ./snapshot --name parse_config --max-depth 2",
    ),
    Topic::new(
        "protocol",
        "--snapshot <dir>",
        "Serve read-only graph queries over JSON lines on stdin and stdout.\nUse the snapshot directory printed by arcana status.",
        "--snapshot <dir>  Directory containing repository.manifest",
        "arcana protocol --snapshot ./snapshot",
    ),
    Topic::new(
        "query",
        "--graph <file> --catalogue <file> --name <name> [options]",
        "Inspect neighbors of an exact name in a packed base graph.\nRequires a separate TSV catalogue. Use protocol for managed snapshots with overlays.",
        "--graph <file>      Packed graph.arcana file
--catalogue <file>  Matching debug catalogue in TSV format
--name <name>       Exact symbol name
--reverse           Show incoming edges instead of outgoing edges
--relation <rel>    Filter edges by kind, for example calls",
        "arcana query --graph graph.arcana --catalogue debug.tsv --name parse_config",
    ),
    Topic::new(
        "import-facts",
        "--facts <file> --output <dir> [options]",
        "Compile a facts file into a new standalone graph snapshot.",
        "--facts <file>             JSONL input
--output <dir>             New snapshot directory
--adapter <name>           Source adapter (default: manual)
--adapter-version <value>  Adapter version (default: 1)",
        "arcana import-facts --facts facts.jsonl --output ./snapshot",
    ),
    Topic::new(
        "update-facts",
        "--base <manifest> --facts <file> --changed <path>... --output <dir>",
        "Write a graph overlay for changed files without modifying the base snapshot.",
        "--base <manifest>  Base repository.manifest file
--facts <file>     Replacement facts in JSONL format
--changed <path>   Repository-relative file to replace (repeatable)
--output <dir>     New snapshot directory",
        "arcana update-facts --base snapshot/repository.manifest --facts new.jsonl --changed src/main.rs --output next",
    ),
    Topic::new(
        "vectorize",
        "[--state <dir>] [--endpoint <url>] [options]",
        "Build or refresh the current graph's semantic index.\nSends uncached embedding inputs to the endpoint and writes vectors locally.",
        "--state <dir>            Graph store (default: .warlock/arcana)
--endpoint <url>         Embedding service (default: http://127.0.0.1:9876/v1)
--batch-size <n>         Inputs per request (default: 32)
--batch-concurrency <n>  Concurrent requests (default: 1)",
        "arcana vectorize --batch-size 16",
    ),
    Topic::new(
        "semantic-query",
        "--query <text> [options]",
        "Search an existing semantic index. Sends the query to the embedding service.",
        "--query <text>            Text to embed
--state <dir>             Graph store (default: .warlock/arcana)
--expected-snapshot <id>  Require a specific graph snapshot
--endpoint <url>          Embedding service (default: http://127.0.0.1:9876/v1)
--limit <n>               Maximum matches (default: 10)
--json                    Print JSON",
        "arcana semantic-query --query \"parse configuration\" --limit 5",
    ),
    Topic::new(
        "benchmark",
        "[options]",
        "Compare graph overlays with full rebuilds on synthetic data.\nWrites temporary graphs and optionally exports raw samples.",
        "--tier <size>      small (default), medium, large or stress
--topology <kind>  modular (default), entangled, hub-heavy, layered or dense-subsystem
--queries <n>      Query count (default: 1000)
--samples <n>      Sample count (default: 3)
--seed <n>         Reproducible graph seed (default: 0)
--work-dir <dir>   Scratch directory (default: target/arcana-benchmark)
--keep-files       Preserve temporary graphs
--csv <file>       Write raw samples to a CSV file",
        "arcana benchmark --tier small --samples 1",
    ),
];
