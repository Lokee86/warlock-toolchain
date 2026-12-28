use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) const RACY_WINDOW_NS: u128 = 2_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileStamp {
    pub(crate) size: u64,
    pub(crate) mtime_ns: u128,
}

pub(crate) fn now_ns() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos())
}

pub(crate) fn file_stamp(metadata: &fs::Metadata) -> Option<FileStamp> {
    let modified = metadata.modified().ok()?;
    let mtime_ns = modified.duration_since(UNIX_EPOCH).ok()?.as_nanos();
    Some(FileStamp {
        size: metadata.len(),
        mtime_ns,
    })
}
