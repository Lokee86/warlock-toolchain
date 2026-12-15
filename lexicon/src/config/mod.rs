mod adapter;
mod model;
mod path;

pub use adapter::{find_adapter_root, find_adapter_root_from};
pub use path::writable_state_root;

pub(crate) use model::save_at;
pub use model::{
    ANALYSIS_CONFIG_ID, CONFIG_VERSION, Config, load_at, load_config, normalize_enabled_languages,
    save_config, save_config_with_languages, update_enabled_languages, update_enabled_languages_at,
};
pub(crate) use path::clean_path;
pub use path::{config_path, state_root};
pub(crate) use path::{reject_symlink_path, verify_no_symlink_components};
