//! ファイル書き込みの共通処理。

use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::SystemTime;

/// 同じディレクトリの一時ファイルに書いてから `rename` する。途中で止まっても、壊れたファイルは残らない。
/// 所有者だけが読み書きできる権限（0600）で作る（シークレットやトークンを含みうるため）。
///
/// - 一時ファイルの名前は推測できないようにし、すでにあれば失敗する（`create_new`）。共有ディレクトリで
///   シンボリックリンクや既存ファイルを踏まないため。
/// - `file` がシンボリックリンクなら、リンク先を更新する（dotfiles で管理しているプロファイルがリンクのまま残る）。
pub fn write_private_atomic(file: &Path, text: &str) -> Result<(), String> {
    let describe = |what: &str, path: &Path, e: std::io::Error| {
        format!("can not {} {}: {}", what, path.display(), e)
    };
    let missing_parent = || format!("{} has no parent directory", file.display());
    let dir = file
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .ok_or_else(missing_parent)?;
    fs::create_dir_all(dir).map_err(|e| describe("create", dir, e))?;

    let target = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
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
    written
        .and_then(|_| fs::rename(&tmp, &target).map_err(|e| describe("replace", &target, e)))
        .inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
}

#[cfg(test)]
mod test {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!("aurl-fsutil-test-{}-{}", std::process::id(), name));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn creates_missing_directories_and_replaces_the_content() {
        let dir = temp_dir("replace");
        let file = dir.join("a/b/x.json");
        write_private_atomic(&file, "one").unwrap();
        write_private_atomic(&file, "two").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "two");
        let names: Vec<_> = fs::read_dir(file.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, vec!["x.json".to_string()]);
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_file_stays_a_symlink_and_its_target_is_updated() {
        let dir = temp_dir("symlink");
        fs::create_dir_all(dir.join("links")).unwrap();
        fs::create_dir_all(dir.join("real")).unwrap();
        let target = dir.join("real/dev.toml");
        fs::write(&target, "old").unwrap();
        let link = dir.join("links/dev.toml");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        write_private_atomic(&link, "new").unwrap();

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_path_without_a_parent_is_an_error_not_a_panic() {
        assert!(write_private_atomic(Path::new(""), "x").is_err());
        assert!(write_private_atomic(Path::new("bare-name"), "x").is_err());
    }
}
