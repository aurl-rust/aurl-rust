use std::time::Duration;

use reqwest::Client;

use super::{Check, Status, secret_available};
use crate::command::within;
use crate::error_chain::HttpError;
use crate::keychain::{OsKeychain, Presence, SecretStore};
use crate::secret::SecretRef;

pub async fn observe(secret: &SecretRef, timeout: Duration) -> Option<Presence> {
    match secret {
        SecretRef::Env(var) => Some(if std::env::var_os(var).is_some() {
            Presence::Present
        } else {
            Presence::Missing
        }),
        SecretRef::Keychain(item) => Some(
            within(timeout, OsKeychain.presence(item), || {
                Presence::Unknown(format!("no answer in {} seconds", timeout.as_secs()))
            })
            .await,
        ),
        SecretRef::Literal(_) | SecretRef::Command(_) => None,
    }
}

pub async fn secret_check(
    name: &'static str,
    secret: Option<&SecretRef>,
    timeout: Duration,
) -> Check {
    let observed = match secret {
        Some(secret) => observe(secret, timeout).await,
        None => None,
    };
    secret_available(name, secret, observed)
}

pub async fn token_endpoint(client: &Client, url: &str, timeout: Duration) -> Check {
    match client.get(url).timeout(timeout).send().await {
        Ok(response) => Check::new(
            "token endpoint",
            Status::Ok,
            format!("reachable (HTTP {})", response.status().as_u16()),
        ),
        Err(e) => Check::new(
            "token endpoint",
            Status::Fail,
            HttpError::from(e).to_string(),
        ),
    }
}
