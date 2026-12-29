use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use atomicwrites::{AtomicFile, DisallowOverwrite};

/// Keep the entire versioned directory private without changing the checkout's
/// ignore rules, ancestor metadata, or any older Warlock state directory.
pub(super) fn prepare_state_directory(state: &Path) -> io::Result<()> {
    let path = state.join(".gitignore");
    super::reject_symlink_path(&path)?;
    super::reject_symlink_path(&state.join("config.json"))?;
    fs::create_dir_all(state)?;
    match fs::symlink_metadata(&path) {
        Ok(meta)
            if meta.is_file()
                && meta.len() <= 3
                && matches!(fs::read(&path)?.as_slice(), b"*" | b"*\n" | b"*\r\n") =>
        {
            Ok(())
        }
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "refusing to replace existing state ignore rules in {}",
                path.display()
            ),
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            AtomicFile::new(path, DisallowOverwrite)
                .write(|file| {
                    file.write_all(b"*\n")?;
                    file.sync_all()
                })
                .map_err(io::Error::other)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_ignore_is_idempotent_and_keeps_checkout_rules_byte_identical() {
        let root = tempfile::tempdir().unwrap();
        let checkout = root.path().join(".gitignore");
        fs::write(&checkout, b"node_modules/\r\n").unwrap();
        let state = root.path().join(".warlock/arcana/v2");
        prepare_state_directory(&state).unwrap();
        prepare_state_directory(&state).unwrap();
        assert_eq!(fs::read(&checkout).unwrap(), b"node_modules/\r\n");
        assert_eq!(fs::read(state.join(".gitignore")).unwrap(), b"*\n");
        assert!(!root.path().join(".warlock/.gitignore").exists());
    }

    #[test]
    fn existing_external_ignore_rules_are_never_replaced() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("external/v2");
        fs::create_dir_all(&state).unwrap();
        let rules = state.join(".gitignore");
        fs::write(&rules, b"user-owned\n").unwrap();
        assert!(prepare_state_directory(&state).is_err());
        assert_eq!(fs::read(&rules).unwrap(), b"user-owned\n");
        assert!(!root.path().join(".gitignore").exists());
    }
}
