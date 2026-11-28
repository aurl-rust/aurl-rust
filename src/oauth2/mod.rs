//! OAuth2 のトークン取得とキャッシュ。
//!
//! - `config`: プロファイルから読み込むグラントごとの設定（足りない項目は読み込み時にエラー）
//! - `grant`: トークンエンドポイント・認可エンドポイントとのやりとり
//! - `token`: アクセストークンとキャッシュ（保存先は差し替え可能）
//! - `pkce`: PKCE の verifier / challenge と state の生成
mod config;
mod grant;
mod pkce;
mod token;

use std::fmt::Display;

use crate::secret::SecretError;

#[cfg(test)]
pub use config::Grant;
pub use config::{Endpoints, GrantType, OAuth2Config, needs_discovery};
pub use token::TokenCache;

#[derive(Debug)]
pub enum AccessTokenError {
    InvalidConfig(String),
    HttpError(reqwest::Error),
    AuthorizationFailed(String),
    Secret(SecretError),
}

impl Display for AccessTokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AccessTokenError::InvalidConfig(s) => write!(f, "Invalid Config: {}", s),
            AccessTokenError::HttpError(e) => write!(f, "{}", crate::request::with_causes(e)),
            AccessTokenError::AuthorizationFailed(s) => write!(f, "Authorization failed: {}", s),
            AccessTokenError::Secret(e) => write!(f, "Can not read the secret: {}", e),
        }
    }
}

impl From<SecretError> for AccessTokenError {
    fn from(e: SecretError) -> Self {
        AccessTokenError::Secret(e)
    }
}

impl From<reqwest::Error> for AccessTokenError {
    fn from(e: reqwest::Error) -> Self {
        AccessTokenError::HttpError(e)
    }
}
