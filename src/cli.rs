use std::fmt::Display;

use log::debug;
use reqwest::{Client, StatusCode};

use crate::oauth2::{CacheError, TokenCache};
use crate::options::Opts;
use crate::profile::{InvalidConfig as InvalidConfigError, Profile, read_profile};
use crate::request::{Dispatcher, RequestError, Response, same_origin_redirect_policy};
use crate::settings::{Settings, SettingsError};

pub enum AppError {
    ProfileNotFound(String),
    InvalidConfig(InvalidConfigError),
    InvalidOption(SettingsError),
    Cache(CacheError),
    RequestError(RequestError),
}

impl Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AppError::ProfileNotFound(s) => write!(f, "Profile not found: {}", s),
            AppError::InvalidConfig(e) => write!(f, "Invalid ~/.aurl/profiles: {}", e),
            AppError::InvalidOption(e) => write!(f, "Invalid option: {}", e),
            AppError::Cache(e) => write!(f, "Token cache error: {}", e),
            AppError::RequestError(e) => write!(f, "{}", e),
        }
    }
}

/// 実行結果。`body` は標準出力に出す内容（レスポンス本文または curl スニペット）
pub struct Outcome {
    pub body: String,
    /// 実際に送信した場合のステータスコード（curl 出力のときは None）
    pub status: Option<StatusCode>,
}

/// 終了コード
pub mod exit_code {
    pub const SUCCESS: i32 = 0;
    /// 設定・オプション・認証・通信のエラー
    pub const ERROR: i32 = 1;
    /// HTTP ステータスが 400 以上（curl の --fail と同じ値）
    pub const HTTP_ERROR: i32 = 22;
}

impl Outcome {
    pub fn exit_code(&self) -> i32 {
        match self.status {
            Some(status) if status.is_client_error() || status.is_server_error() => {
                exit_code::HTTP_ERROR
            }
            _ => exit_code::SUCCESS,
        }
    }
}

pub async fn execute(opts: Opts) -> Result<Outcome, AppError> {
    debug!("{:?}", opts);
    let profile = Profile::new(opts.profile.as_str());

    let config = read_profile(&profile.name)
        .map_err(AppError::InvalidConfig)?
        .ok_or(AppError::ProfileNotFound(profile.name))?;
    let settings = Settings::resolve(opts, &config).map_err(AppError::InvalidOption)?;
    let client = Client::builder()
        .redirect(same_origin_redirect_policy())
        .build()
        .map_err(|e| AppError::RequestError(RequestError::Http(e)))?;
    let cache = TokenCache::user_default().map_err(AppError::Cache)?;
    let dispatcher = Dispatcher { client, cache };

    match dispatcher
        .send(&settings, &config)
        .await
        .map_err(AppError::RequestError)?
    {
        Response::Dispatched(res) => {
            let status = res.status();
            debug!("status: {}", status);
            let body = res
                .text()
                .await
                .map_err(|e| AppError::RequestError(RequestError::Http(e)))?;
            Ok(Outcome {
                body,
                status: Some(status),
            })
        }
        Response::SnippetGenerated(snippet) => Ok(Outcome {
            body: snippet,
            status: None,
        }),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn outcome(status: Option<u16>) -> Outcome {
        Outcome {
            body: String::new(),
            status: status.map(|s| StatusCode::from_u16(s).unwrap()),
        }
    }

    #[test]
    fn exit_code_reflects_http_status() {
        assert_eq!(outcome(Some(200)).exit_code(), exit_code::SUCCESS);
        assert_eq!(outcome(Some(302)).exit_code(), exit_code::SUCCESS);
        assert_eq!(outcome(Some(404)).exit_code(), exit_code::HTTP_ERROR);
        assert_eq!(outcome(Some(503)).exit_code(), exit_code::HTTP_ERROR);
        assert_eq!(outcome(None).exit_code(), exit_code::SUCCESS);
    }
}
