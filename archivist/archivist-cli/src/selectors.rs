//! Subsystem selector flags shared by `scribe check` and `scribe sync`.
//!
//! When no selector flag is passed, both commands preserve their existing
//! default behavior. `--all` selects every subsystem.

#[derive(Debug, Clone, Copy, Default)]
pub struct Selectors {
    pub all: bool,
    pub docs: bool,
    pub frontmatter: bool,
    pub format: bool,
    pub links: bool,
    pub indexes: bool,
    pub reverse: bool,
}

impl Selectors {
    /// `true` when at least one selector flag was passed on the command line.
    pub fn any(&self) -> bool {
        self.all
            || self.docs
            || self.frontmatter
            || self.format
            || self.links
            || self.indexes
            || self.reverse
    }

    pub fn wants_docs(&self) -> bool {
        self.all || self.docs
    }

    pub fn wants_frontmatter(&self) -> bool {
        self.all || self.frontmatter || self.docs
    }

    pub fn wants_format(&self) -> bool {
        self.all || self.format || self.docs
    }

    pub fn wants_links(&self) -> bool {
        self.all || self.links || self.docs
    }

    /// Code-map verification (on-disk paths + Arcana targets) belongs to the
    /// links/docs surface.
    pub fn wants_codemap(&self) -> bool {
        self.all || self.docs || self.links
    }

    pub fn wants_indexes(&self) -> bool {
        self.all || self.indexes || self.docs
    }

    pub fn wants_reverse(&self) -> bool {
        self.all || self.reverse
    }
}

/// Splits selector flags out of `args`, returning the parsed selectors and the
/// remaining arguments for the command's own flag parser.
pub fn parse(args: &[String]) -> (Selectors, Vec<String>) {
    let mut selectors = Selectors::default();
    let mut rest = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--all" => selectors.all = true,
            "--docs" => selectors.docs = true,
            "--frontmatter" => selectors.frontmatter = true,
            "--format" => selectors.format = true,
            "--links" => selectors.links = true,
            "--indexes" => selectors.indexes = true,
            "--reverse" => selectors.reverse = true,
            _ => rest.push(arg.clone()),
        }
    }
    (selectors, rest)
}
