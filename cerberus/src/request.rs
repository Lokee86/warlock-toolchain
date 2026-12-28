use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

use crate::outcome::{Failure, Result};

pub const MAX_REQUEST_BYTES: usize = 8 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum Request {
    Commands {
        edits: Vec<Edit>,
        checks: Vec<Check>,
    },
    Write {
        edits: Vec<Edit>,
        verify_write: bool,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum Edit {
    Create {
        path: String,
        create: String,
    },
    Replace {
        path: String,
        old: String,
        new: String,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Check {
    pub argv: Vec<String>,
    #[serde(default = "root")]
    pub cwd: String,
}

fn root() -> String {
    ".".into()
}

impl Request {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_REQUEST_BYTES {
            return Err(Failure::invalid("Request exceeds 8 MiB."));
        }
        let mut request: Self = serde_json::from_slice(bytes).map_err(|_| {
            Failure::invalid("Supply edits ({path,create} or {path,old,new}) and either checks ({argv,cwd?}) or verify_write: true. No extra fields.")
        })?;
        let edits = match &mut request {
            Self::Commands { edits, checks } => {
                if !(1..=32).contains(&checks.len()) {
                    return Err(Failure::invalid("Supply 1 to 32 checks."));
                }
                for check in checks {
                    check.validate()?;
                }
                edits
            }
            Self::Write {
                edits,
                verify_write: true,
            } => edits,
            Self::Write { .. } => return Err(Failure::invalid("verify_write must be true.")),
        };
        validate_edits(edits)?;
        Ok(request)
    }

    pub fn edits(&self) -> &[Edit] {
        match self {
            Self::Commands { edits, .. } | Self::Write { edits, .. } => edits,
        }
    }

    pub fn checks(&self) -> &[Check] {
        match self {
            Self::Commands { checks, .. } => checks,
            Self::Write { .. } => &[],
        }
    }
}

impl Edit {
    pub fn path(&self) -> &str {
        match self {
            Self::Create { path, .. } | Self::Replace { path, .. } => path,
        }
    }
}

impl Check {
    fn validate(&mut self) -> Result<()> {
        if self.argv.first().is_none_or(|s| s.trim().is_empty())
            || self.argv.iter().any(|a| a.contains('\0'))
            || self.argv.iter().map(|s| s.len() + 1).sum::<usize>() > 32_767
        {
            return Err(Failure::invalid(
                "Each check needs a program and separate NUL-free arguments (up to 32767 bytes).",
            ));
        }
        // Rust routes batch scripts through cmd.exe, where arguments do not remain literal.
        #[cfg(windows)]
        if matches!(
            self.argv[0]
                .rsplit('.')
                .next()
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some("bat" | "cmd")
        ) && self.argv[0].contains('.')
        {
            return Err(Failure::invalid(
                "Run an executable directly instead of a Windows batch script.",
            ));
        }
        if self.cwd != "." {
            normalize(&mut self.cwd)?;
        }
        Ok(())
    }
}

fn validate_edits(edits: &mut [Edit]) -> Result<()> {
    if !(1..=128).contains(&edits.len()) {
        return Err(Failure::invalid("Supply 1 to 128 edits."));
    }
    let mut targets = BTreeSet::new();
    let mut parents = BTreeSet::new();
    let mut spellings = BTreeMap::new();
    let mut bytes = 0;
    for edit in edits {
        let (path, binary) = match edit {
            Edit::Create { path, create } => (path, create.contains('\0')),
            Edit::Replace { path, old, new } => (path, old.contains('\0') || new.contains('\0')),
        };
        if binary {
            return Err(Failure::invalid(
                "Edits must contain UTF-8 text without NULs.",
            ));
        }
        normalize(path)?;
        bytes += Value::String(path.clone()).to_string().len();
        if bytes > 24 * 1024 {
            return Err(Failure::invalid("Combined edit paths exceed 24 KiB."));
        }
        for (at, _) in path.match_indices('/') {
            parents.insert(&path[..at]);
        }
        targets.insert(path.as_str());
        // Check parent spellings too, before creating any directories.
        for name in path
            .match_indices('/')
            .map(|(i, _)| &path[..i])
            .chain([path.as_str()])
        {
            if spellings
                .insert(spelling_key(name), name)
                .is_some_and(|old| old != name)
            {
                return Err(Failure::invalid("Use a single spelling for each path."));
            }
        }
    }
    if !targets.is_disjoint(&parents) {
        return Err(Failure::invalid("A target cannot also be a directory."));
    }
    Ok(())
}

fn normalize(path: &mut String) -> Result<()> {
    if path.contains('\\') {
        *path = path.replace('\\', "/");
    }
    if path.len() > 4096 || path.split('/').count() > 128 || path.split('/').any(unsafe_component) {
        return Err(Failure::invalid(
            "Use checkout-relative paths without traversal, aliases, Git or Warlock state.",
        ));
    }
    Ok(())
}

// Compare portable spellings without changing the path sent to the filesystem.
// Lowercase first to catch capital sharp S, then uppercase to unify both sigmas.
fn spelling_key(name: &str) -> String {
    name.nfc()
        .flat_map(char::to_lowercase)
        .flat_map(char::to_uppercase)
        .collect()
}

fn unsafe_component(part: &str) -> bool {
    if part.is_empty()
        || part.len() > 255
        || part.ends_with([' ', '.'])
        || part.chars().any(char::is_control)
        || part.contains([':', '*', '?', '"', '<', '>', '|'])
    {
        return true;
    }
    let name = spelling_key(part);
    if matches!(
        name.as_str(),
        ".GIT" | ".WARLOCK" | ".ARCANA" | ".LEXICON" | ".ARCHIVIST"
    ) {
        return true;
    }
    let base = name.split('.').next().unwrap_or_default().trim_end();
    matches!(base, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || base
            .strip_prefix("COM")
            .or_else(|| base.strip_prefix("LPT"))
            .is_some_and(|s| {
                s.len() == 1 && s.as_bytes()[0].is_ascii_digit() || matches!(s, "¹" | "²" | "³")
            })
        || cfg!(windows)
            && name
                .as_bytes()
                .windows(2)
                .any(|w| w[0] == b'~' && w[1].is_ascii_digit())
}
