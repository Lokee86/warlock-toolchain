use std::io::Write;
use warlock_cli_support::Output;

use crate::managed::{Arcana, Store};
use crate::publication::{Pin, SymbolLookup};
use arcana_index::lookup::IndexSource;
use arcana_index::{
    DEFAULT_GREP_LIMIT, FindFilter, GrepOptions, LookupDirection, LookupNode, LookupReference,
    MAX_GREP_LIMIT, SnapshotLookup,
};

use super::args::{Parser, parse_usize};
use super::repository::resolve_repository;

const DEFAULT_LIMIT: usize = 20;
const MAX_LIMIT: usize = 200;

pub(super) fn lookup(
    command: &str,
    arguments: &[String],
    stdout: &mut dyn Write,
    output: Output,
) -> Result<(), String> {
    let options = parse_options(command, arguments, None)?;
    let store = prepare_store(&options, &output)?;
    if matches!(command, "find" | "show") {
        let symbols = store
            .symbols(&options.snapshot)
            .map_err(|e| e.to_string())?;
        return execute_symbols(command, &options, &symbols, stdout, &output);
    }
    execute(command, &options, &store, stdout, &output)
}

/// Run one JSON lookup on an already validated pair. The pin owns selection
/// and keeps the objects alive. The index still authenticates every object.
pub fn lookup_pinned(
    pin: &Pin,
    command: &str,
    selector: &str,
    flags: &[String],
    stdout: &mut dyn Write,
) -> Result<(), String> {
    let mut options = parse_options(command, flags, Some(selector))?;
    options.snapshot.clone_from(&pin.snapshot_id);
    options.json = true;
    if matches!(command, "find" | "show") {
        let symbols = SymbolLookup::from_pin(pin).map_err(io_error)?;
        return execute_symbols(command, &options, &symbols, stdout, &Output::default());
    }
    let index = arcana_index::Store::new(pin.root());
    execute(command, &options, &index, stdout, &Output::default())
}

fn execute(
    command: &str,
    options: &LookupOptions,
    store: &impl IndexSource,
    stdout: &mut dyn Write,
    output: &Output,
) -> Result<(), String> {
    if !matches!(command, "refs" | "calls") {
        return Err(format!("unknown lookup {command:?}"));
    }
    let lookup =
        SnapshotLookup::load(store, &options.snapshot).map_err(|error| error.to_string())?;
    relationships(&lookup, options, stdout, command == "calls", output)
}

pub fn lookup_symbols(
    symbols: &SymbolLookup,
    command: &str,
    selector: &str,
    flags: &[String],
    stdout: &mut dyn Write,
) -> Result<(), String> {
    let mut options = parse_options(command, flags, Some(selector))?;
    options.json = true;
    execute_symbols(command, &options, symbols, stdout, &Output::default())
}

fn execute_symbols(
    command: &str,
    options: &LookupOptions,
    lookup: &SymbolLookup,
    stdout: &mut dyn Write,
    output: &Output,
) -> Result<(), String> {
    match command {
        "find" => find(lookup, options, stdout, output),
        "show" => show(lookup, options, stdout),
        _ => Err(format!("unknown symbol lookup {command:?}")),
    }
}

fn find(
    lookup: &SymbolLookup,
    options: &LookupOptions,
    stdout: &mut dyn Write,
    output: &Output,
) -> Result<(), String> {
    let nodes = lookup
        .find_filtered(&options.term, &options.filter, options.limit)
        .map_err(|e| e.to_string())?;
    output.detail(format_args!(
        "matching declarations={} limit={}",
        nodes.len(),
        options.limit
    ));
    if options.json {
        let items: Vec<_> = nodes.iter().map(node_json).collect();
        let encoded = serde_json::to_string_pretty(&items).map_err(|error| error.to_string())?;
        writeln!(stdout, "{encoded}").map_err(io_error)?;
        return Ok(());
    }
    for node in nodes {
        write_node_line(stdout, &node)?;
    }
    Ok(())
}

fn show(
    lookup: &SymbolLookup,
    options: &LookupOptions,
    stdout: &mut dyn Write,
) -> Result<(), String> {
    let node = lookup
        .resolve(&options.term)
        .map_err(|error| error.to_string())?;
    if options.json {
        let encoded =
            serde_json::to_string_pretty(&node_json(&node)).map_err(|error| error.to_string())?;
        writeln!(stdout, "{encoded}").map_err(io_error)?;
        return Ok(());
    }
    write_node_details(stdout, &node)
}

fn write_node_details(stdout: &mut dyn Write, node: &LookupNode) -> Result<(), String> {
    writeln!(stdout, "id: {}", node.node.id).map_err(io_error)?;
    if node.languages.len() == 1 {
        writeln!(stdout, "language: {}", node.languages[0]).map_err(io_error)?;
    } else {
        writeln!(stdout, "languages: {}", node.languages.join(", ")).map_err(io_error)?;
    }
    writeln!(stdout, "kind: {}", node.node.kind).map_err(io_error)?;
    writeln!(stdout, "name: {}", node.node.name).map_err(io_error)?;
    writeln!(stdout, "qualified_name: {}", node.node.qualified_name).map_err(io_error)?;
    writeln!(stdout, "path: {}", node.node.path).map_err(io_error)?;
    if let Some(owner) = &node.node.owner {
        writeln!(stdout, "owner: {owner}").map_err(io_error)?;
    }
    if let Some(span) = &node.node.span {
        writeln!(
            stdout,
            "span: {}:{}:{}-{}:{}",
            span.path, span.start_line, span.start_column, span.end_line, span.end_column
        )
        .map_err(io_error)?;
    }
    if let Some(attributes) = &node.node.attributes {
        writeln!(
            stdout,
            "attributes: {}",
            serde_json::to_string(attributes).map_err(|error| error.to_string())?
        )
        .map_err(io_error)?;
    }
    Ok(())
}

// Paths, symbol names and source previews can all contain terminal controls.
fn terminal_text(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_control()
            || matches!(ch, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            safe.extend(ch.escape_debug());
        } else {
            safe.push(ch);
        }
    }
    safe
}

pub fn grep(arguments: &[String], stdout: &mut dyn Write, output: Output) -> Result<(), String> {
    let GrepArguments {
        repository,
        snapshot,
        pattern,
        path_prefix,
        fixed,
        ignore_case,
        limit,
        json,
        state,
    } = parse_grep_options(arguments)?;
    let (root, state) = resolve_repository(repository.as_deref(), state)?;
    let store = Store::new(state);
    output.verbose(format_args!(
        "Searching indexed files in {root:?} without refreshing"
    ));
    output.detail(format_args!(
        "snapshot={:?} fixed={fixed} ignore_case={ignore_case} limit={limit}",
        snapshot.as_deref().unwrap_or("CURRENT")
    ));
    let lookup = SnapshotLookup::load(&store, snapshot.as_deref().unwrap_or("CURRENT"))
        .map_err(|error| error.to_string())?;
    let result = lookup.grep(
        &root,
        &GrepOptions {
            pattern,
            fixed,
            ignore_case,
            path_prefix,
            max_hits: limit,
        },
    )?;
    output.detail(format_args!(
        "searched={} skipped={} hits={}",
        result.files_searched, result.truncated.files, result.total_hits
    ));
    write_grep_result(stdout, &result, json)
}

fn write_grep_result(
    stdout: &mut dyn Write,
    result: &arcana_index::GrepResult,
    json: bool,
) -> Result<(), String> {
    if json {
        let encoded = serde_json::to_string_pretty(result).map_err(|error| error.to_string())?;
        writeln!(stdout, "{encoded}").map_err(io_error)?;
        return Ok(());
    }
    for group in &result.groups {
        let header = match &group.symbol {
            Some(sym) => format!(
                "{} ({}, {}:{}-{}, in_degree={})",
                sym.qualified_name,
                sym.kind,
                sym.path,
                sym.start_line,
                sym.end_line,
                group.in_degree
            ),
            None => format!("{} (file-level, in_degree=0)", group.path),
        };
        writeln!(stdout, "{}", terminal_text(&header)).map_err(io_error)?;
        for hit in &group.hits {
            writeln!(stdout, "  L{}: {}", hit.line, terminal_text(&hit.text)).map_err(io_error)?;
        }
    }
    if result.truncated.hits > 0 || result.truncated.files > 0 {
        writeln!(
            stdout,
            "# truncated: {} hit(s) omitted, {} file(s) skipped (changed, unavailable, oversized or unsafe) (searched {} indexed file(s))",
            result.truncated.hits, result.truncated.files, result.files_searched
        )
        .map_err(io_error)?;
    }
    Ok(())
}

struct GrepArguments<'a> {
    repository: Option<String>,
    snapshot: Option<String>,
    pattern: String,
    path_prefix: Option<String>,
    fixed: bool,
    ignore_case: bool,
    limit: usize,
    json: bool,
    state: Option<&'a str>,
}

#[derive(Default)]
struct GrepFlags {
    repository: Option<String>,
    snapshot: Option<String>,
    path_prefix: Option<String>,
    fixed: bool,
    ignore_case: bool,
    limit: usize,
    json: bool,
}

impl GrepFlags {
    fn set(&mut self, argument: &str, parser: &mut Parser<'_>) -> Result<(), String> {
        match argument {
            "fixed" | "F" => self.fixed = parser.boolean("--fixed")?,
            "ignore-case" | "i" => self.ignore_case = parser.boolean("--ignore-case")?,
            "json" => self.json = parser.boolean("--json")?,
            _ => self.set_value(argument, parser)?,
        }
        Ok(())
    }

    fn set_value(&mut self, argument: &str, parser: &mut Parser<'_>) -> Result<(), String> {
        match argument {
            "state" => parser.set_state()?,
            "repo" => self.repository = Some(parser.value("--repo")?.to_owned()),
            "snapshot" => self.snapshot = Some(parser.value("--snapshot")?.to_owned()),
            "in" | "path" => self.path_prefix = Some(parser.value("--in")?.to_owned()),
            "limit" => self.limit = grep_limit(parser)?,
            _ => return Err(format!("unknown flag --{argument} for grep")),
        }
        Ok(())
    }
}

fn grep_limit(parser: &mut Parser<'_>) -> Result<usize, String> {
    let limit = parse_usize("--limit", parser.value("--limit")?)?;
    if limit == 0 || limit > MAX_GREP_LIMIT {
        return Err(format!("--limit must be between 1 and {MAX_GREP_LIMIT}"));
    }
    Ok(limit)
}

fn parse_grep_options(arguments: &[String]) -> Result<GrepArguments<'_>, String> {
    let mut flags = GrepFlags {
        limit: DEFAULT_GREP_LIMIT,
        ..Default::default()
    };
    let mut pattern = None;
    let mut parser = Parser::new(arguments);
    while let Some(argument) = parser.next() {
        if parser.is_option() {
            flags.set(argument, &mut parser)?;
        } else if pattern.is_none() {
            pattern = Some(argument.to_owned());
        } else {
            return Err(format!("unexpected argument {argument:?}"));
        }
    }
    let pattern = pattern
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "grep requires a pattern".to_owned())?;
    Ok(GrepArguments {
        repository: flags.repository,
        snapshot: flags.snapshot,
        pattern,
        path_prefix: flags.path_prefix,
        fixed: flags.fixed,
        ignore_case: flags.ignore_case,
        limit: flags.limit,
        json: flags.json,
        state: parser.state,
    })
}

fn relationships(
    lookup: &SnapshotLookup,
    options: &LookupOptions,
    stdout: &mut dyn Write,
    calls_only: bool,
    output: &Output,
) -> Result<(), String> {
    let references = if calls_only {
        lookup.calls(&options.term, options.limit)
    } else {
        lookup.refs(&options.term, options.limit)
    }
    .map_err(|error| error.to_string())?;
    output.detail(format_args!(
        "matching relationships={} limit={}",
        references.len(),
        options.limit
    ));
    output.detail(format_args!(
        "matching relationships={} limit={}",
        references.len(),
        options.limit
    ));
    if options.json {
        let items: Vec<_> = references.iter().map(reference_json).collect();
        let encoded = serde_json::to_string_pretty(&items).map_err(|error| error.to_string())?;
        writeln!(stdout, "{encoded}").map_err(io_error)?;
        return Ok(());
    }
    let node = lookup
        .resolve(&options.term)
        .map_err(|error| error.to_string())?;
    let unresolved_candidates = lookup
        .unresolved_candidate_count(&node, calls_only)
        .map_err(|error| error.to_string())?;
    for reference in references {
        write_reference(stdout, reference)?;
    }
    if unresolved_candidates > 0 {
        let kind = if calls_only { "call" } else { "reference" };
        writeln!(
            stdout,
            "# warning: {unresolved_candidates} unresolved {kind} candidate(s) match '{}'; results may be incomplete",
            node.node.name
        )
        .map_err(io_error)?;
    }
    Ok(())
}

fn write_reference(output: &mut dyn Write, reference: LookupReference) -> Result<(), String> {
    match reference {
        LookupReference::Edge(value) => {
            let (direction, other) = match value.direction {
                LookupDirection::Outgoing => ("out", value.target),
                LookupDirection::Incoming => ("in", value.source),
            };
            let other_id = match value.direction {
                LookupDirection::Outgoing => &value.edge.target,
                LookupDirection::Incoming => &value.edge.source,
            };
            let label = other
                .as_ref()
                .map(|node| node.node.qualified_name.as_str())
                .unwrap_or("<external>");
            writeln!(
                output,
                "{direction}\t{}\t{label}\t{other_id}\t{}",
                value.edge.relation, value.language
            )
            .map_err(io_error)
        }
        LookupReference::Unresolved(value) => writeln!(
            output,
            "out\t{}\t? {}\t{}\t{}",
            value.record.relation, value.record.expression, value.record.reason, value.language
        )
        .map_err(io_error),
    }
}

fn write_node_line(output: &mut dyn Write, node: &LookupNode) -> Result<(), String> {
    let location = node.node.span.as_ref().map_or_else(
        || node.node.path.clone(),
        |span| format!("{}:{}", span.path, span.start_line),
    );
    writeln!(
        output,
        "{}\t{}\t{}\t{}\t{}",
        node.node.id,
        node.languages.join(","),
        node.node.kind,
        node.node.qualified_name,
        location
    )
    .map_err(io_error)
}

fn node_json(entry: &LookupNode) -> serde_json::Value {
    serde_json::json!({
        "id": entry.node.id,
        "language": entry.primary_language(),
        "languages": entry.languages,
        "kind": entry.node.kind,
        "name": entry.node.name,
        "qualified_name": entry.node.qualified_name,
        "path": entry.node.path,
        "owner": entry.node.owner,
        "span": entry.node.span.as_ref().map(|span| serde_json::json!({
            "path": span.path,
            "start_line": span.start_line,
            "start_column": span.start_column,
            "end_line": span.end_line,
            "end_column": span.end_column,
        })),
    })
}

fn reference_json(reference: &LookupReference) -> serde_json::Value {
    match reference {
        LookupReference::Edge(value) => {
            let (direction, other) = match value.direction {
                LookupDirection::Outgoing => ("out", value.target.as_ref()),
                LookupDirection::Incoming => ("in", value.source.as_ref()),
            };
            let other_id = match value.direction {
                LookupDirection::Outgoing => &value.edge.target,
                LookupDirection::Incoming => &value.edge.source,
            };
            serde_json::json!({
                "kind": "edge",
                "direction": direction,
                "relation": value.edge.relation,
                "language": value.language,
                "other_id": other_id,
                "other_qualified_name": other.map(|node| node.node.qualified_name.as_str()),
                "other_path": other.map(|node| node.node.path.as_str()),
            })
        }
        LookupReference::Unresolved(value) => serde_json::json!({
            "kind": "unresolved",
            "direction": "out",
            "relation": value.record.relation,
            "language": value.language,
            "expression": value.record.expression,
            "reason": value.record.reason,
        }),
    }
}

struct LookupOptions {
    repository: Option<String>,
    state: Option<String>,
    snapshot: String,
    limit: usize,
    term: String,
    filter: FindFilter,
    no_refresh: bool,
    json: bool,
}

struct LookupFlags {
    repository: Option<String>,
    snapshot: Option<String>,
    limit: usize,
    filter: FindFilter,
    no_refresh: bool,
    json: bool,
}

impl Default for LookupFlags {
    fn default() -> Self {
        Self {
            repository: None,
            snapshot: None,
            limit: DEFAULT_LIMIT,
            filter: FindFilter::default(),
            no_refresh: false,
            json: false,
        }
    }
}

impl LookupFlags {
    fn set(
        &mut self,
        argument: &str,
        parser: &mut Parser<'_>,
        allow_limit: bool,
        allow_filters: bool,
    ) -> Result<bool, String> {
        match argument {
            "state" => parser.set_state()?,
            "repo" => self.repository = Some(parser.value("--repo")?.to_owned()),
            "snapshot" => self.snapshot = Some(parser.value("--snapshot")?.to_owned()),
            "limit" if allow_limit => {
                self.limit = parse_usize("--limit", parser.value("--limit")?)?
            }
            _ => return self.set_display(argument, parser, allow_filters),
        }
        Ok(true)
    }

    fn set_display(
        &mut self,
        argument: &str,
        parser: &mut Parser<'_>,
        allow_filters: bool,
    ) -> Result<bool, String> {
        match argument {
            "no-refresh" => self.no_refresh = parser.boolean("--no-refresh")?,
            "json" => self.json = parser.boolean("--json")?,
            _ if allow_filters => return set_lookup_filter(argument, parser, &mut self.filter),
            _ => return Ok(false),
        }
        Ok(true)
    }
}

fn parse_options(
    command: &str,
    arguments: &[String],
    selector: Option<&str>,
) -> Result<LookupOptions, String> {
    let mut parser = Parser::new(arguments);
    let mut flags = LookupFlags::default();
    let mut term = selector.map(str::to_owned);
    while let Some(argument) = parser.next() {
        if parser.is_option() {
            if selector.is_some()
                && matches!(argument, "repo" | "state" | "snapshot" | "no-refresh")
            {
                return Err(format!("cannot override pinned lookup with {argument:?}"));
            }
            if !flags.set(argument, &mut parser, command != "show", command == "find")? {
                return Err(format!("unknown {command} option {argument:?}"));
            }
        } else if term.is_none() {
            term = Some(argument.to_owned());
        } else {
            return Err(format!("unexpected {command} argument {argument:?}"));
        }
    }
    parser.finish()?;
    if flags.limit > MAX_LIMIT {
        return Err(format!("--limit must not exceed {MAX_LIMIT}"));
    }
    Ok(LookupOptions {
        state: parser.state.map(str::to_owned),
        repository: flags.repository,
        // Even an explicit CURRENT selects the stored publication without scanning.
        no_refresh: flags.no_refresh || flags.snapshot.is_some(),
        snapshot: flags.snapshot.unwrap_or_else(|| "CURRENT".to_owned()),
        limit: flags.limit,
        term: term.ok_or_else(|| format!("{command} requires a query or node selector"))?,
        filter: flags.filter,
        json: flags.json,
    })
}

fn set_lookup_filter(
    argument: &str,
    parser: &mut Parser<'_>,
    filter: &mut FindFilter,
) -> Result<bool, String> {
    match argument {
        "kind" => filter.kind = Some(parser.value("--kind")?.to_owned()),
        "lang" | "language" => filter.language = Some(parser.value("--lang")?.to_owned()),
        "path" => filter.path = Some(parser.value("--path")?.to_owned()),
        "all" => filter.include_locals = parser.boolean("--all")?,
        _ => return Ok(false),
    }
    Ok(true)
}

fn prepare_store(options: &LookupOptions, output: &Output) -> Result<Store, String> {
    let (root, state) =
        resolve_repository(options.repository.as_deref(), options.state.as_deref())?;
    output.detail(format_args!(
        "state={state:?} snapshot={:?}",
        options.snapshot
    ));
    if !options.no_refresh && state.join("source-state-v1").is_file() {
        output.verbose("Checking for changes before reading CURRENT");
        let arcana = Arcana::open_at(&root, &state, None).map_err(|error| error.to_string())?;
        let report = arcana
            .refresh_for_query()
            .map_err(|error| error.to_string())?;
        output.detail(format_args!(
            "changed files={} snapshot={}",
            report.changed.len(),
            report.snapshot_id
        ));
    } else {
        output.verbose(format_args!(
            "Reading a published snapshot without refreshing"
        ));
    }
    Ok(Store::new(state))
}

fn io_error(error: std::io::Error) -> String {
    error.to_string()
}
