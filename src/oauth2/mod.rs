mod config;
mod device;
mod grant;
mod pkce;
mod token;

use std::fmt::Display;

use crate::error_chain::HttpError;
use crate::secret::SecretError;

#[cfg(test)]
pub use config::Grant;
pub use config::{
    ConfigError, Endpoints, GrantType, OAuth2Config, RedirectDefaults, needs_discovery,
};
pub use token::{AccessToken, CacheError, TokenCache, TokenState};

#[derive(Debug)]
pub enum AccessTokenError {
    InvalidConfig(String),
    HttpError(HttpError),
    AuthorizationFailed(String),
    Secret(SecretError),
    InteractionRequired(String),
}

impl Display for AccessTokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AccessTokenError::InvalidConfig(s) => write!(f, "Invalid Config: {}", s),
            AccessTokenError::HttpError(e) => write!(f, "{}", crate::error_chain::with_causes(e)),
            AccessTokenError::AuthorizationFailed(s) => write!(f, "Authorization failed: {}", s),
            AccessTokenError::Secret(e) => write!(f, "Can not read the secret: {}", e),
            AccessTokenError::InteractionRequired(profile) => write!(
                f,
                "Signing in needs a browser, but --non-interactive is set and there is no valid token. A person must run `aurl login {}`",
                profile
            ),
        }
    }
}

impl AccessTokenError {
    pub fn rejects_refresh_token(&self) -> bool {
        matches!(
            self,
            AccessTokenError::HttpError(e)
                if matches!(e.status().map(|s| s.as_u16()), Some(400 | 401 | 403))
        )
    }

    pub fn suggests_stale_endpoint(&self) -> bool {
        matches!(
            self,
            AccessTokenError::HttpError(e)
                if e.is_connect() || e.status() == Some(reqwest::StatusCode::NOT_FOUND)
        )
    }
}

impl From<SecretError> for AccessTokenError {
    fn from(e: SecretError) -> Self {
        AccessTokenError::Secret(e)
    }
}

impl From<reqwest::Error> for AccessTokenError {
    fn from(e: reqwest::Error) -> Self {
        AccessTokenError::HttpError(e.into())
    }
}
