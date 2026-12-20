use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{EdgeRecord, SourceSpan, UnresolvedRecord};

use super::http::{HttpContract, HttpProducer};
use super::model::{Library, Node, SourceFile, SourceIndex};
use super::source::collect_source_files;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct FileInterstackContribution {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) constants: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) http_providers: BTreeMap<String, Vec<HttpProducer>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) http_contracts: Vec<HttpContract>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) http_provider_sources: Vec<HttpProducer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) http_client_sources: Vec<HttpProducer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) nodes: Vec<Node>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) edges: Vec<EdgeRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) unresolved: Vec<UnresolvedRecord>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) used_constants: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) used_http_providers: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) uses_global_callables: bool,
}

impl FileInterstackContribution {
    pub(crate) fn is_empty(&self) -> bool {
        self.constants.is_empty()
            && self.http_providers.is_empty()
            && self.http_contracts.is_empty()
            && self.http_provider_sources.is_empty()
            && self.http_client_sources.is_empty()
            && self.nodes.is_empty()
            && self.edges.is_empty()
            && self.unresolved.is_empty()
            && self.used_constants.is_empty()
            && self.used_http_providers.is_empty()
            && !self.uses_global_callables
    }

    pub(crate) fn has_signals(&self) -> bool {
        !self.constants.is_empty()
            || !self.http_providers.is_empty()
            || !self.http_contracts.is_empty()
            || !self.http_provider_sources.is_empty()
            || !self.http_client_sources.is_empty()
            || !self.nodes.is_empty()
            || !self.edges.is_empty()
            || !self.unresolved.is_empty()
    }

    pub(crate) fn canonicalize(&mut self) {
        for values in self.constants.values_mut() {
            values.sort();
            values.dedup();
        }
        let mut nodes_by_id = BTreeMap::new();
        for node in self.nodes.drain(..) {
            nodes_by_id.insert(node.id.clone(), node);
        }
        self.nodes = nodes_by_id.into_values().collect();

        let mut edges_by_key = BTreeMap::new();
        for edge in self.edges.drain(..) {
            edges_by_key.insert(edge_sort_key(&edge), edge);
        }
        self.edges = edges_by_key.into_values().collect();

        let mut unresolved_by_key = BTreeMap::new();
        for item in self.unresolved.drain(..) {
            unresolved_by_key.insert(unresolved_sort_key(&item), item);
        }
        self.unresolved = unresolved_by_key.into_values().collect();
    }
}

pub(crate) struct ProofInputs {
    pub(crate) signal_files: BTreeSet<String>,
    pub(crate) eligible_files: BTreeSet<String>,
    pub(crate) constants: HashMap<String, HashSet<String>>,
    pub(crate) http_providers: HashMap<String, Vec<HttpProducer>>,
    pub(crate) file_contributions: BTreeMap<String, FileInterstackContribution>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub http_contracts: usize,
    pub http_links: usize,
    pub message_channels: usize,
    pub message_links: usize,
    pub config_keys: usize,
    pub processes: usize,
    pub process_links: usize,
    pub commands: usize,
    pub command_links: usize,
    pub protocols: usize,
    pub protocol_links: usize,
    pub state_paths: usize,
    pub state_links: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolveResult {
    pub repository: String,
    pub nodes: Vec<Node>,
    pub edges: Vec<EdgeRecord>,
    pub unresolved: Vec<UnresolvedRecord>,
    pub summary: Summary,
}

pub(crate) struct Resolver<'a> {
    pub(crate) index: SourceIndex<'a>,
    pub(crate) result: ResolveResult,
    pub(crate) nodes: HashMap<String, Node>,
    pub(crate) edges: HashMap<String, EdgeRecord>,
    pub(crate) unresolved: HashMap<String, UnresolvedRecord>,
    pub(crate) constants: HashMap<String, HashSet<String>>,
    pub(crate) http: Vec<HttpContract>,
    pub(crate) http_sources: Vec<HttpProducer>,
    pub(crate) http_providers: HashMap<String, Vec<HttpProducer>>,
    pub(crate) file_signaled: bool,
    pub(crate) current_contribution: Option<FileInterstackContribution>,
}

pub fn resolve(
    source_root: &Path,
    libraries: &[Library],
) -> Result<ResolveResult, crate::ScanExecutionError> {
    resolve_detailed(source_root, libraries).map(|(result, _)| result)
}

pub(crate) fn resolve_detailed(
    source_root: &Path,
    libraries: &[Library],
) -> Result<(ResolveResult, ProofInputs), crate::ScanExecutionError> {
    let allowed_languages = libraries
        .iter()
        .map(|library| library.language.clone())
        .collect::<HashSet<_>>();
    let source_started = crate::perf::start();
    let files = collect_source_files(source_root, &allowed_languages)?;
    if let Some(source_started) = source_started {
        crate::perf::emit(
            "interstack.source_loading",
            source_started.elapsed(),
            &[("files", files.len() as u64)],
        );
    }
    let repository = libraries
        .iter()
        .find_map(|library| (!library.repository.is_empty()).then(|| library.repository.clone()))
        .unwrap_or_else(|| {
            source_root
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("repository")
                .to_owned()
        });
    let index_started = crate::perf::start();
    let index = SourceIndex::new(libraries);
    if let Some(index_started) = index_started {
        crate::perf::emit(
            "interstack.source_index",
            index_started.elapsed(),
            &[
                ("libraries", libraries.len() as u64),
                (
                    "nodes",
                    libraries
                        .iter()
                        .map(|library| library.nodes.len() as u64)
                        .sum(),
                ),
            ],
        );
    }
    let mut resolver = Resolver {
        index,
        result: ResolveResult {
            repository,
            nodes: Vec::new(),
            edges: Vec::new(),
            unresolved: Vec::new(),
            summary: Summary::default(),
        },
        nodes: HashMap::new(),
        edges: HashMap::new(),
        unresolved: HashMap::new(),
        constants: HashMap::new(),
        http: Vec::new(),
        http_sources: Vec::new(),
        http_providers: HashMap::new(),
        file_signaled: false,
        current_contribution: None,
    };

    let mut signal_files = BTreeSet::new();
    let eligible_files: BTreeSet<String> = files.iter().map(|file| file.path.clone()).collect();
    let mut file_contributions: BTreeMap<String, FileInterstackContribution> = BTreeMap::new();

    let detection_started = crate::perf::start();
    let phase = crate::perf::start();
    for file in &files {
        resolver.file_signaled = false;
        resolver.begin_file_contribution(file_contributions.remove(&file.path));
        resolver.collect_constants(file);
        resolver.store_file_contribution(&file.path, &mut file_contributions);
        if resolver.file_signaled {
            signal_files.insert(file.path.clone());
        }
    }
    if let Some(phase) = phase {
        crate::perf::emit(
            "interstack.constants",
            phase.elapsed(),
            &[("files", files.len() as u64)],
        );
    }
    let phase = crate::perf::start();
    for file in &files {
        resolver.file_signaled = false;
        resolver.begin_file_contribution(file_contributions.remove(&file.path));
        resolver.detect_http_consumers(file);
        resolver.detect_message_consumers(file);
        resolver.store_file_contribution(&file.path, &mut file_contributions);
        if resolver.file_signaled {
            signal_files.insert(file.path.clone());
        }
    }
    if let Some(phase) = phase {
        crate::perf::emit(
            "interstack.consumers",
            phase.elapsed(),
            &[("files", files.len() as u64)],
        );
    }
    let phase = crate::perf::start();
    for file in &files {
        resolver.file_signaled = false;
        resolver.begin_file_contribution(file_contributions.remove(&file.path));
        resolver.collect_http_path_providers(file);
        resolver.store_file_contribution(&file.path, &mut file_contributions);
        if resolver.file_signaled {
            signal_files.insert(file.path.clone());
        }
    }
    if let Some(phase) = phase {
        crate::perf::emit(
            "interstack.http_providers",
            phase.elapsed(),
            &[("files", files.len() as u64)],
        );
    }
    let mut stages = [Duration::ZERO; 6];
    for file in &files {
        resolver.file_signaled = false;
        resolver.begin_file_contribution(file_contributions.remove(&file.path));
        let started = crate::perf::start();
        resolver.detect_http_producers(file);
        if let Some(started) = started {
            stages[0] += started.elapsed();
        }
        let started = crate::perf::start();
        resolver.detect_message_producers(file);
        if let Some(started) = started {
            stages[1] += started.elapsed();
        }
        let started = crate::perf::start();
        resolver.detect_config_reads(file);
        if let Some(started) = started {
            stages[2] += started.elapsed();
        }
        let started = crate::perf::start();
        resolver.detect_boundary_config(file);
        if let Some(started) = started {
            stages[3] += started.elapsed();
        }
        let started = crate::perf::start();
        resolver.detect_process_contracts(file);
        if let Some(started) = started {
            stages[4] += started.elapsed();
        }
        let started = crate::perf::start();
        resolver.detect_state_contracts(file);
        if let Some(started) = started {
            stages[5] += started.elapsed();
        }
        resolver.store_file_contribution(&file.path, &mut file_contributions);
        if resolver.file_signaled {
            signal_files.insert(file.path.clone());
        }
    }
    for contrib in file_contributions.values_mut() {
        contrib.canonicalize();
    }
    if detection_started.is_some() {
        for (label, elapsed) in [
            ("interstack.http_producers", stages[0]),
            ("interstack.message_producers", stages[1]),
            ("interstack.config_reads", stages[2]),
            ("interstack.boundary_config", stages[3]),
            ("interstack.process_contracts", stages[4]),
            ("interstack.state_contracts", stages[5]),
        ] {
            crate::perf::emit(label, elapsed, &[("files", files.len() as u64)]);
        }
    }
    if let Some(detection_started) = detection_started {
        crate::perf::emit(
            "interstack.contract_detection",
            detection_started.elapsed(),
            &[("files", files.len() as u64)],
        );
    }

    let linking_started = crate::perf::start();
    resolver.resolve_http_producers();
    resolver.finish();
    if let Some(linking_started) = linking_started {
        crate::perf::emit(
            "interstack.linking",
            linking_started.elapsed(),
            &[
                ("nodes", resolver.result.nodes.len() as u64),
                ("edges", resolver.result.edges.len() as u64),
                ("unresolved", resolver.result.unresolved.len() as u64),
            ],
        );
    }
    let proof_inputs = ProofInputs {
        signal_files,
        eligible_files,
        constants: resolver.constants,
        http_providers: resolver.http_providers,
        file_contributions,
    };
    Ok((resolver.result, proof_inputs))
}

/// Extracts only the globally visible providers (`constants` and `http_providers`)
/// from a single source file using the exact production detectors.
pub(crate) fn extract_file_providers(
    file: &SourceFile,
    library: &Library,
) -> (
    BTreeMap<String, Vec<String>>,
    BTreeMap<String, Vec<HttpProducer>>,
) {
    let libraries = std::slice::from_ref(library);
    let index = SourceIndex::new(libraries);
    let mut resolver = Resolver {
        index,
        result: ResolveResult {
            repository: library.repository.clone(),
            nodes: Vec::new(),
            edges: Vec::new(),
            unresolved: Vec::new(),
            summary: Summary::default(),
        },
        nodes: HashMap::new(),
        edges: HashMap::new(),
        unresolved: HashMap::new(),
        constants: HashMap::new(),
        http: Vec::new(),
        http_sources: Vec::new(),
        http_providers: HashMap::new(),
        file_signaled: false,
        current_contribution: Some(FileInterstackContribution::default()),
    };
    resolver.collect_constants(file);
    resolver.collect_http_path_providers(file);
    let mut contrib = resolver.current_contribution.unwrap_or_default();
    contrib.canonicalize();
    (contrib.constants, contrib.http_providers)
}

/// Runs the exact production interstack detectors on a single source file using
/// the repository's global constants and HTTP path providers, returning the file's
/// canonical contribution.
pub(crate) fn extract_file_contribution(
    file: &SourceFile,
    library: &Library,
    global_constants: &HashMap<String, HashSet<String>>,
    global_http_providers: &HashMap<String, Vec<HttpProducer>>,
) -> FileInterstackContribution {
    let libraries = std::slice::from_ref(library);
    let index = SourceIndex::new(libraries);
    let mut resolver = Resolver {
        index,
        result: ResolveResult {
            repository: library.repository.clone(),
            nodes: Vec::new(),
            edges: Vec::new(),
            unresolved: Vec::new(),
            summary: Summary::default(),
        },
        nodes: HashMap::new(),
        edges: HashMap::new(),
        unresolved: HashMap::new(),
        constants: global_constants.clone(),
        http: Vec::new(),
        http_sources: Vec::new(),
        http_providers: HashMap::new(),
        file_signaled: false,
        current_contribution: Some(FileInterstackContribution::default()),
    };

    resolver.collect_constants(file);
    resolver.detect_http_consumers(file);
    resolver.detect_message_consumers(file);
    resolver.collect_http_path_providers(file);
    // Retain local provenance, but resolve against the rebuilt map, which
    // already contains this file's providers exactly once.
    resolver.http_providers = global_http_providers.clone();
    resolver.detect_http_producers(file);
    resolver.detect_message_producers(file);
    resolver.detect_config_reads(file);
    resolver.detect_boundary_config(file);
    resolver.detect_process_contracts(file);
    resolver.detect_state_contracts(file);
    let mut contrib = resolver.current_contribution.unwrap_or_default();
    contrib.canonicalize();
    contrib
}

/// Deterministically merges per-file interstack contributions (in sorted path
/// order) and executes the final HTTP producer linking pass, producing the
/// exact same `ResolveResult` as a full `resolve_detailed` run.
pub(crate) fn resolve_from_contributions(
    repository: String,
    contributions: &BTreeMap<String, FileInterstackContribution>,
) -> ResolveResult {
    // Sort by normalized file path so merge order matches `collect_source_files`.
    let mut ordered: Vec<(&str, &FileInterstackContribution)> = contributions
        .iter()
        .map(|(key, contrib)| {
            let path = key
                .split_once(':')
                .map(|(_, path)| path)
                .unwrap_or(key.as_str());
            (path, contrib)
        })
        .collect();
    ordered.sort_by(|left, right| left.0.cmp(right.0));

    let empty_libraries: [Library; 0] = [];
    let mut resolver = Resolver {
        index: SourceIndex::new(&empty_libraries),
        result: ResolveResult {
            repository,
            nodes: Vec::new(),
            edges: Vec::new(),
            unresolved: Vec::new(),
            summary: Summary::default(),
        },
        nodes: HashMap::new(),
        edges: HashMap::new(),
        unresolved: HashMap::new(),
        constants: HashMap::new(),
        http: Vec::new(),
        http_sources: Vec::new(),
        http_providers: HashMap::new(),
        file_signaled: false,
        current_contribution: None,
    };

    for (_, contrib) in &ordered {
        for contract in &contrib.http_contracts {
            resolver.http.push(contract.clone());
        }
        for producer in &contrib.http_provider_sources {
            resolver.http_sources.push(producer.clone());
        }
    }
    for (_, contrib) in &ordered {
        for producer in &contrib.http_client_sources {
            resolver.http_sources.push(producer.clone());
        }
        for node in &contrib.nodes {
            resolver.nodes.insert(node.id.clone(), node.clone());
        }
        for edge in &contrib.edges {
            // Full resolution counts detections before edge deduplication.
            // Protocol bridge calls have no source span and are counted only
            // through their message edge. HTTP links are resolved below.
            let summary = &mut resolver.result.summary;
            match edge.relation.as_str() {
                "publishes" | "consumes" => summary.message_links += 1,
                "invokes-process" => summary.process_links += 1,
                "calls" | "defines" if edge.span.is_some() => summary.command_links += 1,
                "produces-message" | "consumes-message" => summary.protocol_links += 1,
                "reads" | "writes" => summary.state_links += 1,
                _ => {}
            }
            resolver.edges.insert(edge_sort_key(edge), edge.clone());
        }
        for item in &contrib.unresolved {
            resolver
                .unresolved
                .insert(unresolved_sort_key(item), item.clone());
        }
    }
    // Several files can refer to the same contract. Count each node once.
    let summary = &mut resolver.result.summary;
    for node in resolver.nodes.values() {
        match node.kind.as_str() {
            "http-endpoint" => summary.http_contracts += 1,
            "message-channel" => summary.message_channels += 1,
            "config-key" => summary.config_keys += 1,
            "process" => summary.processes += 1,
            "cli-command" => summary.commands += 1,
            "protocol" => summary.protocols += 1,
            "state-path" => summary.state_paths += 1,
            _ => {}
        }
    }
    resolver.resolve_http_producers();
    resolver.finish();
    resolver.result
}

impl Resolver<'_> {
    fn begin_file_contribution(&mut self, existing: Option<FileInterstackContribution>) {
        self.current_contribution = Some(existing.unwrap_or_default());
    }

    fn store_file_contribution(
        &mut self,
        path: &str,
        contributions: &mut BTreeMap<String, FileInterstackContribution>,
    ) {
        if let Some(contrib) = self.current_contribution.take()
            && !contrib.is_empty()
        {
            contributions.insert(path.to_owned(), contrib);
        }
    }

    pub(crate) fn get_existing_node(&mut self, id: &str) -> Option<Node> {
        let node = self.nodes.get(id)?.clone();
        if let Some(contrib) = self.current_contribution.as_mut() {
            contrib.nodes.push(node.clone());
        }
        Some(node)
    }

    pub(crate) fn lookup_http_providers(&mut self, helper_name: &str) -> Vec<HttpProducer> {
        if let Some(contrib) = self.current_contribution.as_mut() {
            contrib.used_http_providers.insert(helper_name.to_owned());
        }
        self.http_providers
            .get(helper_name)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn lookup_callable_by_name(
        &mut self,
        name: &str,
        preferred_path: &str,
    ) -> Option<Node> {
        if let Some(contrib) = self.current_contribution.as_mut() {
            contrib.uses_global_callables = true;
        }
        self.index.callable_by_name(name, preferred_path)
    }

    fn finish(&mut self) {
        self.result.nodes = self.nodes.values().cloned().collect();
        self.result.edges = self.edges.values().cloned().collect();
        self.result.unresolved = self.unresolved.values().cloned().collect();
    }

    pub(crate) fn add_node(&mut self, node: Node) {
        if !node.id.is_empty() {
            self.file_signaled = true;
            if let Some(contrib) = self.current_contribution.as_mut() {
                contrib.nodes.push(node.clone());
            }
            self.nodes.insert(node.id.clone(), node);
        }
    }

    pub(crate) fn add_edge(&mut self, edge: EdgeRecord) {
        if edge.source.is_empty() || edge.target.is_empty() || edge.relation.is_empty() {
            return;
        }
        self.file_signaled = true;
        if let Some(contrib) = self.current_contribution.as_mut() {
            contrib.edges.push(edge.clone());
        }
        self.edges.insert(edge_sort_key(&edge), edge);
    }

    pub(crate) fn add_unresolved(&mut self, item: UnresolvedRecord) {
        if item.source.is_empty()
            || item.relation.is_empty()
            || item.expression.is_empty()
            || item.reason.is_empty()
        {
            return;
        }
        self.file_signaled = true;
        if let Some(contrib) = self.current_contribution.as_mut() {
            contrib.unresolved.push(item.clone());
        }
        self.unresolved.insert(unresolved_sort_key(&item), item);
    }

    pub(crate) fn unique_string(&mut self, name: &str) -> Option<String> {
        if let Some(contrib) = self.current_contribution.as_mut() {
            contrib.used_constants.insert(name.to_owned());
        }
        let values = self.constants.get(name)?;
        (values.len() == 1).then(|| values.iter().next().expect("one value").clone())
    }
}

pub(crate) fn line_span(path: &str, line: usize, text: &str) -> SourceSpan {
    let end_column = text.chars().count().saturating_add(1).max(2) as u64;
    SourceSpan {
        path: path.to_owned(),
        start_line: line as u64,
        start_column: 1,
        end_line: line as u64,
        end_column,
    }
}

pub(crate) fn attributes(values: impl IntoIterator<Item = (&'static str, Value)>) -> Option<Value> {
    let map = values
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect::<Map<_, _>>();
    (!map.is_empty()).then_some(Value::Object(map))
}

pub(crate) fn span_sort_key(span: Option<&SourceSpan>) -> String {
    span.map(|span| {
        format!(
            "{}:{:010}:{:010}:{:010}:{:010}",
            span.path, span.start_line, span.start_column, span.end_line, span.end_column
        )
    })
    .unwrap_or_default()
}

fn edge_sort_key(edge: &EdgeRecord) -> String {
    format!(
        "{}\0{}\0{}\0{}",
        edge.source,
        edge.target,
        edge.relation,
        span_sort_key(edge.span.as_ref())
    )
}

fn unresolved_sort_key(item: &UnresolvedRecord) -> String {
    format!(
        "{}\0{}\0{}\0{}\0{}",
        item.source,
        item.relation,
        item.expression,
        item.reason,
        span_sort_key(item.span.as_ref())
    )
}

#[test]
fn merged_contributions_count_shared_contracts_once() {
    let key = Node {
        id: "key".into(),
        kind: "config-key".into(),
        name: "API_TOKEN".into(),
        path: "config".into(),
        qualified_name: "config:API_TOKEN".into(),
        span: None,
        attributes: Default::default(),
    };
    let contribution = FileInterstackContribution {
        nodes: vec![key],
        edges: vec![EdgeRecord {
            source: "owner".into(),
            target: "channel".into(),
            relation: "publishes".into(),
            owner: None,
            attributes: None,
            span: None,
        }],
        ..Default::default()
    };
    let merged = resolve_from_contributions(
        "repo".into(),
        &BTreeMap::from([
            ("a.py".into(), contribution.clone()),
            ("b.py".into(), contribution),
        ]),
    );
    assert_eq!(merged.summary.config_keys, 1);
    assert_eq!(merged.summary.message_links, 2);
}
