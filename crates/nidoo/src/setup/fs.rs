//! Writing files that hold secrets.

use std::io::Write;
use std::path::Path;

/// Writes `bytes` to `path` atomically (`<path>.tmp`, then rename) with mode 0600, creating
/// the parent directory. A stale `.tmp` is removed first: `mode` only applies when a file is
/// created, so reusing one would keep its old, possibly looser, permissions.
pub fn write_private_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_atomic(path, bytes, false)
}

/// [`write_private_atomic`] for a file another container's user reads: the new file gets the
/// owner of its directory. The rename leaves a file owned by the writer (root in the hub's
/// and init's containers), and the Mosquitto image hands `/mosquitto` to its `mosquitto` user
/// only when its container starts: the broker, which reads `passwd` and the ACL again on
/// SIGHUP as that user, could not open a file written since, and would then refuse every
/// login. Before the broker's first start the directory is still the writer's, so nothing
/// changes and the image's entrypoint hands the files over.
pub fn write_private_atomic_as_dir_owner(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_atomic(path, bytes, true)
}

/// The owner to give a new file so that the user who owns its directory can read it: none
/// when it is already that user's.
#[cfg(unix)]
fn owner_to_set(file_uid: u32, dir: (u32, u32)) -> Option<(u32, u32)> {
    (file_uid != dir.0).then_some(dir)
}

fn write_atomic(path: &Path, bytes: &[u8], as_dir_owner: bool) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    match std::fs::remove_file(&tmp) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut file = opts.open(&tmp)?;
    file.write_all(bytes)?;
    #[cfg(unix)]
    if as_dir_owner {
        use std::os::unix::fs::MetadataExt;
        // `metadata("")` fails: a bare file name's directory is the current one.
        let dir = match path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir,
            _ => Path::new("."),
        };
        let dir = std::fs::metadata(dir)?;
        if let Some((uid, gid)) = owner_to_set(file.metadata()?.uid(), (dir.uid(), dir.gid())) {
            std::os::unix::fs::fchown(&file, Some(uid), Some(gid))?;
        }
    }
    #[cfg(not(unix))]
    let _ = as_dir_owner;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn stale_loose_tmp_does_not_leak_its_mode() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("x.json");
        let stale = tmp.path().join("x.json.tmp");
        std::fs::write(&stale, "old").unwrap();
        std::fs::set_permissions(&stale, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_private_atomic(&path, b"secret").unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read(&path).unwrap(), b"secret");
        assert!(!stale.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_file_for_the_directory_owner_takes_that_owner() {
        // The broker's directory after its first start: its user's, not the writer's.
        assert_eq!(owner_to_set(0, (1883, 1883)), Some((1883, 1883)));
        // Before that start, or outside a container: already the writer's, nothing to change
        // (a group the writer is not in would make the chown fail for no gain).
        assert_eq!(owner_to_set(0, (0, 0)), None);
        assert_eq!(owner_to_set(501, (501, 20)), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_for_the_directory_owner_is_private_and_replaces_the_old_one() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("passwd");
        write_private_atomic_as_dir_owner(&path, b"old").unwrap();
        write_private_atomic_as_dir_owner(&path, b"new").unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert_eq!(meta.uid(), std::fs::metadata(tmp.path()).unwrap().uid());
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
    }
}
