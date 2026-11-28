//! ファイル書き込みの共通処理。

use std::fs;
use std::io::Write;
use std::path::Path;

/// 同じディレクトリの一時ファイルに書いてから `rename` する。途中で止まっても、壊れたファイルは残らない。
/// 所有者だけが読み書きできる権限（0600）で作る（シークレットやトークンを含みうるため）。
pub fn write_private_atomic(dir: &Path, file: &Path, text: &str) -> Result<(), String> {
    let describe = |what: &str, path: &Path, e: std::io::Error| {
        format!("can not {} {}: {}", what, path.display(), e)
    };
    fs::create_dir_all(dir).map_err(|e| describe("create", dir, e))?;
    let tmp = dir.join(format!(
        ".{}.tmp-{}",
        file.file_name().and_then(|n| n.to_str()).unwrap_or("aurl"),
        std::process::id()
    ));
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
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
        .and_then(|_| fs::rename(&tmp, file).map_err(|e| describe("replace", file, e)))
        .inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
}
