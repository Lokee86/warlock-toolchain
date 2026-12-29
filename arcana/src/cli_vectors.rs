use std::fmt::Write as FmtWrite;

use serde::Serialize;

use crate::publication::{self, Pin};
use arcana_graph::vector::{
    BuildOptions, Embedder, EmbeddingClient, VectorIndexError, build_current_index_with_options,
    search_current_index, search_expected_index,
};

use crate::cli::{SemanticQueryCommand, VectorizeCommand};

pub fn run_vectorize(command: &VectorizeCommand) -> Result<String, VectorIndexError> {
    let pin = publication::pin(&command.state, None)?;
    run_vectorize_pinned(command, &pin)
}

pub fn run_vectorize_pinned(
    command: &VectorizeCommand,
    pin: &Pin,
) -> Result<String, VectorIndexError> {
    verify_pin(pin, &command.repo, &command.state)?;
    let client = EmbeddingClient::new(&command.endpoint);
    let summary = build_current_index_with_options(
        crate::vector::target(pin, client.identity())?,
        &client,
        BuildOptions {
            batch_size: command.batch_size,
            batch_concurrency: command.batch_concurrency,
        },
    )?;
    Ok(format!(
        "Arcana vectors: mode={} documents={} unique_vectors={} dimensions={} embedded_vectors={} reused_vectors={} cached_snapshot={} request_count={} snapshot_bytes={} duration_ms={:.3} directory={}\n",
        summary.mode,
        summary.item_count,
        summary.unique_vectors,
        summary.dimensions,
        summary.embedded_vectors,
        summary.reused_vectors,
        summary.cached_snapshot,
        summary.request_count,
        summary.snapshot_bytes,
        summary.duration.as_secs_f64() * 1000.0,
        summary.directory.display()
    ))
}

pub fn run_semantic_query(command: &SemanticQueryCommand) -> Result<String, VectorIndexError> {
    let pin = publication::pin(&command.state, None)?;
    run_semantic_query_pinned(command, &pin)
}

fn verify_pin(
    pin: &Pin,
    repo: &std::path::Path,
    state: &std::path::Path,
) -> Result<(), VectorIndexError> {
    if pin.root() != state {
        return Err(VectorIndexError::InvalidState(
            "selected generation belongs to a different state directory".into(),
        ));
    }
    crate::managed::config::verify_repository(repo, state)?;
    Ok(())
}

pub fn run_semantic_query_pinned(
    command: &SemanticQueryCommand,
    pin: &Pin,
) -> Result<String, VectorIndexError> {
    verify_pin(pin, &command.repo, &command.state)?;
    let client = EmbeddingClient::new(&command.endpoint);
    let target = crate::vector::target(pin, client.identity())?;
    let hits = match command.expected_generation.as_deref() {
        Some(expected) => {
            search_expected_index(target, expected, &client, &command.query, command.limit)?
        }
        None => search_current_index(target, &client, &command.query, command.limit)?,
    };
    if command.json {
        let mut output = serde_json::to_string(&SemanticMatches { matches: &hits })?;
        output.push('\n');
        return Ok(output);
    }
    let mut output = String::new();
    writeln!(output, "semantic matches: {}", hits.len()).unwrap();
    for hit in hits {
        writeln!(
            output,
            "score={:.6} key={} kind={} path={:?} name={:?}",
            hit.score, hit.node_key, hit.kind, hit.path, hit.name
        )
        .unwrap();
    }
    Ok(output)
}

#[derive(Serialize)]
struct SemanticMatches<'a> {
    matches: &'a [crate::vector::SearchHit],
}
