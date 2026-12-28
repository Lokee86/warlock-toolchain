mod adapter;
mod model;
mod path;
mod state_fs;

pub use adapter::{find_adapter_root, find_adapter_root_from};
pub use path::{selected_state_root, writable_state_root};

pub(crate) use model::save_at;
pub use model::{
    ANALYSIS_CONFIG_ID, CONFIG_VERSION, Config, load_at, load_config, normalize_enabled_languages,
    save_config, save_config_with_languages, update_enabled_languages, update_enabled_languages_at,
    verify_repository,
};
pub(crate) use path::{clean_path, validated_state_root};
pub use path::{config_path, state_root};
pub(crate) use path::{reject_symlink_path, verify_no_symlink_components};
