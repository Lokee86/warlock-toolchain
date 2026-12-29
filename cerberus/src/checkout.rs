use std::collections::BTreeMap;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};

use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt, OpenOptionsFollowExt};
use cap_std::fs::{Dir, File, Metadata, OpenOptions};
use sha2::{Digest, Sha256};

use crate::outcome::{Failure, Result};

type Id = (u64, u64);
const FILE_LIMIT: u64 = 16 * 1024 * 1024;

pub(crate) struct Checkout {
    pub path: PathBuf,
    root: Id,
    // Missing parent directories are part of the reviewed plan, too.
    parents: BTreeMap<String, Option<Id>>,
}

pub(crate) struct PinnedCwd {
    #[cfg(not(target_os = "macos"))]
    pub path: PathBuf,
    #[cfg(unix)]
    _directory: Dir,
    #[cfg(windows)]
    _handles: Vec<std::fs::File>,
}

#[cfg(target_os = "macos")]
impl PinnedCwd {
    pub fn into_file(self) -> std::fs::File {
        self._directory.into_std_file()
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Pass<'a> {
    Prepare,
    Validate,
    Apply(&'a dyn Fn() -> Result<()>),
    Replace(&'a dyn Fn() -> Result<()>),
}

#[derive(PartialEq)]
pub(crate) struct Original {
    pub id: Id,
    pub hash: String,
}

pub(crate) fn hash(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn id(meta: &Metadata) -> Id {
    (meta.dev(), meta.ino())
}

fn redirected(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use cap_fs_ext::OsMetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

fn lookup(dir: &Dir, name: &str) -> io::Result<Option<Metadata>> {
    match dir.symlink_metadata(name) {
        Ok(meta) if redirected(&meta) => Err(io::Error::other(
            "Symlinks and reparse points are forbidden.",
        )),
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn open_root(path: &Path) -> io::Result<Dir> {
    Dir::open_ambient_dir(path, cap_std::ambient_authority())
}

fn directory_id(path: &str, directory: &Dir) -> Result<Id> {
    let meta = directory.dir_metadata().map_err(|e| Failure::io(path, e))?;
    if redirected(&meta) {
        return Err(Failure::stale(path));
    }
    Ok(id(&meta))
}

impl Checkout {
    pub fn open(root: &Path) -> Result<Self> {
        let path = root.canonicalize().map_err(|e| Failure::io(".", e))?;
        let dir = open_root(&path).map_err(|e| Failure::io(".", e))?;
        Ok(Self {
            path,
            root: directory_id(".", &dir)?,
            parents: BTreeMap::new(),
        })
    }

    fn root_handle(&self) -> Result<Dir> {
        let dir = open_root(&self.path).map_err(|e| Failure::io(".", e))?;
        if directory_id(".", &dir)? != self.root {
            return Err(Failure::stale("."));
        }
        Ok(dir)
    }

    // Walk one component at a time relative to open directory handles. Never reopen
    // an approved file by a concatenated, attacker-replaceable ambient path.
    fn directory(&mut self, relative: &str, pass: Pass<'_>) -> Result<Option<Dir>> {
        let mut parent = self.root_handle()?;
        if relative == "." {
            return Ok(Some(parent));
        }
        let mut prefix = String::new();
        for component in relative.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(component);
            let current = lookup(&parent, component).map_err(|e| Failure::io(&prefix, e))?;
            if current.is_none() {
                self.pin(&prefix, None, pass)?;
                let Pass::Apply(guard) = pass else {
                    return Ok(None);
                };
                guard()?;
                parent
                    .create_dir(component)
                    .map_err(|e| Failure::io(&prefix, e))?;
            }
            parent = parent
                .open_dir_nofollow(component)
                .map_err(|e| Failure::io(&prefix, e))?;
            let identity = Some(directory_id(&prefix, &parent)?);
            if current.is_none() {
                self.parents.insert(prefix.clone(), identity);
            } else {
                self.pin(&prefix, identity, pass)?;
            }
        }
        Ok(Some(parent))
    }

    fn pin(&mut self, prefix: &str, current: Option<Id>, pass: Pass<'_>) -> Result<()> {
        if let Some(previous) = self.parents.get(prefix) {
            if *previous != current {
                return Err(Failure::stale(prefix));
            }
        } else if matches!(pass, Pass::Prepare)
            || current.is_none() && matches!(pass, Pass::Apply(_))
        {
            self.parents.insert(prefix.to_owned(), current);
        } else {
            return Err(Failure::stale(prefix));
        }
        Ok(())
    }

    pub fn cwd(&mut self, cwd: &str, pass: Pass<'_>, planned: bool) -> Result<PathBuf> {
        if self.directory(cwd, pass)?.is_none() && !planned {
            return Err(Failure::conflict(cwd, "Missing check directory"));
        }
        Ok(self.path.join(cwd))
    }

    pub fn pin_cwd(&mut self, cwd: &str) -> Result<PinnedCwd> {
        #[cfg(unix)]
        {
            #[cfg(target_os = "linux")]
            use std::os::fd::AsRawFd;
            let directory = self
                .directory(cwd, Pass::Validate)?
                .ok_or_else(|| Failure::conflict(cwd, "Missing check directory"))?;
            #[cfg(target_os = "linux")]
            let prefix = "/proc/self/fd";
            #[cfg(target_os = "linux")]
            let path = PathBuf::from(format!("{prefix}/{}", directory.as_raw_fd()));
            #[cfg(target_os = "linux")]
            std::fs::metadata(&path).map_err(|e| Failure::io(cwd, e))?;
            #[cfg(all(not(target_os = "linux"), not(target_os = "macos")))]
            let path = self.path.join(cwd);
            Ok(PinnedCwd {
                #[cfg(not(target_os = "macos"))]
                path,
                _directory: directory,
            })
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let mut path = self.path.clone();
            let mut handles = Vec::new();
            let mut lock = |path: &Path| -> Result<()> {
                let handle = std::fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0x1 | 0x2)
                    .custom_flags(0x02000000 | 0x00200000)
                    .open(path)
                    .map_err(|e| Failure::io(cwd, e))?;
                handles.push(handle);
                Ok(())
            };
            for ancestor in self.path.ancestors().collect::<Vec<_>>().into_iter().rev() {
                lock(ancestor)?;
            }
            if cwd != "." {
                for component in cwd.split('/') {
                    path.push(component);
                    lock(&path)?;
                }
            }
            self.directory(cwd, Pass::Validate)?
                .ok_or_else(|| Failure::conflict(cwd, "Missing check directory"))?;
            Ok(PinnedCwd {
                path,
                _handles: handles,
            })
        }
    }

    pub fn inspect(
        &mut self,
        path: &str,
        pass: Pass<'_>,
    ) -> Result<Option<(File, Original, String)>> {
        let (relative, name) = split(path);
        let Some(dir) = self.directory(relative, pass)? else {
            return Ok(None);
        };
        let Some(info) = lookup(&dir, name).map_err(|e| Failure::io(path, e))? else {
            return Ok(None);
        };
        if !info.is_file() || info.permissions().readonly() {
            return Err(Failure::conflict(path, "Expected a writable regular file"));
        }
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).follow(FollowSymlinks::No);
        if let Pass::Replace(guard) = pass {
            // Run host code before the final read of the approved bytes.
            guard()?;
            #[cfg(windows)]
            {
                use cap_std::fs::OpenOptionsExt;
                opts.share_mode(1); // FILE_SHARE_READ, excluding saves and renames.
            }
        }
        let mut file = dir
            .open_with(name, &opts)
            .map_err(|e| Failure::io(path, e))?;
        #[cfg(unix)]
        if matches!(pass, Pass::Replace(_)) {
            let locked = file.into_std();
            locked.try_lock().map_err(|e| Failure::io(path, e.into()))?;
            file = File::from_std(locked);
        }
        let meta = checked_info(path, &file)?;
        let text = read_text(path, &mut file)?;
        let original = Original {
            id: id(&meta),
            hash: hash(&text),
        };
        Ok(Some((file, original, text)))
    }

    pub fn create(&mut self, path: &str, guard: &dyn Fn() -> Result<()>) -> Result<File> {
        let (relative, name) = split(path);
        let dir = self
            .directory(relative, Pass::Apply(guard))?
            .ok_or_else(|| Failure::stale(path))?;
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true).follow(FollowSymlinks::No);
        guard()?;
        dir.open_with(name, &opts).map_err(|e| Failure::io(path, e))
    }

    pub fn matches(&mut self, path: &str, text: &str) -> Result<bool> {
        let (relative, name) = split(path);
        let dir = self
            .directory(relative, Pass::Validate)?
            .ok_or_else(|| Failure::stale(path))?;
        let mut opts = OpenOptions::new();
        opts.read(true).follow(FollowSymlinks::No);
        let mut file = dir
            .open_with(name, &opts)
            .map_err(|e| Failure::io(path, e))?;
        checked_info(path, &file)?;
        Ok(read_text(path, &mut file)? == text)
    }
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or((".", path))
}

fn checked_info(path: &str, file: &File) -> Result<Metadata> {
    let meta = file.metadata().map_err(|e| Failure::io(path, e))?;
    if !meta.is_file() || redirected(&meta) || meta.nlink() != 1 {
        return Err(Failure::conflict(
            path,
            "Only single-link regular files are allowed",
        ));
    }
    Ok(meta)
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod cwd_pin_tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn replacement_cannot_redirect_spawn_directory() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("sub");
        let moved = root.path().join("moved");
        let other = tempfile::tempdir().unwrap();
        std::fs::create_dir(&dir).unwrap();
        let mut checkout = Checkout::open(root.path()).unwrap();
        checkout.cwd("sub", Pass::Prepare, false).unwrap();
        let pinned = checkout.pin_cwd("sub").unwrap();
        std::fs::rename(&dir, &moved).unwrap();
        symlink(other.path(), &dir).unwrap();
        let output = std::process::Command::new("pwd")
            .current_dir(&pinned.path)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            std::fs::canonicalize(String::from_utf8(output.stdout).unwrap().trim()).unwrap(),
            std::fs::canonicalize(moved).unwrap()
        );
    }

    #[cfg(windows)]
    #[test]
    fn pinned_components_cannot_be_replaced() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("sub");
        let moved = root.path().join("moved");
        std::fs::create_dir(&dir).unwrap();
        let mut checkout = Checkout::open(root.path()).unwrap();
        checkout.cwd("sub", Pass::Prepare, false).unwrap();
        let pinned = checkout.pin_cwd("sub").unwrap();
        assert!(std::fs::rename(&dir, &moved).is_err());
        drop(pinned);
        std::fs::rename(&dir, &moved).unwrap();
    }
}

fn read_text(path: &str, file: &mut File) -> Result<String> {
    let mut data = String::new();
    file.take(FILE_LIMIT + 1)
        .read_to_string(&mut data)
        .map_err(|e| Failure::io(path, e))?;
    if data.len() as u64 > FILE_LIMIT || data.contains('\0') {
        return Err(Failure::conflict(
            path,
            "Expected UTF-8 text up to 16 MiB without NULs",
        ));
    }
    Ok(data)
}

pub(crate) fn prepare_write(path: &str, file: &mut File) -> Result<()> {
    checked_info(path, file)?;
    file.rewind().map_err(|e| Failure::io(path, e))
}

pub(crate) fn write(path: &str, mut file: File, text: &str) -> Result<()> {
    file.write_all(text.as_bytes())
        .and_then(|_| file.set_len(text.len() as u64))
        .and_then(|_| file.flush())
        .map_err(|e| Failure::io(path, e))
}
