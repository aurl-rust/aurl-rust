use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use log::warn;

use crate::output::shell_quote;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, PartialEq)]
pub enum CreateError {
    Exists,
    Io(String),
}

fn describe(what: &str, path: &Path, e: std::io::Error) -> String {
    format!("can not {} {}: {}", what, path.display(), e)
}

fn ensure_parent(file: &Path) -> Result<(), String> {
    let dir = file
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .ok_or_else(|| format!("{} has no parent directory", file.display()))?;
    fs::create_dir_all(dir).map_err(|e| describe("create", dir, e))
}

fn stage(target: &Path, text: &str) -> Result<PathBuf, String> {
    let dir = target
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", target.display()))?;
    let tmp = dir.join(format!(
        ".{}.tmp-{}-{}",
        target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("aurl"),
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = options.open(&tmp).map_err(|e| describe("write", &tmp, e))?;
    let written = out
        .write_all(text.as_bytes())
        .and_then(|_| out.sync_all())
        .map_err(|e| describe("write", &tmp, e));
    drop(out);
    match written {
        Ok(()) => Ok(tmp),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

pub fn write_private_atomic(file: &Path, text: &str) -> Result<(), String> {
    ensure_parent(file)?;
    // rename(2) は newpath のシンボリックリンクをたどらずに置き換えるので、リンク先に書く
    let target = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let tmp = stage(&target, text)?;
    fs::rename(&tmp, &target)
        .map_err(|e| describe("replace", &target, e))
        .inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
}

pub fn create_private_new(file: &Path, text: &str) -> Result<(), CreateError> {
    ensure_parent(file).map_err(CreateError::Io)?;
    let tmp = stage(file, text).map_err(CreateError::Io)?;
    let outcome = match fs::hard_link(&tmp, file) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(CreateError::Exists),
        // FAT などハードリンクを持たないファイルシステムは、Unsupported か PermissionDenied で失敗する
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::Unsupported | std::io::ErrorKind::PermissionDenied
            ) =>
        {
            if fs::symlink_metadata(file).is_ok() {
                Err(CreateError::Exists)
            } else {
                fs::rename(&tmp, file).map_err(|e| CreateError::Io(describe("create", file, e)))
            }
        }
        Err(e) => Err(CreateError::Io(describe("create", file, e))),
    };
    let _ = fs::remove_file(&tmp);
    outcome
}

pub fn warn_if_others_can_access(what: &str, file: &Path) {
    if let Some(mode) = mode_open_to_others(file) {
        warn!(
            "other users can access the {} (mode {:04o}). Run: chmod 600 {}",
            what,
            mode,
            shell_quote(&file.to_string_lossy())
        );
    }
}

#[cfg(unix)]
fn mode_open_to_others(file: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(file).ok()?.permissions().mode() & 0o777;
    (mode & 0o077 != 0).then_some(mode)
}

#[cfg(not(unix))]
fn mode_open_to_others(_file: &Path) -> Option<u32> {
    None
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn creates_missing_directories_and_replaces_the_content() {
        let dir = TempDir::new("replace");
        let file = dir.path().join("a/b/x.json");
        write_private_atomic(&file, "one").unwrap();
        write_private_atomic(&file, "two").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "two");
        let names: Vec<_> = fs::read_dir(file.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, vec!["x.json".to_string()]);
    }

    #[cfg(unix)]
    #[test]
    fn every_mode_with_a_group_or_other_bit_is_open_to_others() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("mode");
        let file = dir.path().join("x");
        write_private_atomic(&file, "").unwrap();
        for mode in 0..=0o777u32 {
            fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
            let owner_only = [0, 0o100, 0o200, 0o300, 0o400, 0o500, 0o600, 0o700].contains(&mode);
            assert_eq!(
                mode_open_to_others(&file),
                (!owner_only).then_some(mode),
                "{:o}",
                mode
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_is_judged_by_its_target() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("mode-symlink");
        let target = dir.path().join("target");
        let link = dir.path().join("link");
        write_private_atomic(&target, "").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(mode_open_to_others(&link), None);
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(mode_open_to_others(&link), Some(0o644));
    }

    #[test]
    fn a_missing_file_is_not_reported() {
        let dir = TempDir::new("mode-missing");
        assert_eq!(mode_open_to_others(&dir.path().join("none")), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_file_stays_a_symlink_and_its_target_is_updated() {
        let dir = TempDir::new("symlink");
        fs::create_dir_all(dir.path().join("links")).unwrap();
        fs::create_dir_all(dir.path().join("real")).unwrap();
        let target = dir.path().join("real/dev.toml");
        fs::write(&target, "old").unwrap();
        let link = dir.path().join("links/dev.toml");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        write_private_atomic(&link, "new").unwrap();

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
    }

    #[test]
    fn a_path_without_a_parent_is_an_error_not_a_panic() {
        assert!(write_private_atomic(Path::new(""), "x").is_err());
        assert!(write_private_atomic(Path::new("bare-name"), "x").is_err());
    }

    #[test]
    fn create_private_new_refuses_to_replace_and_leaves_the_original_alone() {
        let dir = TempDir::new("create-new");
        let file = dir.path().join("x.toml");
        create_private_new(&file, "first").unwrap();
        assert_eq!(
            create_private_new(&file, "second"),
            Err(CreateError::Exists)
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), "first");
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, vec!["x.toml".to_string()]);
    }

    #[test]
    fn exactly_one_of_many_concurrent_creators_wins() {
        let dir = TempDir::new("race");
        let file = dir.path().join("x.toml");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let results: Vec<_> = (0..8)
            .map(|i| {
                let file = file.clone();
                let barrier = std::sync::Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    create_private_new(&file, &format!("writer-{}", i))
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect();
        assert_eq!(
            results.iter().filter(|r| r.is_ok()).count(),
            1,
            "{:?}",
            results
        );
        assert!(
            results
                .iter()
                .all(|r| r.is_ok() || *r == Err(CreateError::Exists))
        );
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, vec!["x.toml".to_string()]);
        assert!(fs::read_to_string(&file).unwrap().starts_with("writer-"));
    }

    #[cfg(unix)]
    #[test]
    fn create_private_new_does_not_follow_a_dangling_symlink() {
        let dir = TempDir::new("dangling");
        fs::create_dir_all(dir.path()).unwrap();
        let link = dir.path().join("x.toml");
        std::os::unix::fs::symlink(dir.path().join("missing-target"), &link).unwrap();
        assert_eq!(create_private_new(&link, "x"), Err(CreateError::Exists));
        assert!(!dir.path().join("missing-target").exists());
    }
}
