use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

pub struct TestDirectory {
    pub path: PathBuf,
}

impl TestDirectory {
    pub fn new(name: &str) -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        Self::with_sequence(name, &SEQUENCE)
    }

    pub(super) fn with_sequence(name: &str, sequence: &AtomicU64) -> Self {
        let temp = std::env::temp_dir();
        fs::create_dir_all(&temp).unwrap();
        loop {
            let path = temp.join(format!(
                "lexicon-rust-{name}-{}-{}",
                std::process::id(),
                sequence.fetch_add(1, Ordering::Relaxed)
            ));
            // Drop must only remove a directory this guard created.
            match fs::create_dir(&path) {
                Ok(()) => return Self { path },
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("cannot create test directory {}: {error}", path.display()),
            }
        }
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[allow(dead_code)]
pub fn write(root: &std::path::Path, relative: &str, data: &str) {
    let path = root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}
