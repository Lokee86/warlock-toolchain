#[path = "../index/tests/support/mod.rs"]
mod support;

use arcana::managed::{
    Config, find_adapter_root_from, load_config, normalize_enabled_languages, save_config,
    save_config_with_languages, update_enabled_languages,
};
use arcana_index::ANALYSIS_CONFIG_ID;
use std::fs;

use support::TestDirectory;

#[test]
fn analysis_config_identity_matches_go() {
    assert_eq!(
        ANALYSIS_CONFIG_ID,
        "sha256:3eed35c601d346d8b9ebeef46b5e98e5e6307192a8b7676d56cf148f4034ca8a"
    );
}

#[test]
fn enabled_languages_match_go_normalization_and_defaults() {
    assert_eq!(
        normalize_enabled_languages(&["typescript".into(), "python".into(), "python".into(),])
            .unwrap(),
        vec!["python", "typescript"]
    );
    assert!(normalize_enabled_languages(&["python".into(), "klingon".into()]).is_err());

    let default = Config::default();
    assert!(default.language_enabled("python"));
    assert!(default.language_enabled("typescript"));
    assert!(!default.language_enabled("generic-java"));

    let generic = Config {
        enabled_languages: vec!["generic".into()],
        ..Default::default()
    };
    assert!(generic.language_enabled("generic-scala"));
    assert!(
        !Config {
            enabled_languages: vec!["python".into()],
            ..Default::default()
        }
        .language_enabled("generic-scala")
    );
}

#[test]
fn save_load_and_update_preserve_enabled_selection() {
    let repository = TestDirectory::new("config");
    let adapter_root = repository.path.join("adapters");
    fs::create_dir_all(&adapter_root).unwrap();

    save_config_with_languages(
        &repository.path,
        &adapter_root,
        &["typescript".into(), "python".into(), "python".into()],
    )
    .unwrap();
    let loaded = load_config(&repository.path).unwrap();
    assert_eq!(loaded.enabled_languages, vec!["python", "typescript"]);

    let config = arcana::managed::config_path(&repository.path);
    let backup = repository.path.join("previous.json");
    fs::hard_link(&config, &backup).unwrap();
    let original = fs::read(&backup).unwrap();
    let replacement = repository.path.join("replacement-adapters");
    save_config(&repository.path, &replacement).unwrap();
    assert_eq!(fs::read(backup).unwrap(), original);
    assert_ne!(fs::read(config).unwrap(), original);
    assert_eq!(
        load_config(&repository.path).unwrap().enabled_languages,
        vec!["python", "typescript"]
    );

    update_enabled_languages(&repository.path, &[]).unwrap();
    let loaded = load_config(&repository.path).unwrap();
    assert!(loaded.enabled_languages.is_empty());
    assert!(loaded.language_enabled("ruby"));
}

#[cfg(unix)]
#[test]
fn saving_config_preserves_a_linked_selection() {
    let repo = TestDirectory::new("linked-selection");
    let path = arcana::managed::config_path(&repo.path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let target = repo.path.join("original.json");
    fs::write(&target, b"{}").unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    assert!(save_config_with_languages(&repo.path, &repo.path, &[]).is_err());
    assert!(path.is_symlink());
    assert_eq!(fs::read(target).unwrap(), b"{}");
}

#[test]
fn legacy_config_is_left_untouched_and_cannot_authorize_the_new_state() {
    let repository = TestDirectory::new("legacy-config");
    let state = repository.path.join(".lexicon");
    fs::create_dir_all(&state).unwrap();
    fs::write(
        state.join("config.json"),
        br#"{"version":1,"adapter_root":"adapters"}"#,
    )
    .unwrap();

    assert!(load_config(&repository.path).is_err());
    assert!(state.join("config.json").is_file());
    assert!(!arcana::managed::config_path(&repository.path).exists());
}

#[test]
fn adapter_root_search_order_matches_go_bundle_rules() {
    let root = TestDirectory::new("adapter-root");
    let bundle = root.path.join("bundle");
    let sibling = bundle.join("adapters");
    fs::create_dir_all(sibling.join("python")).unwrap();

    let found = find_adapter_root_from(
        &root.path,
        None,
        None,
        Some(&bundle.join("bin").join("lexicon.exe")),
        Some(&root.path.join("cwd")),
    )
    .unwrap();
    assert_eq!(found, sibling);
}

#[test]
fn explicit_adapters_fail_closed_and_checkout_markers_do_not_authorize_helpers() {
    let root = TestDirectory::new("adapter-trust");
    let checkout = root.path.join("repo");
    let bin = root.path.join("installed/bin");
    let exe = bin.join("lexicon");
    fs::create_dir_all(checkout.join("adapters/csharp")).unwrap();
    fs::create_dir_all(checkout.join("lexicon/adapters/python")).unwrap();
    let find = |explicit: Option<&std::path::Path>, env: Option<&std::path::Path>| {
        find_adapter_root_from(&checkout, explicit, env, Some(&exe), Some(&checkout))
    };
    assert_eq!(find(None, None).unwrap(), bin.join("adapters"));
    fs::create_dir_all(bin.join("adapters/python")).unwrap();
    let missing = root.path.join("missing");
    assert!(find(Some(&missing), Some(&bin.join("adapters"))).is_err());
    assert!(find(None, Some(&missing)).is_err());
    assert_eq!(
        find(Some(&checkout.join("adapters")), None).unwrap(),
        checkout.join("adapters").canonicalize().unwrap()
    );
}

#[cfg(unix)]
#[test]
fn explicit_adapter_root_validates_the_resolved_directory() {
    let root = TestDirectory::new("adapter-parent");
    let bundle = root.path.join("bundle");
    let outer = root.path.join("outer");
    fs::create_dir_all(bundle.join("bin")).unwrap();
    fs::create_dir_all(bundle.join("adapters/python")).unwrap();
    fs::create_dir_all(outer.join("adapters/python")).unwrap();
    std::os::unix::fs::symlink(bundle.join("bin"), outer.join("link")).unwrap();
    let selection = outer.join("link/../adapters");
    for (flag, env) in [
        (Some(selection.as_path()), None),
        (None, Some(selection.as_path())),
    ] {
        let actual = find_adapter_root_from(&root.path, flag, env, None, None).unwrap();
        assert_eq!(actual, bundle.join("adapters").canonicalize().unwrap());
    }
}
