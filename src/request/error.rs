use crate::error_chain::{HttpError, with_causes};
use crate::oauth2::AccessTokenError;
use crate::request::allowed_hosts::Refusal;
use std::fmt::Display;

#[derive(Debug)]
pub enum RequestError {
    OAuth(AccessTokenError),
    Http(HttpError),
    InvalidHeader(String),
    HostNotAllowed(Refusal),
}

impl std::error::Error for RequestError {}

impl From<reqwest::Error> for RequestError {
    fn from(e: reqwest::Error) -> Self {
        RequestError::Http(e.into())
    }
}

impl Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RequestError::OAuth(e) => write!(f, "OAuth Process Error. {}", e),
            RequestError::Http(e) => write!(f, "Http Process Error. {}", with_causes(e)),
            RequestError::InvalidHeader(s) => write!(f, "Invalid Request Header. {}", s),
            RequestError::HostNotAllowed(refusal) => {
                write!(f, "Refused to send the token. {}", refusal)
            }
        }
    }
}
