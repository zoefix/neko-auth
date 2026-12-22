//! Whole files: read from wherever somebody points, written for their owner's
//! eyes only.

use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;

use anyhow::{bail, Context, Result};
use zeroize::Zeroizing;

use crate::{i18n, paths};

/// Far more than any list of accounts, backup, or settings come to.
const MOST: u64 = 16 * 1024 * 1024;

/// Reads a file that may turn out to be anything at all.
pub fn read(path: &Path) -> Result<Zeroizing<Vec<u8>>> {
    let shown = path.display().to_string();
    let bytes = read_up_to(path, MOST + 1)
        .map_err(|error| reason_for(path, error))
        .with_context(|| i18n::err_cannot_read(&shown))?;
    if bytes.len() as u64 > MOST {
        bail!("{}", i18n::err_file_too_large(&shown));
    }
    Ok(bytes)
}

fn read_up_to(path: &Path, most: u64) -> io::Result<Zeroizing<Vec<u8>>> {
    let file = File::open(path)?;
    // Room for all of it from the start: growing would leave copies behind.
    let size = file.metadata()?.len().min(most) as usize;
    let mut bytes = Zeroizing::new(Vec::with_capacity(size + 1));
    file.take(most).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Writes a file that only its owner can read, all of it or nothing.
///
/// The temporary file is created in the destination directory so the rename is
/// within one filesystem, and `tempfile` creates it 0600 from the start — there
/// is deliberately no create-then-chmod, which would leave a window in which
/// the secrets are world-readable.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = paths::parent(path);
    if !dir.exists() {
        std::fs::create_dir_all(dir)
            .map_err(reason)
            .with_context(|| i18n::err_cannot_create(&dir.display().to_string()))?;
    }
    replace(dir, path, bytes)
        .map_err(|error| reason_for(path, error))
        .with_context(|| i18n::err_cannot_write(&path.display().to_string()))
}

fn replace(dir: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(bytes)?;
    file.flush()?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|failed| failed.error)?;

    // Without fsync on the directory the rename itself may not survive a power
    // cut, which is the step nearly every implementation omits.
    #[cfg(unix)]
    if let Ok(handle) = File::open(dir) {
        let _ = handle.sync_all();
    }
    Ok(())
}

/// What the system has against it, in words where there are any.
pub fn reason(error: io::Error) -> anyhow::Error {
    let words = match error.kind() {
        ErrorKind::NotFound => i18n::io_not_found(),
        ErrorKind::PermissionDenied => i18n::io_no_permission(),
        ErrorKind::ReadOnlyFilesystem => i18n::io_read_only(),
        ErrorKind::StorageFull => i18n::io_full(),
        ErrorKind::IsADirectory => i18n::io_is_folder(),
        _ => return error.into(),
    };
    anyhow::anyhow!(words)
}

/// The same about what was taken for a file. Of a folder, Windows only says
/// that access is denied.
pub fn reason_for(path: &Path, error: io::Error) -> anyhow::Error {
    if path.is_dir() {
        return anyhow::anyhow!(i18n::io_is_folder());
    }
    reason(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_can_be_read_back_and_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new/list.txt");
        for text in ["first", "a second, longer one", "third"] {
            write_private(&path, text.as_bytes()).unwrap();
            assert_eq!(&read(&path).unwrap()[..], text.as_bytes());
        }
        // No temporary file is left lying about.
        assert_eq!(
            std::fs::read_dir(dir.path().join("new")).unwrap().count(),
            1
        );
    }

    #[cfg(unix)]
    #[test]
    fn what_is_written_is_nobody_elses_to_read() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("list.txt");
        std::fs::write(&path, "").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_private(&path, b"secret").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn something_enormous_is_not_read_to_the_end() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("huge");
        // Takes up no space at all, except on Windows.
        let size = if cfg!(windows) { 2 * MOST } else { 1 << 40 };
        File::create(&path).unwrap().set_len(size).unwrap();
        let error = read(&path).unwrap_err().to_string();
        assert!(error.contains("too large"), "{error}");
    }

    #[test]
    fn the_system_is_not_quoted_where_there_are_words_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let error = format!("{:#}", read(&dir.path().join("missing")).unwrap_err());
        assert!(error.contains("no such file"), "{error}");
        assert!(!error.contains("os error"), "{error}");

        let on_folder = [read(dir.path()).err(), write_private(dir.path(), b"").err()];
        for error in on_folder.map(|error| format!("{:#}", error.unwrap())) {
            assert!(error.contains("it is a folder"), "{error}");
        }
    }
}
