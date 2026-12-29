use warlock_cli_support::Topic;

pub const VALUE_FLAGS: &[&str] = &[
    "--repo",
    "--state",
    "--generation",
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
    "--expected-generation",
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
        "Index a repository and query its declaration graph.\nStart with arcana init, then arcana scan to refresh both products.",
        "-V, --version  Print the Arcana version",
        "arcana init --repo .",
    ),
    Topic::new(
        "status",
        "[--repo <dir>] [--state <dir>] [--json]",
        "Show the selected generation, semantic ID and freshness.",
        "--repo <dir>   Select a checkout (default: current directory)
--state <dir>  Override the graph store (default: .warlock/arcana)
--json         Print JSON",
        "arcana status --repo . --json",
    ),
    Topic::new(
        "impact",
        "(--name <name> | --node <id> (--generation <id> | --snapshot <dir>)) [options]",
        "Find dependents of a graph node without changing the graph.\nWith a name, the managed graph in the checkout is selected by default.",
        "--node <id>       Target a numeric node ID
--generation <g>  Pin a managed generation (required with --node unless using --snapshot)
--name <name>     Resolve the first exact match, optionally narrowed by --path or --kind
--repo <dir>      Select the checkout's default Arcana directory
--state <dir>     Override the managed state directory
--snapshot <dir>  Read a standalone artifact directory
--kind <kind>     Restrict name resolution to a node kind
--path <path>     Restrict name resolution to one source file
--relation <rel>  Traverse only this relation (repeatable)
--max-depth <n>   Bound traversal depth
--limit <n>       Bound returned dependents
--json            Print JSON",
        "arcana impact --name parse_config --max-depth 2",
    ),
    Topic::new(
        "protocol",
        "[--repo <dir> | --snapshot <dir>]",
        "Serve arcana.query.v1 read-only queries over JSON lines on stdin and stdout.\nSelects the managed graph by default, an immutable --generation or a standalone --snapshot.",
        "--repo <dir>      Select the checkout's default Arcana directory
--generation <g>  Serve an immutable graph generation
--snapshot <dir>  Serve a standalone artifact directory",
        "arcana protocol --repo .",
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
        "arcana query --name parse_config\narcana query --graph graph.arcana --catalogue debug.tsv --name parse_config",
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
--expected-generation <g> Require a specific graph generation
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
