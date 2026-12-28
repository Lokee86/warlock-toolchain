mod error;
#[cfg(test)]
mod inventory_tests;
pub(crate) mod source_state;
mod stamp;
mod walk;

pub use error::RepositoryError;
pub(crate) use lexicon::ignore::go_module_cache_entry;
pub use lexicon::ignore::{IGNORE_FILE_NAME, IgnorePolicy, ignored_directory};
pub use source_state::SOURCE_STATE_FILE;
pub(crate) use source_state::SourceState;

pub fn source_digest(path: &std::path::Path) -> Option<String> {
    SourceState::load(path).map(|state| state.state_digest)
}
