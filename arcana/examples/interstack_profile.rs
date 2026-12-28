use std::env;
use std::path::Path;
use std::time::Instant;

use arcana::managed::Arcana;
use arcana_index::interstack::refresh_interstack;
use serde_json::json;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let repository = env::args()
        .nth(1)
        .ok_or("usage: interstack_profile <checkout>")?;
    let repository = Path::new(&repository);
    let handle = Arcana::open(repository)?;
    let _guard = handle.store().lock()?;
    let store = handle.store().pin("CURRENT")?;
    let (_, manifest) = store.current()?;

    let started = Instant::now();
    let (refreshed, _) = refresh_interstack(&store, handle.repository(), manifest)?;
    println!(
        "{}",
        json!({
            "wall_ms": started.elapsed().as_secs_f64() * 1000.0,
            "languages": refreshed.languages.as_deref().unwrap_or_default().len(),
        })
    );
    Ok(())
}
