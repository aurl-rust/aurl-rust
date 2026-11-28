use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, PartialEq)]
pub enum CreateError {
    Exists,
    Io(String),
}

struct Staged {
    tmp: PathBuf,
    target: PathBuf,
}

fn describe(what: &str, path: &Path, e: std::io::Error) -> String {
    format!("can not {} {}: {}", what, path.display(), e)
}

fn stage(file: &Path, text: &str, follow_symlink: bool) -> Result<Staged, String> {
    let missing_parent = || format!("{} has no parent directory", file.display());
    let dir = file
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .ok_or_else(missing_parent)?;
    fs::create_dir_all(dir).map_err(|e| describe("create", dir, e))?;

    // rename(2) は newpath のシンボリックリンクをたどらずに置き換えるので、リンク先に書く
    let target = if follow_symlink {
        fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf())
    } else {
        file.to_path_buf()
    };
    let dir = target.parent().ok_or_else(missing_parent)?;
    let nonce = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = dir.join(format!(
        ".{}.tmp-{}-{}",
        target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("aurl"),
        std::process::id(),
        nonce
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
        Ok(()) => Ok(Staged { tmp, target }),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

pub fn write_private_atomic(file: &Path, text: &str) -> Result<(), String> {
    let staged = stage(file, text, true)?;
    fs::rename(&staged.tmp, &staged.target)
        .map_err(|e| describe("replace", &staged.target, e))
        .inspect_err(|_| {
            let _ = fs::remove_file(&staged.tmp);
        })
}

pub fn create_private_new(file: &Path, text: &str) -> Result<(), CreateError> {
    let staged = stage(file, text, false).map_err(CreateError::Io)?;
    let outcome = match fs::hard_link(&staged.tmp, file) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(CreateError::Exists),
        Err(_) if file.exists() => Err(CreateError::Exists),
        // FAT などハードリンクを持たないファイルシステムでは、確認してから rename する
        Err(_) => {
            fs::rename(&staged.tmp, file).map_err(|e| CreateError::Io(describe("create", file, e)))
        }
    };
    let _ = fs::remove_file(&staged.tmp);
    outcome
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::test_support::TempDir;

    fn temp_dir(name: &str) -> TempDir {
        TempDir::new(&format!("fsutil-{}", name))
    }

    #[test]
    fn creates_missing_directories_and_replaces_the_content() {
        let dir = temp_dir("replace");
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
    fn a_symlinked_file_stays_a_symlink_and_its_target_is_updated() {
        let dir = temp_dir("symlink");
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
        let dir = temp_dir("create-new");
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
        let dir = temp_dir("race");
        let file = dir.path().join("x.toml");
        let results: Vec<_> = (0..8)
            .map(|i| {
                let file = file.clone();
                std::thread::spawn(move || create_private_new(&file, &format!("writer-{}", i)))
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
        let content = fs::read_to_string(&file).unwrap();
        assert!(content.starts_with("writer-"));
    }

    #[cfg(unix)]
    #[test]
    fn create_private_new_does_not_follow_a_dangling_symlink() {
        let dir = temp_dir("dangling");
        fs::create_dir_all(dir.path()).unwrap();
        let link = dir.path().join("x.toml");
        std::os::unix::fs::symlink(dir.path().join("missing-target"), &link).unwrap();
        assert_eq!(create_private_new(&link, "x"), Err(CreateError::Exists));
        assert!(!dir.path().join("missing-target").exists());
    }
}
