use std::io::{self, Read, Write};
use std::path::Path;

use atomicwrites::{AllowOverwrite, AtomicFile};

use crate::managed::api::error::ArcanaError;

pub(super) fn read_bounded(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    crate::managed::config::reject_symlink_path(path)?;
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err(io::Error::other("invalid or oversized consumer file"));
    }
    #[cfg(unix)]
    let file = std::fs::File::from(
        rustix::fs::open(
            path,
            rustix::fs::OFlags::RDONLY
                | rustix::fs::OFlags::CLOEXEC
                | rustix::fs::OFlags::NOFOLLOW
                | rustix::fs::OFlags::NONBLOCK,
            rustix::fs::Mode::empty(),
        )
        .map_err(io::Error::from)?,
    );
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(0x0020_0000)
            .open(path)?
    };
    #[cfg(not(any(unix, windows)))]
    let file = std::fs::File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err(io::Error::other("invalid or oversized consumer file"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other("redirected consumer file"));
        }
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other("oversized consumer file"));
    }
    Ok(bytes)
}

pub(super) fn validate_target(path: &Path) -> Result<(), ArcanaError> {
    crate::managed::config::reject_symlink_path(path)?;
    if path.try_exists()? && !path.is_file() {
        return Err(ArcanaError::new(format!(
            "invalid Arcana consumer file: {}",
            path.display()
        )));
    }
    Ok(())
}

pub(super) fn write_atomic(path: &Path, data: &[u8]) -> Result<(), ArcanaError> {
    validate_target(path)?;
    let parent = path
        .parent()
        .ok_or_else(|| ArcanaError::new("consumer path has no parent"))?;
    std::fs::create_dir_all(parent)?;
    AtomicFile::new(path, AllowOverwrite)
        .write(|file| file.write_all(data))
        .map_err(|error| {
            ArcanaError::new(format!("replace consumer file {}: {error}", path.display()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_reads_reject_oversized_and_special_files() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("input");
        std::fs::write(&path, b"12345").unwrap();
        assert_eq!(read_bounded(&path, 5).unwrap(), b"12345");
        assert!(read_bounded(&path, 4).is_err());
        assert!(read_bounded(temp.path(), 5).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn bounded_reads_reject_fifo_without_waiting_for_writer() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("pipe");
        // rustix has no mkfifoat on macOS. Exercise a real FIFO on both Unix runners.
        let status = std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        assert!(read_bounded(&path, 4096).is_err());
    }
}
