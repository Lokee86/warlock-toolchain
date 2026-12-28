//! Profile source inventory and adapter drift detection without publishing.
use arcana::managed::Arcana;
use serde_json::json;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let repo = std::env::args_os()
        .nth(1)
        .ok_or("usage: source_state_profile <checkout>")?;
    let handle = Arcana::open(repo)?;
    let started = Instant::now();
    let status = handle.status()?;
    println!(
        "{}",
        json!({
            "wall_ms": started.elapsed().as_secs_f64() * 1000.0,
            "generation": status.generation,
            "stale": status.stale,
        })
    );
    Ok(())
}
