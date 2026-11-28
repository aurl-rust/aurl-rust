use std::fmt::Display;

use log::{debug, info};
use reqwest::Client;

use options::Opts;

use crate::oauth2::{CacheError, TokenCache};
use crate::options;
use crate::profile::{read_profile, InvalidConfig as InvalidConfigError, Profile};
use crate::request::{same_origin_redirect_policy, Dispatcher, RequestError, Response};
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
            AppError::ProfileNotFound(s) => write!(f, "Not Found Profile. {}", s),
            AppError::InvalidConfig(e) => write!(f, "Invalid Configuration. {}", e),
            AppError::InvalidOption(e) => write!(f, "Invalid Option. {}", e),
            AppError::Cache(e) => write!(f, "Token cache error. {}", e),
            AppError::RequestError(e) => write!(f, "{}", e),
        }
    }
}

pub async fn execute(opts: Opts) -> Result<(), AppError> {
    debug!("{:?}", opts);
    let profile = Profile::new(opts.profile.as_str());

    let config = read_profile(&profile.name)
        .map_err(AppError::InvalidConfig)?
        .ok_or(AppError::ProfileNotFound(profile.name))?;
    let settings = Settings::resolve(opts, &config).map_err(AppError::InvalidOption)?;
    let client = Client::builder()
        .redirect(same_origin_redirect_policy())
        .build()
        .unwrap();
    let cache = TokenCache::user_default().map_err(AppError::Cache)?;
    let dispatcher = Dispatcher { client, cache };

    let res = dispatcher
        .send(&settings, &config)
        .await
        .map_err(AppError::RequestError)?;

    let body = match res {
        Response::Dispatched(r) => r.text().await,
        Response::SnippetGenerated(snippet) => Ok(snippet),
    }
    .map_err(|e| AppError::RequestError(RequestError::Http(e)))?;
    info!("{:}", body);
    Ok(())
}
