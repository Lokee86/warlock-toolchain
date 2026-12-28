use std::cell::Cell;
use std::fs::{File, OpenOptions};
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::format::SectionKind;
use super::{RepositoryStoreFile, RepositoryStoreWriteError};

static REWRITE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(super) struct RewriteWorkspace {
    root: PathBuf,
    remaining: Cell<usize>,
}

impl RewriteWorkspace {
    pub(super) fn new(output: &Path) -> Result<Self, RepositoryStoreWriteError> {
        let parent = output.parent().unwrap_or_else(|| Path::new("."));
        let sequence = REWRITE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let name = format!(".repository-rewrite-{}-{sequence}", std::process::id());
        let root = parent.join(name);
        std::fs::create_dir(&root)?;
        Ok(Self {
            root,
            remaining: Cell::new(40 * 1024 * 1024),
        })
    }

    // Three record maps and the name/path keys share a single budget. Tables
    // that do not fit use the streaming implementation for the entire rewrite.
    pub(super) fn buffer<T>(&self, count: u64) -> Option<Vec<T>> {
        let count = usize::try_from(count).ok()?;
        let remaining = self
            .remaining
            .get()
            .checked_sub(count.checked_mul(size_of::<T>())?)?;
        let mut values = Vec::new();
        values.try_reserve_exact(count).ok()?;
        self.remaining.set(remaining);
        Some(values)
    }

    #[cfg(test)]
    pub(super) fn force_disk(&self) {
        self.remaining.set(0);
    }

    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl Drop for RewriteWorkspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub(super) struct FixedSectionReader<const N: usize> {
    reader: BufReader<File>,
    index: u64,
    count: u64,
}

impl<const N: usize> FixedSectionReader<N> {
    pub(super) fn open(
        store: &RepositoryStoreFile,
        kind: SectionKind,
    ) -> Result<Self, RepositoryStoreWriteError> {
        let section = store.header.section(kind);
        let mut file = File::open(store.path())?;
        file.seek(SeekFrom::Start(section.offset))?;
        Ok(Self {
            reader: BufReader::new(file),
            index: 0,
            count: section.record_count,
        })
    }

    pub(super) fn next(&mut self) -> Result<Option<(u64, [u8; N])>, RepositoryStoreWriteError> {
        if self.index == self.count {
            return Ok(None);
        }
        let index = self.index;
        let mut bytes = [0_u8; N];
        self.reader.read_exact(&mut bytes)?;
        self.index += 1;
        Ok(Some((index, bytes)))
    }
}

enum Storage {
    Memory(Vec<u8>),
    Disk(File),
}

pub(super) struct FixedMap {
    storage: Storage,
    count: u64,
    width: u64,
}

impl FixedMap {
    pub(super) fn create(
        work: &RewriteWorkspace,
        name: &str,
        count: u64,
        width: u64,
    ) -> Result<Self, RepositoryStoreWriteError> {
        let len = count
            .checked_mul(width)
            .ok_or(RepositoryStoreWriteError::SizeOverflow)?;
        let storage = if let Some(mut bytes) = work.buffer(len) {
            bytes.resize(len as usize, 0);
            Storage::Memory(bytes)
        } else {
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(work.path(name))?;
            file.set_len(len)?;
            Storage::Disk(file)
        };
        Ok(Self {
            storage,
            count,
            width,
        })
    }

    fn offset(&self, index: u64) -> Result<u64, RepositoryStoreWriteError> {
        if index >= self.count {
            return Err(RepositoryStoreWriteError::MissingRewriteMapping(
                "map-index",
            ));
        }
        // Total length was checked on creation.
        Ok(index * self.width)
    }

    pub(super) fn set_u32(
        &mut self,
        index: u64,
        value: u32,
    ) -> Result<(), RepositoryStoreWriteError> {
        debug_assert_eq!(self.width, 4);
        self.write_at(index, &value.to_le_bytes())
    }

    pub(super) fn get_u32(&mut self, index: u64) -> Result<u32, RepositoryStoreWriteError> {
        debug_assert_eq!(self.width, 4);
        let mut bytes = [0_u8; 4];
        self.read_at(index, &mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }

    pub(super) fn set_u64(
        &mut self,
        index: u64,
        value: u64,
    ) -> Result<(), RepositoryStoreWriteError> {
        debug_assert_eq!(self.width, 8);
        self.write_at(index, &value.to_le_bytes())
    }

    pub(super) fn get_u64(&mut self, index: u64) -> Result<u64, RepositoryStoreWriteError> {
        debug_assert_eq!(self.width, 8);
        let mut bytes = [0_u8; 8];
        self.read_at(index, &mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn write_at(&mut self, index: u64, bytes: &[u8]) -> Result<(), RepositoryStoreWriteError> {
        let offset = self.offset(index)?;
        match &mut self.storage {
            Storage::Memory(values) => {
                let start = offset as usize;
                values[start..start + bytes.len()].copy_from_slice(bytes);
            }
            Storage::Disk(file) => {
                file.seek(SeekFrom::Start(offset))?;
                file.write_all(bytes)?;
            }
        }
        Ok(())
    }

    fn read_at(&mut self, index: u64, bytes: &mut [u8]) -> Result<(), RepositoryStoreWriteError> {
        let offset = self.offset(index)?;
        match &mut self.storage {
            Storage::Memory(values) => {
                let start = offset as usize;
                bytes.copy_from_slice(&values[start..start + bytes.len()]);
            }
            Storage::Disk(file) => {
                file.seek(SeekFrom::Start(offset))?;
                file.read_exact(bytes)?;
            }
        }
        Ok(())
    }
}

pub(super) fn copy_file(
    path: &Path,
    sink: &mut impl Write,
) -> Result<(), RepositoryStoreWriteError> {
    let mut reader = BufReader::new(File::open(path)?);
    std::io::copy(&mut reader, sink)?;
    Ok(())
}
