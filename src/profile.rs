use std::fmt::Display;
use std::path::PathBuf;

use tini::Ini;

use crate::oauth2::OAuth2Config;

#[derive(Debug)]
pub enum InvalidConfig {
    MissingFields(String),
    IniFileError(tini::Error),
    InvalidGrantType(String),
}

impl Display for InvalidConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InvalidConfig::MissingFields(s) => write!(
                f,
                "Missing Configuration Field. Check Your Profile Configuration: {}",
                s
            ),
            InvalidConfig::IniFileError(e) => write!(
                f,
                "Configuration Error. Check Your Profile Configuration: {}",
                e
            ),
            InvalidConfig::InvalidGrantType(s) => write!(f, "Invalid GrantType: {}", s),
        }
    }
}

pub struct Profile {
    pub name: String,
}

impl Profile {
    pub fn new(name: &str) -> Profile {
        Profile {
            name: name.to_string(),
        }
    }

    fn basedir() -> PathBuf {
        let mut home = dirs::home_dir().unwrap();
        home.push(".aurl/");
        home
    }

    pub fn config_file() -> PathBuf {
        let mut file = Profile::basedir();
        file.push("profiles");
        file
    }
}

/// `~/.aurl/profiles` から指定したプロファイルだけを読み込む。
/// 他のプロファイルに不備があっても影響しない。存在しなければ `Ok(None)`。
pub fn read_profile(name: &str) -> Result<Option<OAuth2Config>, InvalidConfig> {
    let config = Ini::from_file(&Profile::config_file()).map_err(InvalidConfig::IniFileError)?;
    find_profile(&config, name)
}

fn find_profile(config: &Ini, name: &str) -> Result<Option<OAuth2Config>, InvalidConfig> {
    if !config.iter().any(|(section, _)| section == name) {
        return Ok(None);
    }
    OAuth2Config::from_section(|key| config.get(name, key)).map(Some)
}

#[cfg(test)]
mod test {
    use super::*;

    const PROFILES: &str = "
[good]
grant_type = client_credentials
client_id = cid
auth_server_token_endpoint = https://auth.example.com/token
scopes = read

[broken]
grant_type = password
client_id = cid
auth_server_token_endpoint = https://auth.example.com/token
scopes = read
";

    #[test]
    fn broken_profile_does_not_affect_others() {
        let ini = Ini::from_string(PROFILES).unwrap();
        assert_eq!(
            find_profile(&ini, "good").unwrap().unwrap().client_id,
            "cid"
        );
        assert!(matches!(
            find_profile(&ini, "broken"),
            Err(InvalidConfig::MissingFields(f)) if f == "username"
        ));
    }

    #[test]
    fn unknown_profile_is_none() {
        let ini = Ini::from_string(PROFILES).unwrap();
        assert!(find_profile(&ini, "nothing").unwrap().is_none());
    }
}
