use std::collections::BTreeMap;

use super::add_change_plans;
use crate::{Change, PlanningInput};

fn input(changes: Vec<Change>) -> PlanningInput {
    input_with_languages(changes, vec!["python", "go"])
}

fn input_with_languages(changes: Vec<Change>, languages: Vec<&str>) -> PlanningInput {
    PlanningInput {
        changes,
        present_languages: Vec::new(),
        enabled_languages: languages.into_iter().map(str::to_owned).collect(),
        adapter_fingerprints: None,
        python_project_config_unchanged: false,
    }
}

fn change(status: &str, old: &str, new: &str) -> Change {
    Change {
        status: status.into(),
        old: old.into(),
        new: new.into(),
    }
}

#[test]
fn python_addition_stays_incremental() {
    let input = input(vec![change("A", "", "pkg/new.py")]);
    let mut plans = BTreeMap::new();
    add_change_plans(&mut plans, &input);
    let plan = plans.get("python").expect("python plan");
    assert!(!plan.full);
    assert_eq!(plan.added_files, vec!["pkg/new.py"]);
}

#[test]
fn scoped_additions_stay_incremental() {
    for (language, path) in [
        ("rust", "src/new.rs"),
        ("blood", "src/new.blood"),
        ("go", "pkg/new.go"),
        ("typescript", "src/new.ts"),
        ("typescript", "src/new.js"),
    ] {
        let input = input_with_languages(vec![change("A", "", path)], vec![language]);
        let mut plans = BTreeMap::new();
        add_change_plans(&mut plans, &input);
        let plan = plans
            .get(language)
            .unwrap_or_else(|| panic!("{language} plan"));
        assert!(!plan.full, "{language} addition should stay incremental");
        assert_eq!(plan.added_files, vec![path]);
    }
}

#[test]
fn non_scoped_addition_requires_full_analysis() {
    {
        let (language, path) = ("csharp", "src/App.cs");
        let input = input_with_languages(vec![change("A", "", path)], vec![language]);
        let mut plans = BTreeMap::new();
        add_change_plans(&mut plans, &input);
        assert!(
            plans
                .get(language)
                .unwrap_or_else(|| panic!("{language} plan"))
                .full,
            "{language} addition should fail closed to a full scan"
        );
    }
}

#[test]
fn manifest_addition_requires_full_analysis() {
    let input = input_with_languages(vec![change("A", "", "Cargo.toml")], vec!["rust"]);
    let mut plans = BTreeMap::new();
    add_change_plans(&mut plans, &input);
    assert!(plans.get("rust").expect("rust plan").full);
}

#[test]
fn scoped_deletion_stays_incremental() {
    for (language, path) in [
        ("python", "pkg/old.py"),
        ("rust", "src/old.rs"),
        ("blood", "src/old.blood"),
        ("go", "pkg/old.go"),
        ("typescript", "src/old.ts"),
        ("typescript", "src/old.js"),
    ] {
        let input = input_with_languages(vec![change("D", path, "")], vec![language]);
        let mut plans = BTreeMap::new();
        add_change_plans(&mut plans, &input);
        let plan = plans
            .get(language)
            .unwrap_or_else(|| panic!("{language} plan"));
        assert!(!plan.full, "{language} deletion should stay incremental");
        assert_eq!(plan.removed_files, vec![path]);
    }
}

#[test]
fn non_scoped_deletion_requires_full_analysis() {
    {
        let (language, path) = ("csharp", "src/App.cs");
        let input = input_with_languages(vec![change("D", path, "")], vec![language]);
        let mut plans = BTreeMap::new();
        add_change_plans(&mut plans, &input);
        assert!(
            plans
                .get(language)
                .unwrap_or_else(|| panic!("{language} plan"))
                .full,
            "{language} deletion should fail closed to a full scan"
        );
    }
}

#[test]
fn manifest_deletion_requires_full_analysis() {
    let input = input_with_languages(vec![change("D", "Cargo.toml", "")], vec!["rust"]);
    let mut plans = BTreeMap::new();
    add_change_plans(&mut plans, &input);
    assert!(plans.get("rust").expect("rust plan").full);
}

#[test]
fn python_rename_tracks_removed_and_added_paths() {
    let input = input(vec![change("R100", "pkg/old.py", "pkg/new.py")]);
    let mut plans = BTreeMap::new();
    add_change_plans(&mut plans, &input);
    let plan = plans.get("python").expect("python plan");
    assert!(!plan.full);
    assert_eq!(plan.removed_files, vec!["pkg/old.py"]);
    assert_eq!(plan.added_files, vec!["pkg/new.py"]);
}

#[test]
fn scoped_renames_track_removed_and_added_paths() {
    for (language, old, new) in [
        ("rust", "src/old.rs", "src/new.rs"),
        ("blood", "src/old.blood", "src/new.blood"),
        ("go", "pkg/old.go", "pkg/new.go"),
        ("typescript", "src/old.ts", "src/new.ts"),
        ("typescript", "src/old.js", "src/new.js"),
    ] {
        let input = input_with_languages(vec![change("R100", old, new)], vec![language]);
        let mut plans = BTreeMap::new();
        add_change_plans(&mut plans, &input);
        let plan = plans
            .get(language)
            .unwrap_or_else(|| panic!("{language} plan"));
        assert!(!plan.full, "{language} rename should stay incremental");
        assert_eq!(plan.removed_files, vec![old]);
        assert_eq!(plan.added_files, vec![new]);
    }
}

#[test]
fn unscoped_rename_requires_full_analysis() {
    {
        let (language, old, new) = ("csharp", "src/Old.cs", "src/New.cs");
        let input = input_with_languages(vec![change("R100", old, new)], vec![language]);
        let mut plans = BTreeMap::new();
        add_change_plans(&mut plans, &input);
        assert!(
            plans
                .get(language)
                .unwrap_or_else(|| panic!("{language} plan"))
                .full,
            "{language} rename should fail closed to a full scan"
        );
    }
}

#[test]
fn cross_language_rename_requires_full_analysis() {
    let input = input_with_languages(
        vec![change("R100", "src/old.py", "src/new.rs")],
        vec!["python", "rust"],
    );
    let mut plans = BTreeMap::new();
    add_change_plans(&mut plans, &input);
    assert!(plans.get("python").expect("python plan").full);
    assert!(plans.get("rust").expect("rust plan").full);
}

#[test]
fn manifest_rename_requires_full_analysis() {
    let input = input_with_languages(
        vec![change("R100", "Cargo.toml", "Cargo.toml.bak")],
        vec!["rust"],
    );
    let mut plans = BTreeMap::new();
    add_change_plans(&mut plans, &input);
    assert!(plans.get("rust").expect("rust plan").full);
}

#[test]
fn non_semantic_pyproject_change_is_ignored() {
    let mut input = input(vec![change("M", "", "pyproject.toml")]);
    input.python_project_config_unchanged = true;
    let mut plans = BTreeMap::new();
    add_change_plans(&mut plans, &input);
    assert!(!plans.contains_key("python"));
}

#[test]
fn semantic_pyproject_change_requires_full_analysis() {
    let input = input(vec![change("M", "", "pyproject.toml")]);
    let mut plans = BTreeMap::new();
    add_change_plans(&mut plans, &input);
    assert!(plans.get("python").expect("python plan").full);
}

#[test]
fn manifest_changes_refresh_all_enabled_readers_even_with_source_extensions() {
    for (name, languages) in [
        ("package.blood", vec!["blood"]),
        ("workspace.blood", vec!["blood"]),
        ("pom.xml", vec!["java", "kotlin"]),
        ("build.gradle", vec!["java", "kotlin"]),
        ("build.gradle.kts", vec!["java", "kotlin"]),
    ] {
        for event in [
            change("A", "", name),
            change("M", "", name),
            change("D", name, ""),
            change("R", name, &format!("app/{name}")),
        ] {
            let input = input_with_languages(vec![event], languages.clone());
            let mut plans = BTreeMap::new();
            add_change_plans(&mut plans, &input);
            for lang in &languages {
                assert!(plans[*lang].full, "{name} {lang}");
            }
        }
    }
}
