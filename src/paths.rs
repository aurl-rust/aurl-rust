//! 設定と状態の保存先。
//!
//! | 種類 | 内容 | 優先順位 |
//! |------|------|----------|
//! | 設定 | プロファイル（人が編集する） | `AURL_CONFIG_DIR` ＞ `$XDG_CONFIG_HOME/aurl` ＞ `~/.config/aurl` |
//! | 状態 | トークン、認可サーバのメタデータ（消しても再生成できる） | `AURL_STATE_DIR` ＞ `$XDG_STATE_HOME/aurl` ＞ `~/.local/state/aurl` |
//!
//! XDG の変数は、相対パスなら無視する（XDG Base Directory の仕様）。`AURL_*_DIR` は
//! テストやモックサーバでの確認用に、保存先を丸ごと差し替えるために使う。
//! Windows は `~/.config` ではなく `dirs` が返す `%APPDATA%` と `%LOCALAPPDATA%` を使う。

use std::fmt::Display;
use std::path::PathBuf;

pub const CONFIG_DIR_ENV: &str = "AURL_CONFIG_DIR";
pub const STATE_DIR_ENV: &str = "AURL_STATE_DIR";

#[derive(Debug, Clone, PartialEq)]
pub struct ConfigPaths {
    config_dir: PathBuf,
    state_dir: PathBuf,
}

#[derive(Debug, PartialEq)]
pub enum PathsError {
    NoHomeDir,
}

impl Display for PathsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PathsError::NoHomeDir => write!(
                f,
                "can not find home directory (set {} and {} to choose where aurl stores its files)",
                CONFIG_DIR_ENV, STATE_DIR_ENV
            ),
        }
    }
}

impl ConfigPaths {
    /// 実際の環境変数とホームディレクトリから決める
    pub fn from_env() -> Result<ConfigPaths, PathsError> {
        ConfigPaths::resolve(|key| std::env::var(key).ok(), dirs::home_dir())
    }

    /// 環境変数の読み方とホームディレクトリを引数で受け取る（テストで実際の環境に触れないため）
    pub fn resolve(
        get: impl Fn(&str) -> Option<String>,
        home: Option<PathBuf>,
    ) -> Result<ConfigPaths, PathsError> {
        Ok(ConfigPaths {
            config_dir: resolve_dir(&get, CONFIG_DIR_ENV, "XDG_CONFIG_HOME", &home, Base::Config)?,
            state_dir: resolve_dir(&get, STATE_DIR_ENV, "XDG_STATE_HOME", &home, Base::State)?,
        })
    }

    /// プロファイル（`<name>.toml`）の置き場
    pub fn profiles_dir(&self) -> PathBuf {
        self.config_dir.join("profiles")
    }

    /// アクセストークンのキャッシュ（`<profile>.json`）の置き場
    pub fn token_dir(&self) -> PathBuf {
        self.state_dir.join("token")
    }

    /// 認可サーバのメタデータのキャッシュの置き場
    pub fn auth_servers_dir(&self) -> PathBuf {
        self.state_dir.join("auth_servers")
    }
}

#[derive(Clone, Copy)]
enum Base {
    Config,
    State,
}

fn resolve_dir(
    get: &impl Fn(&str) -> Option<String>,
    override_key: &str,
    xdg_key: &str,
    home: &Option<PathBuf>,
    base: Base,
) -> Result<PathBuf, PathsError> {
    if let Some(dir) = non_empty(get, override_key) {
        return Ok(PathBuf::from(dir));
    }
    if let Some(dir) = non_empty(get, xdg_key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return Ok(dir.join("aurl"));
    }
    default_base(home, base)
        .map(|dir| dir.join("aurl"))
        .ok_or(PathsError::NoHomeDir)
}

fn non_empty(get: &impl Fn(&str) -> Option<String>, key: &str) -> Option<String> {
    get(key).filter(|v| !v.is_empty())
}

#[cfg(not(windows))]
fn default_base(home: &Option<PathBuf>, base: Base) -> Option<PathBuf> {
    let home = home.as_ref()?;
    Some(match base {
        Base::Config => home.join(".config"),
        Base::State => home.join(".local").join("state"),
    })
}

#[cfg(windows)]
fn default_base(_home: &Option<PathBuf>, base: Base) -> Option<PathBuf> {
    match base {
        Base::Config => dirs::config_dir(),
        Base::State => dirs::data_local_dir(),
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use std::collections::HashMap;

    fn paths(env: &[(&str, &str)], home: Option<&str>) -> Result<ConfigPaths, PathsError> {
        let map: HashMap<String, String> = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        ConfigPaths::resolve(|k| map.get(k).cloned(), home.map(PathBuf::from))
    }

    #[cfg(not(windows))]
    #[test]
    fn defaults_live_under_home() {
        let p = paths(&[], Some("/home/u")).unwrap();
        assert_eq!(
            p.profiles_dir(),
            PathBuf::from("/home/u/.config/aurl/profiles")
        );
        assert_eq!(
            p.token_dir(),
            PathBuf::from("/home/u/.local/state/aurl/token")
        );
        assert_eq!(
            p.auth_servers_dir(),
            PathBuf::from("/home/u/.local/state/aurl/auth_servers")
        );
    }

    #[test]
    fn xdg_variables_are_used_with_aurl_suffix() {
        let p = paths(
            &[
                ("XDG_CONFIG_HOME", "/x/config"),
                ("XDG_STATE_HOME", "/x/state"),
            ],
            None,
        )
        .unwrap();
        assert_eq!(p.profiles_dir(), PathBuf::from("/x/config/aurl/profiles"));
        assert_eq!(p.token_dir(), PathBuf::from("/x/state/aurl/token"));
    }

    #[test]
    fn aurl_variables_win_and_are_not_suffixed() {
        let p = paths(
            &[
                (CONFIG_DIR_ENV, "/tmp/c"),
                (STATE_DIR_ENV, "/tmp/s"),
                ("XDG_CONFIG_HOME", "/x/config"),
                ("XDG_STATE_HOME", "/x/state"),
            ],
            Some("/home/u"),
        )
        .unwrap();
        assert_eq!(p.profiles_dir(), PathBuf::from("/tmp/c/profiles"));
        assert_eq!(p.token_dir(), PathBuf::from("/tmp/s/token"));
    }

    #[cfg(not(windows))]
    #[test]
    fn relative_or_empty_xdg_is_ignored() {
        let p = paths(
            &[("XDG_CONFIG_HOME", "relative/dir"), ("XDG_STATE_HOME", "")],
            Some("/home/u"),
        )
        .unwrap();
        assert_eq!(
            p.profiles_dir(),
            PathBuf::from("/home/u/.config/aurl/profiles")
        );
        assert_eq!(
            p.token_dir(),
            PathBuf::from("/home/u/.local/state/aurl/token")
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn no_home_is_an_error_unless_overridden() {
        assert_eq!(paths(&[], None), Err(PathsError::NoHomeDir));
        assert!(paths(&[(CONFIG_DIR_ENV, "/c"), (STATE_DIR_ENV, "/s")], None).is_ok());
    }
}
