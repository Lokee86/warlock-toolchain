#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageDefinition {
    pub language: String,
    pub directory: String,
    pub extensions: Vec<String>,
    pub config_files: Vec<String>,
    pub partitioned_execution: bool,
}

struct StaticDefinition {
    language: &'static str,
    directory: &'static str,
    extensions: &'static [&'static str],
    config_files: &'static [&'static str],
    partitioned_execution: bool,
}

const DEFINITIONS: &[StaticDefinition] = &[
    def(
        "blood",
        "blood",
        &[".blood"],
        &["workspace.blood", "package.blood", "package.lock"],
        true,
    ),
    def(
        "c-family",
        "c-family",
        &[
            ".c", ".cc", ".cp", ".cpp", ".cxx", ".c++", ".h", ".hh", ".hpp", ".hxx", ".h++",
            ".inc", ".inl", ".ipp", ".tpp",
        ],
        &["compile_commands.json", "CMakeLists.txt"],
        false,
    ),
    def("gdscript", "gdscript", &[".gd"], &["project.godot"], false),
    def("go", "go", &[".go"], &["go.mod", "go.sum"], true),
    def(
        "csharp",
        "csharp",
        &[".cs"],
        &[
            ".sln",
            ".csproj",
            "Directory.Build.props",
            "Directory.Build.targets",
            "global.json",
        ],
        false,
    ),
    def(
        "java",
        "java",
        &[".java"],
        &[
            "pom.xml",
            "build.gradle",
            "build.gradle.kts",
            "settings.gradle",
            "gradlew",
            "gradlew.bat",
            "mvnw",
            "mvnw.cmd",
        ],
        false,
    ),
    def(
        "kotlin",
        "kotlin",
        &[".kt", ".kts"],
        &[
            "pom.xml",
            "build.gradle",
            "build.gradle.kts",
            "settings.gradle.kts",
        ],
        false,
    ),
    def(
        "lotusscript",
        "lotusscript",
        &[".ls", ".lsa", ".lsdb", ".lss"],
        &[],
        false,
    ),
    def(
        "python",
        "python",
        &[".py"],
        &["pyproject.toml", "setup.cfg", "requirements.txt"],
        true,
    ),
    def(
        "ruby",
        "ruby",
        &[".rb", ".gemspec"],
        &["Gemfile", "Gemfile.lock"],
        false,
    ),
    def(
        "rust",
        "rust",
        &[".rs"],
        &["Cargo.toml", "Cargo.lock"],
        true,
    ),
    def(
        "typescript",
        "typescript",
        &[
            ".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".svelte",
        ],
        &[
            "package.json",
            "package-lock.json",
            "tsconfig.json",
            "jsconfig.json",
        ],
        false,
    ),
    def("generic", "generic", &[], &[], false),
];

const fn def(
    language: &'static str,
    directory: &'static str,
    extensions: &'static [&'static str],
    config_files: &'static [&'static str],
    partitioned_execution: bool,
) -> StaticDefinition {
    StaticDefinition {
        language,
        directory,
        extensions,
        config_files,
        partitioned_execution,
    }
}

/// Avoid allocating a full definition per graph row on the display path.
pub(super) fn source_adapter(ext: &str) -> Option<&'static str> {
    DEFINITIONS
        .iter()
        .find(|d| {
            d.extensions
                .iter()
                .any(|suffix| suffix[1..].eq_ignore_ascii_case(ext))
        })
        .map(|d| d.language)
}

pub(super) fn concrete_name(language: &str) -> Option<&'static str> {
    DEFINITIONS
        .iter()
        .find(|entry| entry.language == language && language != "generic")
        .map(|entry| entry.language)
}

/// Inspect the static table without allocating a copy of every registration
/// for each file encountered during a tree walk.
pub(super) fn matches_path<'a>(
    name: &'a str,
    extension: &'a str,
) -> impl Iterator<Item = (&'static str, bool, bool)> + 'a {
    DEFINITIONS.iter().filter_map(move |entry| {
        let source = entry.extensions.contains(&extension);
        let configuration = entry
            .config_files
            .iter()
            .any(|&config| config == name || (config.starts_with('.') && config == extension));
        (source || configuration).then_some((entry.language, source, configuration))
    })
}

pub(crate) fn static_definitions() -> impl Iterator<Item = LanguageDefinition> {
    DEFINITIONS.iter().map(owned)
}

pub(crate) fn static_lookup(language: &str) -> Option<LanguageDefinition> {
    DEFINITIONS
        .iter()
        .find(|definition| definition.language == language)
        .map(owned)
}

fn owned(value: &StaticDefinition) -> LanguageDefinition {
    LanguageDefinition {
        language: value.language.to_owned(),
        directory: value.directory.to_owned(),
        extensions: value
            .extensions
            .iter()
            .map(|value| (*value).to_owned())
            .collect(),
        config_files: value
            .config_files
            .iter()
            .map(|value| (*value).to_owned())
            .collect(),
        partitioned_execution: value.partitioned_execution,
    }
}
