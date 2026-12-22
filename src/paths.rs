//! Where the vault lives, and the file permissions it must have.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::{files, i18n};

pub const APP_DIR: &str = "neko-auth";
pub const VAULT_FILE: &str = "vault.db";
pub const CONFIG_FILE: &str = "config.toml";

/// Environment overrides. `NEKO_AUTH_VAULT` names a database file directly;
/// `NEKO_AUTH_HOME` names a directory holding both the vault and the config,
/// which is also how the test suite keeps runs isolated from a real vault.
pub const ENV_VAULT: &str = "NEKO_AUTH_VAULT";
pub const ENV_HOME: &str = "NEKO_AUTH_HOME";

/// Resolves the vault path: explicit flag, then environment, then platform
/// default.
pub fn vault_path(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(p) = explicit {
        return Ok(p.to_path_buf());
    }
    if let Some(p) = std::env::var_os(ENV_VAULT) {
        return Ok(PathBuf::from(p));
    }
    Ok(data_dir()?.join(VAULT_FILE))
}

pub fn config_path() -> Result<PathBuf> {
    if let Some(home) = std::env::var_os(ENV_HOME) {
        return Ok(PathBuf::from(home).join(CONFIG_FILE));
    }
    let dir = dirs::config_dir().with_context(i18n::err_no_config_dir)?;
    Ok(dir.join(APP_DIR).join(CONFIG_FILE))
}

/// The per-user data directory.
///
/// On Windows this is `%LOCALAPPDATA%`, not `%APPDATA%`: the roaming profile is
/// synchronised to a domain server on login, and a vault has no business
/// travelling across a network by default.
pub fn data_dir() -> Result<PathBuf> {
    if let Some(home) = std::env::var_os(ENV_HOME) {
        return Ok(PathBuf::from(home));
    }
    let dir = dirs::data_local_dir().with_context(i18n::err_no_data_dir)?;
    Ok(dir.join(APP_DIR))
}

/// The folder a file is in, which for a bare file name is this one.
pub fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Whether writing to `path` would destroy the vault, or one of the files that
/// belong to it.
pub fn is_vault(path: &Path, vault: &Path) -> bool {
    // Neither has to exist, and on most computers `Vault.db` is the same file.
    let place = |path: &Path| {
        let folder = std::fs::canonicalize(parent(path)).ok()?;
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        Some((folder, name))
    };
    let Some(wanted) = place(path) else {
        return false;
    };
    let real = std::fs::canonicalize(vault).unwrap_or_else(|_| vault.to_path_buf());
    [vault.to_path_buf(), real]
        .into_iter()
        .flat_map(|vault| sidecar_paths(&vault).into_iter().chain([vault]))
        .any(|file| place(&file).as_ref() == Some(&wanted))
}

/// Sees to it that there is a folder for `file`, and that nobody else can look
/// into it if it is one of this program's own. Others are none of its business.
pub fn make_room_for(file: &Path) -> Result<()> {
    let folder = parent(file);
    let is_new = !folder.exists();
    if is_new {
        std::fs::create_dir_all(folder)
            .map_err(files::reason)
            .with_context(|| i18n::err_cannot_create(&folder.display().to_string()))?;
    }
    if is_new || is_ours(folder) {
        restrict(folder, 0o700)?;
    }
    Ok(())
}

fn is_ours(folder: &Path) -> bool {
    let config = config_path().ok();
    let ours = [
        data_dir().ok(),
        config.as_deref().map(parent).map(Path::to_path_buf),
    ];
    ours.iter().flatten().any(|own| own == folder)
}

/// Restricts a file to its owner. A no-op on Windows, where the containing
/// `%LOCALAPPDATA%` directory's ACL already limits access to the user, SYSTEM
/// and Administrators. Hand-rolled DACL manipulation is deliberately avoided:
/// it is easy to get wrong, and buys nothing against a local administrator.
pub fn restrict_file(path: &Path) -> Result<()> {
    if path.exists() {
        restrict(path, 0o600)?;
    }
    Ok(())
}

/// Takes away whatever goes beyond `allowed`. What the owner has chosen to do
/// without, such as writing, is not given back.
fn restrict(path: &Path, allowed: u32) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let change = || {
            let mut perms = std::fs::metadata(path)?.permissions();
            let mode = perms.mode() & 0o777;
            if mode & !allowed != 0 {
                perms.set_mode(mode & allowed);
                std::fs::set_permissions(path, perms)?;
            }
            Ok(())
        };
        change()
            .map_err(files::reason)
            .with_context(|| i18n::err_cannot_restrict(&path.display().to_string()))?;
    }
    #[cfg(not(unix))]
    let _ = (path, allowed);
    Ok(())
}

/// Closes a vault file to everybody but its owner, and says so if it was open.
///
/// This catches the realistic case of a vault restored from a tarball or a
/// backup that lost its mode bits.
pub fn close_to_others(path: &Path) -> Option<String> {
    let was_open = is_open_to_others(path);
    let closed = was_open && restrict_file(path).is_ok() && !is_open_to_others(path);
    closed.then(|| i18n::permissions_tightened(&path.display().to_string()))
}

/// Reports a vault file that is readable by others and is going to stay so, as
/// on a disk that knows nothing of owners.
///
/// It warns rather than refusing: the data is encrypted, and locking a user out
/// of their own 2FA over a permission bit would be worse than the leak of
/// knowing how many accounts they have.
pub fn permission_warning(path: &Path) -> Option<String> {
    is_open_to_others(path).then(|| i18n::permissions_too_open(&path.display().to_string()))
}

fn is_open_to_others(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|file| file.permissions().mode() & 0o077 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

/// SQLite creates `-wal` and `-shm` beside the database using the process
/// umask rather than the main file's mode, so they need restricting too.
pub fn sidecar_paths(db: &Path) -> Vec<PathBuf> {
    let name = db
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let parent = parent(db);
    ["-wal", "-shm", "-journal"]
        .iter()
        .map(|suffix| parent.join(format!("{name}{suffix}")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecars_sit_beside_the_database() {
        let db = Path::new("/tmp/x/vault.db");
        let names: Vec<String> = sidecar_paths(db)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["vault.db-wal", "vault.db-shm", "vault.db-journal"]);
    }

    #[test]
    fn the_vault_is_recognised_by_any_name() {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("vault.db");
        std::fs::write(&vault, b"x").unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();

        for same in ["vault.db", "VAULT.db", "sub/../vault.db", "vault.db-wal"] {
            assert!(is_vault(&dir.path().join(same), &vault), "{same}");
        }
        for other in ["vault.nekobak", "sub/vault.db", "missing/vault.db"] {
            assert!(!is_vault(&dir.path().join(other), &vault), "{other}");
        }

        #[cfg(unix)]
        {
            let link = dir.path().join("sub/link.db");
            std::os::unix::fs::symlink(&vault, &link).unwrap();
            assert!(is_vault(&vault, &link));
            assert!(is_vault(&link, &link));
            assert!(is_vault(&dir.path().join("vault.db-wal"), &link));
        }
    }

    #[cfg(unix)]
    #[test]
    fn only_folders_of_our_own_are_closed_to_others() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let dir = tempfile::tempdir().unwrap();
        let shared = dir.path().join("shared");
        std::fs::create_dir(&shared).unwrap();
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o755)).unwrap();

        make_room_for(&shared.join("my.db")).unwrap();
        assert_eq!(mode(&shared), 0o755);
        make_room_for(&shared.join("new/my.db")).unwrap();
        assert_eq!(mode(&shared.join("new")), 0o700);
        // A bare name goes into the current folder, which is there already.
        make_room_for(Path::new("my.db")).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn rights_are_only_ever_taken_away() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("vault.db");
        std::fs::write(&file, b"x").unwrap();
        for (before, after) in [(0o644, 0o600), (0o444, 0o400), (0o400, 0o400)] {
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(before)).unwrap();
            restrict_file(&file).unwrap();
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, after, "{before:o}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_world_readable_vault_is_reported() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("vault.db");
        std::fs::write(&file, b"x").unwrap();

        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(permission_warning(&file).is_some());

        assert!(close_to_others(&file).is_some());
        assert!(permission_warning(&file).is_none());
        // It is news only once.
        assert!(close_to_others(&file).is_none());
        assert!(close_to_others(&dir.path().join("missing.db")).is_none());
    }
}
