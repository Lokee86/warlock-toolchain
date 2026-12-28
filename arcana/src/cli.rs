use std::fmt;
use std::path::PathBuf;

use crate::repository::RelationKind;
use crate::vector::DEFAULT_ENDPOINT;

pub const USAGE: &str = "Usage: arcana [--state DIRECTORY] COMMAND [OPTIONS]

Repository analysis
    init          Initialize a repository and publish the first index and graph
    scan          Incrementally refresh both products in one transaction
    rebuild       Force a fresh index and graph
    watch         Follow changes using the same writer
    status        Show the selected generation, semantic ID and freshness
    doctor        Verify the store and adapter runtimes
    languages     Inspect or configure language selection
    inspect       Inspect an artifact
    export        Export facts
    gc            Preview or apply reclamation
    consumer      Manage post-publication consumers

Direct lookup
    find, show, refs, calls, grep

Graph queries
    query --name NAME [--reverse] [--relation LABEL]
    impact (--node ID --generation G | --name NAME) [--kind KIND] [--path PATH]
           [--relation LABEL]... [--max-depth N] [--limit N] [--json]
    protocol      Serve arcana.query.v1 over JSON Lines
    vectorize [--endpoint URL] [--batch-size N] [--batch-concurrency N]
    semantic-query --query TEXT [--expected-generation G] [--endpoint URL] [--limit N] [--json]

Select a checkout with --repo DIRECTORY. An explicit --state DIRECTORY takes
precedence over ARCANA_STATE_DIR and the default .warlock/arcana. For query,
impact and protocol, select an immutable --generation G or a standalone
--snapshot DIRECTORY. Without a selector, open the current pair.

Standalone artifacts
    import-facts --facts FILE --output NEW-DIRECTORY [--adapter NAME] [--adapter-version VERSION]
    update-facts --base MANIFEST --facts FILE --changed PATH... --output NEW-DIRECTORY
    query --graph FILE --catalogue FILE --name NAME [--reverse] [--relation LABEL]
    benchmark     Compare overlays with packed snapshot rebuilds

Options
    -h, --help       Print this help
    -V, --version    Print version information";

#[derive(Debug)]
pub enum Command {
    Help,
    Version,
    Benchmark(Vec<String>),
    ImportFacts(ImportFactsCommand),
    UpdateFacts(UpdateFactsCommand),
    Repository(Vec<String>),
    SnapshotQuery(SnapshotQueryCommand),
    Status(StatusCommand),
    Query(QueryCommand),
    Impact(ImpactCommand),
    Protocol(ProtocolCommand),
    Vectorize(VectorizeCommand),
    SemanticQuery(SemanticQueryCommand),
}

#[derive(Debug)]
pub struct ImportFactsCommand {
    pub facts: PathBuf,
    pub output: PathBuf,
    pub adapter_name: String,
    pub adapter_version: String,
}

#[derive(Debug)]
pub struct UpdateFactsCommand {
    pub base: PathBuf,
    pub facts: PathBuf,
    pub changed: Vec<String>,
    pub output: PathBuf,
}

#[derive(Debug)]
pub struct SnapshotQueryCommand {
    pub selection: GraphSelection,
    pub name: String,
    pub reverse: bool,
    pub relation: Option<RelationKind>,
}

#[derive(Debug)]
pub enum GraphSelection {
    Managed {
        repo: PathBuf,
        state: PathBuf,
        generation: Option<String>,
    },
    Artifact(PathBuf),
}

#[derive(Debug)]
pub struct StatusCommand {
    pub repo: PathBuf,
    pub state: PathBuf,
    pub json: bool,
}

#[derive(Debug)]
pub struct QueryCommand {
    pub graph: PathBuf,
    pub catalogue: PathBuf,
    pub name: String,
    pub reverse: bool,
    pub relation: Option<RelationKind>,
}

#[derive(Debug)]
pub struct ImpactCommand {
    pub selection: GraphSelection,
    pub node: Option<u32>,
    pub name: Option<String>,
    pub kind: Option<String>,
    pub path: Option<String>,
    pub relations: Vec<RelationKind>,
    pub max_depth: Option<usize>,
    pub limit: Option<usize>,
    pub json: bool,
}

#[derive(Debug)]
pub struct ProtocolCommand {
    pub selection: GraphSelection,
}

#[derive(Debug)]
pub struct VectorizeCommand {
    pub repo: PathBuf,
    pub state: PathBuf,
    pub endpoint: String,
    pub batch_size: usize,
    pub batch_concurrency: usize,
}

#[derive(Debug)]
pub struct SemanticQueryCommand {
    pub repo: PathBuf,
    pub state: PathBuf,
    pub expected_generation: Option<String>,
    pub endpoint: String,
    pub query: String,
    pub limit: usize,
    pub json: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CliParseError {
    MissingValue(String),
    MissingRequired(&'static str),
    UnknownFlag(String),
    UnexpectedArgument(String),
    InvalidRelation(String),
    InvalidNumber { option: String, value: String },
}

impl fmt::Display for CliParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingValue(option) => write!(formatter, "missing value for {option}"),
            Self::MissingRequired(option) => write!(formatter, "missing required option {option}"),
            Self::UnknownFlag(flag) => write!(formatter, "unknown flag '{flag}'"),
            Self::UnexpectedArgument(argument) => {
                write!(formatter, "unexpected argument '{argument}'")
            }
            Self::InvalidRelation(relation) => write!(formatter, "unknown relation '{relation}'"),
            Self::InvalidNumber { option, value } => {
                write!(formatter, "invalid value {value:?} for {option}")
            }
        }
    }
}

impl std::error::Error for CliParseError {}

pub fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Command, CliParseError> {
    let mut arguments = arguments.into_iter().collect::<Vec<_>>();
    normalize_state_arguments(&mut arguments)?;
    let mut arguments = arguments.into_iter();
    let Some(command) = arguments.next() else {
        return Ok(Command::Help);
    };
    let rest = arguments.collect::<Vec<_>>();
    match command.as_str() {
        "-h" | "--help" if rest.is_empty() => Ok(Command::Help),
        "-V" | "--version" if rest.is_empty() => Ok(Command::Version),
        "benchmark" => Ok(Command::Benchmark(rest)),
        "import-facts" => Ok(Command::ImportFacts(parse_import_facts(rest)?)),
        "update-facts" => Ok(Command::UpdateFacts(parse_update_facts(rest)?)),
        "init" | "scan" | "rebuild" | "watch" | "doctor" | "languages" | "inspect" | "export"
        | "gc" | "consumer" | "find" | "show" | "refs" | "calls" | "grep" => Ok(
            Command::Repository(std::iter::once(command).chain(rest).collect()),
        ),
        "status" => Ok(Command::Status(parse_status(rest)?)),
        _ => parse_leaf_command(&command, rest),
    }
}

fn normalize_state_arguments(arguments: &mut [String]) -> Result<(), CliParseError> {
    fn state_width(flag: &str) -> usize {
        match flag {
            "--state" => 2,
            other if other.starts_with("--state=") => 1,
            _ => 0,
        }
    }
    let position = arguments.first().map_or(0, |first| state_width(first));
    if position > 0 {
        if position >= arguments.len() {
            return Err(CliParseError::MissingRequired("command"));
        }
        arguments[..=position].rotate_right(1);
    }
    // Subcommand dispatch consumes its verb first. Keep a global state flag
    // immediately after that verb, ahead of any opaque consumer arguments.
    let width = arguments.get(1).map_or(0, |flag| state_width(flag));
    if matches!(
        arguments.first().map(String::as_str),
        Some("consumer" | "languages")
    ) && width > 0
        && arguments
            .get(1 + width)
            .is_some_and(|verb| !verb.starts_with('-'))
    {
        arguments[1..=1 + width].rotate_right(1);
    }
    Ok(())
}

fn parse_leaf_command(command: &str, rest: Vec<String>) -> Result<Command, CliParseError> {
    match command {
        "query" => parse_query(rest),
        "impact" => Ok(Command::Impact(parse_impact(rest)?)),
        "protocol" => Ok(Command::Protocol(parse_protocol(rest)?)),
        "vectorize" => Ok(Command::Vectorize(parse_vectorize(rest)?)),
        "semantic-query" => Ok(Command::SemanticQuery(parse_semantic_query(rest)?)),
        argument => Err(CliParseError::UnexpectedArgument(argument.to_owned())),
    }
}

fn parse_import_facts(arguments: Vec<String>) -> Result<ImportFactsCommand, CliParseError> {
    let mut facts = None;
    let mut output = None;
    let mut adapter_name = None;
    let mut adapter_version = None;
    parse_options(arguments, |option, value| match option {
        "--facts" => set_path(&mut facts, value.as_deref(), "--facts"),
        "--output" => set_path(&mut output, value.as_deref(), "--output"),
        "--adapter" => set_string(&mut adapter_name, value.as_deref(), "--adapter"),
        "--adapter-version" => {
            set_string(&mut adapter_version, value.as_deref(), "--adapter-version")
        }
        option => Err(CliParseError::UnknownFlag(option.to_owned())),
    })?;
    Ok(ImportFactsCommand {
        facts: facts.ok_or(CliParseError::MissingRequired("--facts"))?,
        output: output.ok_or(CliParseError::MissingRequired("--output"))?,
        adapter_name: adapter_name.unwrap_or_else(|| "manual".to_owned()),
        adapter_version: adapter_version.unwrap_or_else(|| "1".to_owned()),
    })
}

fn parse_update_facts(arguments: Vec<String>) -> Result<UpdateFactsCommand, CliParseError> {
    let mut base = None;
    let mut facts = None;
    let mut changed = Vec::new();
    let mut output = None;
    parse_options(arguments, |option, value| match option {
        "--base" => set_path(&mut base, value.as_deref(), "--base"),
        "--facts" => set_path(&mut facts, value.as_deref(), "--facts"),
        "--changed" => {
            changed.push(value.ok_or_else(|| CliParseError::MissingValue("--changed".to_owned()))?);
            Ok(())
        }
        "--output" => set_path(&mut output, value.as_deref(), "--output"),
        option => Err(CliParseError::UnknownFlag(option.to_owned())),
    })?;
    if changed.is_empty() {
        return Err(CliParseError::MissingRequired("--changed"));
    }
    Ok(UpdateFactsCommand {
        base: base.ok_or(CliParseError::MissingRequired("--base"))?,
        facts: facts.ok_or(CliParseError::MissingRequired("--facts"))?,
        changed,
        output: output.ok_or(CliParseError::MissingRequired("--output"))?,
    })
}

fn parse_status(arguments: Vec<String>) -> Result<StatusCommand, CliParseError> {
    let mut repo = None;
    let mut state = None;
    let mut json = false;
    parse_options(arguments, |option, value| match option {
        "--repo" => set_path(&mut repo, value.as_deref(), "--repo"),
        "--state" => set_path(&mut state, value.as_deref(), "--state"),
        "--json" if value.is_none() => {
            json = true;
            Ok(())
        }
        option => Err(CliParseError::UnknownFlag(option.to_owned())),
    })?;
    let (repo, state) = selected_state(repo, state)?;
    Ok(StatusCommand { state, repo, json })
}

fn parse_query(arguments: Vec<String>) -> Result<Command, CliParseError> {
    let mut selector = Selector::default();
    let mut graph = None;
    let mut catalogue = None;
    let mut name = None;
    let mut reverse = false;
    let mut relation = None;
    parse_options(arguments, |option, value| match option {
        "--graph" => set_path(&mut graph, value.as_deref(), "--graph"),
        "--catalogue" => set_path(&mut catalogue, value.as_deref(), "--catalogue"),
        "--name" => set_string(&mut name, value.as_deref(), "--name"),
        "--relation" => {
            let value = value
                .as_deref()
                .ok_or(CliParseError::MissingValue("--relation".to_owned()))?;
            relation = Some(parse_relation(value)?);
            Ok(())
        }
        "--reverse" if value.is_none() => {
            reverse = true;
            Ok(())
        }
        option => selector.option(option, value.as_deref()),
    })?;
    let name = name.ok_or(CliParseError::MissingRequired("--name"));
    if graph.is_none() && catalogue.is_none() {
        return Ok(Command::SnapshotQuery(SnapshotQueryCommand {
            selection: selector.finish()?,
            name: name?,
            reverse,
            relation,
        }));
    }
    selector.reject_mixed()?;
    Ok(Command::Query(QueryCommand {
        graph: graph.ok_or(CliParseError::MissingRequired("--graph"))?,
        catalogue: catalogue.ok_or(CliParseError::MissingRequired("--catalogue"))?,
        name: name?,
        reverse,
        relation,
    }))
}

fn parse_impact(arguments: Vec<String>) -> Result<ImpactCommand, CliParseError> {
    let mut selector = Selector::default();
    let mut node = None;
    let mut name = None;
    let mut kind = None;
    let mut path = None;
    let mut relations = Vec::new();
    let mut max_depth = None;
    let mut limit = None;
    let mut json = false;
    parse_options(arguments, |option, value| match option {
        "--node" => set_u32(&mut node, value.as_deref(), "--node"),
        "--name" => set_string(&mut name, value.as_deref(), "--name"),
        "--kind" => set_string(&mut kind, value.as_deref(), "--kind"),
        "--path" => set_string(&mut path, value.as_deref(), "--path"),
        "--relation" => {
            let value = value
                .as_deref()
                .ok_or_else(|| CliParseError::MissingValue("--relation".to_owned()))?;
            relations.push(parse_relation(value)?);
            Ok(())
        }
        "--max-depth" => set_usize(&mut max_depth, value.as_deref(), "--max-depth"),
        "--limit" => set_usize(&mut limit, value.as_deref(), "--limit"),
        "--json" if value.is_none() => {
            json = true;
            Ok(())
        }
        option => selector.option(option, value.as_deref()),
    })?;
    if node.is_some() == name.is_some() {
        return Err(CliParseError::MissingRequired(
            "exactly one of --node <ID> or --name <NAME>",
        ));
    }
    if node.is_some() && selector.snapshot.is_none() && selector.generation.is_none() {
        return Err(CliParseError::MissingRequired(
            "--generation for a graph-local --node",
        ));
    }
    Ok(ImpactCommand {
        selection: selector.finish()?,
        node,
        name,
        kind,
        path,
        relations,
        max_depth,
        limit,
        json,
    })
}

fn parse_protocol(arguments: Vec<String>) -> Result<ProtocolCommand, CliParseError> {
    let mut selector = Selector::default();
    parse_options(arguments, |option, value| {
        selector.option(option, value.as_deref())
    })?;
    Ok(ProtocolCommand {
        selection: selector.finish()?,
    })
}

fn parse_vectorize(arguments: Vec<String>) -> Result<VectorizeCommand, CliParseError> {
    let mut state = None;
    let mut repo = None;
    let mut endpoint = None;
    let mut batch_size = None;
    let mut batch_concurrency = None;
    parse_options(arguments, |option, value| match option {
        "--repo" => set_path(&mut repo, value.as_deref(), "--repo"),
        "--state" => set_path(&mut state, value.as_deref(), "--state"),
        "--endpoint" => set_string(&mut endpoint, value.as_deref(), "--endpoint"),
        "--batch-size" => set_usize(&mut batch_size, value.as_deref(), "--batch-size"),
        "--batch-concurrency" => set_usize(
            &mut batch_concurrency,
            value.as_deref(),
            "--batch-concurrency",
        ),
        option => Err(CliParseError::UnknownFlag(option.to_owned())),
    })?;
    let (repo, state) = selected_state(repo, state)?;
    Ok(VectorizeCommand {
        state,
        repo,
        endpoint: endpoint.unwrap_or_else(|| DEFAULT_ENDPOINT.to_owned()),
        batch_size: batch_size.unwrap_or(32),
        batch_concurrency: batch_concurrency.unwrap_or(1),
    })
}

fn parse_semantic_query(arguments: Vec<String>) -> Result<SemanticQueryCommand, CliParseError> {
    let mut state = None;
    let mut repo = None;
    let mut expected_generation = None;
    let mut endpoint = None;
    let mut query = None;
    let mut limit = None;
    let mut json = false;
    parse_options(arguments, |option, value| match option {
        "--repo" => set_path(&mut repo, value.as_deref(), "--repo"),
        "--state" => set_path(&mut state, value.as_deref(), "--state"),
        "--expected-generation" => set_string(
            &mut expected_generation,
            value.as_deref(),
            "--expected-generation",
        ),
        "--endpoint" => set_string(&mut endpoint, value.as_deref(), "--endpoint"),
        "--query" => set_string(&mut query, value.as_deref(), "--query"),
        "--limit" => set_usize(&mut limit, value.as_deref(), "--limit"),
        "--json" if value.is_none() => {
            json = true;
            Ok(())
        }
        option => Err(CliParseError::UnknownFlag(option.to_owned())),
    })?;
    let (repo, state) = selected_state(repo, state)?;
    Ok(SemanticQueryCommand {
        state,
        repo,
        expected_generation,
        endpoint: endpoint.unwrap_or_else(|| DEFAULT_ENDPOINT.to_owned()),
        query: query.ok_or(CliParseError::MissingRequired("--query"))?,
        limit: limit.unwrap_or(10),
        json,
    })
}

fn selected_state(
    repo: Option<PathBuf>,
    base: Option<PathBuf>,
) -> Result<(PathBuf, PathBuf), CliParseError> {
    // The common resolver walks configured ancestors when no checkout was
    // given, while still allowing status on an uninitialized directory.
    crate::commands::repository::init_repository(
        repo.as_deref().and_then(std::path::Path::to_str),
        base.as_deref().and_then(std::path::Path::to_str),
    )
    .map_err(CliParseError::UnexpectedArgument)
}

#[derive(Default)]
struct Selector {
    repo: Option<PathBuf>,
    state: Option<PathBuf>,
    snapshot: Option<PathBuf>,
    generation: Option<String>,
}

impl Selector {
    fn option(&mut self, name: &str, value: Option<&str>) -> Result<(), CliParseError> {
        match name {
            "--repo" => set_path(&mut self.repo, value, "--repo"),
            "--state" => set_path(&mut self.state, value, "--state"),
            "--snapshot" => set_path(&mut self.snapshot, value, "--snapshot"),
            "--generation" => set_string(&mut self.generation, value, "--generation"),
            _ => Err(CliParseError::UnknownFlag(name.to_owned())),
        }
    }

    fn reject_mixed(&self) -> Result<(), CliParseError> {
        if self.repo.is_some()
            || self.state.is_some()
            || self.generation.is_some()
            || self.snapshot.is_some()
        {
            return Err(CliParseError::UnexpectedArgument(
                "conflicting graph selectors".into(),
            ));
        }
        Ok(())
    }

    fn finish(mut self) -> Result<GraphSelection, CliParseError> {
        if let Some(snapshot) = self.snapshot.take() {
            self.reject_mixed()?;
            return Ok(GraphSelection::Artifact(snapshot));
        }
        let (repo, state) = selected_state(self.repo, self.state)?;
        Ok(GraphSelection::Managed {
            repo,
            state,
            generation: self.generation,
        })
    }
}

fn parse_options<F>(arguments: Vec<String>, mut parse: F) -> Result<(), CliParseError>
where
    F: FnMut(&str, Option<String>) -> Result<(), CliParseError>,
{
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        if !argument.starts_with('-') {
            return Err(CliParseError::UnexpectedArgument(argument));
        }
        let (option, inline) = argument
            .split_once('=')
            .map_or((argument.as_str(), None), |(option, value)| {
                (option, Some(value))
            });
        if matches!(option, "--reverse" | "--json") {
            parse(option, inline.map(str::to_owned))?;
            continue;
        }
        let value = match inline {
            Some(value) if !value.is_empty() => Some(value.to_owned()),
            Some(_) => return Err(CliParseError::MissingValue(option.to_owned())),
            None => match arguments.next() {
                Some(value) if !value.starts_with('-') => Some(value),
                Some(value) => return Err(CliParseError::UnexpectedArgument(value)),
                None => None,
            },
        };
        parse(option, value)?;
    }
    Ok(())
}

fn set_path(
    destination: &mut Option<PathBuf>,
    value: Option<&str>,
    option: &'static str,
) -> Result<(), CliParseError> {
    let value = value.ok_or(CliParseError::MissingValue(option.to_owned()))?;
    if destination.replace(PathBuf::from(value)).is_some() {
        return Err(CliParseError::UnexpectedArgument(format!(
            "duplicate {option}"
        )));
    }
    Ok(())
}

fn set_string(
    destination: &mut Option<String>,
    value: Option<&str>,
    option: &'static str,
) -> Result<(), CliParseError> {
    let value = value.ok_or(CliParseError::MissingValue(option.to_owned()))?;
    if destination.replace(value.to_owned()).is_some() {
        return Err(CliParseError::UnexpectedArgument(format!(
            "duplicate {option}"
        )));
    }
    Ok(())
}

fn set_u32(
    destination: &mut Option<u32>,
    value: Option<&str>,
    option: &'static str,
) -> Result<(), CliParseError> {
    let value = value.ok_or(CliParseError::MissingValue(option.to_owned()))?;
    let parsed = value.parse().map_err(|_| CliParseError::InvalidNumber {
        option: option.to_owned(),
        value: value.to_owned(),
    })?;
    if destination.replace(parsed).is_some() {
        return Err(CliParseError::UnexpectedArgument(format!(
            "duplicate {option}"
        )));
    }
    Ok(())
}

fn set_usize(
    destination: &mut Option<usize>,
    value: Option<&str>,
    option: &'static str,
) -> Result<(), CliParseError> {
    let value = value.ok_or(CliParseError::MissingValue(option.to_owned()))?;
    let parsed = value.parse().map_err(|_| CliParseError::InvalidNumber {
        option: option.to_owned(),
        value: value.to_owned(),
    })?;
    if parsed == 0 {
        return Err(CliParseError::InvalidNumber {
            option: option.to_owned(),
            value: value.to_owned(),
        });
    }
    if destination.replace(parsed).is_some() {
        return Err(CliParseError::UnexpectedArgument(format!(
            "duplicate {option}"
        )));
    }
    Ok(())
}

fn parse_relation(value: &str) -> Result<RelationKind, CliParseError> {
    match value {
        "contains" => Ok(RelationKind::Contains),
        "defines" => Ok(RelationKind::Defines),
        "references" => Ok(RelationKind::References),
        "imports" => Ok(RelationKind::Imports),
        "calls" => Ok(RelationKind::Calls),
        "possible-calls" => Ok(RelationKind::PossibleCalls),
        "passes-to" => Ok(RelationKind::PassesTo),
        "converts-to" => Ok(RelationKind::ConvertsTo),
        "implements" => Ok(RelationKind::Implements),
        "uses-trait" => Ok(RelationKind::UsesTrait),
        "overrides" => Ok(RelationKind::Overrides),
        "reads" => Ok(RelationKind::Reads),
        "writes" => Ok(RelationKind::Writes),
        "annotates" => Ok(RelationKind::Annotates),
        "extends" => Ok(RelationKind::Extends),
        "includes" => Ok(RelationKind::Includes),
        "depends-on" => Ok(RelationKind::DependsOn),
        "tests" => Ok(RelationKind::Tests),
        "documents" => Ok(RelationKind::Documents),
        "generates" => Ok(RelationKind::Generates),
        value => Err(CliParseError::InvalidRelation(value.to_owned())),
    }
}

impl GraphSelection {
    pub(crate) fn open(&self) -> std::io::Result<(PathBuf, Option<crate::publication::Pin>)> {
        match self {
            Self::Managed {
                repo,
                state,
                generation,
            } => {
                let pin = crate::publication::pin_repository_for_query(
                    repo,
                    state,
                    generation.as_deref(),
                )?;
                Ok((pin.graph.clone(), Some(pin)))
            }
            Self::Artifact(path) => Ok((
                path.clone(),
                crate::publication::pin_graph_path_for_query(path)?,
            )),
        }
    }
}
