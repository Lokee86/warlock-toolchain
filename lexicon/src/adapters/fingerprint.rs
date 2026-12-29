use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::{ADAPTER_CONTRACT_VERSION, AdapterError, LanguageAdapter};

pub(crate) fn adapter_fingerprint(
    language: &str,
    adapter: &dyn LanguageAdapter,
    config_version: u64,
) -> Result<String, AdapterError> {
    let contract = adapter.contract();
    if contract.version != ADAPTER_CONTRACT_VERSION {
        return Err(AdapterError::new(format!(
            "{language} adapter contract version {} is unsupported; expected {}",
            contract.version, ADAPTER_CONTRACT_VERSION
        )));
    }

    let mut hash = Sha256::new();
    // v2 drops ignored directory facts emitted by full-checkout adapters.
    write_field(&mut hash, b"lexicon:native-adapter-fingerprint:v2");
    write_field(&mut hash, language.as_bytes());
    write_field(&mut hash, contract.version.to_string().as_bytes());
    write_field(
        &mut hash,
        contract.fact_schema_version.to_string().as_bytes(),
    );
    write_field(&mut hash, config_version.to_string().as_bytes());
    write_field(&mut hash, adapter.implementation_version().as_bytes());
    write_field(&mut hash, adapter.implementation_fingerprint().as_bytes());
    if let Some(frontend) = adapter.frontend_fingerprint()? {
        write_field(&mut hash, frontend.as_bytes());
    }
    Ok(format!("sha256:{:x}", hash.finalize()))
}

pub(super) fn frontend_files<'a>(
    files: impl IntoIterator<Item = (&'a str, Option<&'a Path>)>,
) -> Result<Option<String>, AdapterError> {
    let mut hash = Sha256::new();
    write_field(&mut hash, b"lexicon:frontend-files:v1");
    for (role, path) in files {
        write_field(&mut hash, role.as_bytes());
        let Some(path) = path else {
            write_field(&mut hash, b"missing");
            continue;
        };
        fingerprint_file(&mut hash, path).map_err(|error| {
            AdapterError::new(format!(
                "fingerprint frontend file {}: {error}",
                path.display()
            ))
        })?;
    }
    Ok(Some(format!("sha256:{:x}", hash.finalize())))
}

fn fingerprint_file(hash: &mut Sha256, path: &Path) -> io::Result<()> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "expected a regular file",
            ));
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            write_field(hash, b"missing");
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    let mut file = File::open(path)?;
    let mut bytes = Sha256::new();
    io::copy(&mut file, &mut bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        write_field(
            hash,
            &[u8::from(metadata.permissions().mode() & 0o111 != 0)],
        );
    }
    #[cfg(not(unix))]
    let _ = metadata;
    write_field(hash, &bytes.finalize());
    Ok(())
}

/// Resolve the same executable for fingerprinting and invocation.
pub(super) fn find_executable(program: &Path) -> Option<PathBuf> {
    if program.file_name() != Some(program.as_os_str()) {
        return executable_in(program).and_then(|path| std::path::absolute(path).ok());
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter_map(|directory| executable_in(&directory.join(program)))
        .find_map(|path| std::path::absolute(path).ok())
}

fn executable_in(path: &Path) -> Option<PathBuf> {
    if is_executable(path) {
        return Some(path.to_owned());
    }
    #[cfg(windows)]
    if path.extension().is_none() {
        let extensions = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        return extensions.split(';').find_map(|extension| {
            let candidate = path.with_extension(extension.trim_start_matches('.'));
            is_executable(&candidate).then_some(candidate)
        });
    }
    None
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    metadata.is_file()
}

pub(crate) fn source_fingerprint(
    implementation_version: &str,
    sources: &[(&str, &[u8])],
) -> String {
    let mut hash = Sha256::new();
    write_field(&mut hash, b"lexicon:native-adapter-source:v1");
    write_field(&mut hash, implementation_version.as_bytes());
    for (path, bytes) in sources {
        write_field(&mut hash, path.as_bytes());
        write_field(&mut hash, bytes);
    }
    format!("sha256:{:x}", hash.finalize())
}

fn write_field(hash: &mut Sha256, value: &[u8]) {
    hash.update((value.len() as u64).to_be_bytes());
    hash.update(value);
}
