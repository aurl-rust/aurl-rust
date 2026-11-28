use std::process::exit;

use log::error;

use crate::cli::AppError;

mod authserver;
mod cli;
mod logger;
mod oauth2;
mod options;
mod output;
mod profile;
mod request;
mod settings;
mod version;

#[tokio::main]
async fn main() {
    let opts = options::parse_opts();
    logger::init_logger(opts.verbose);
    match cli::execute(opts).await {
        Err(AppError::RequestError(e)) => {
            error!("RequestError: {}", e);
            exit(1);
        }
        Err(AppError::ProfileNotFound(profile)) => {
            error!("Profile not found: {}", profile);
            exit(1);
        }
        Err(AppError::Cache(e)) => {
            error!("Token cache error: {}", e);
            exit(1);
        }
        Err(AppError::InvalidOption(e)) => {
            error!("Invalid option: {}", e);
            exit(1);
        }
        Err(AppError::InvalidConfig(e)) => {
            error!("Invalid .aurl/profiles: {}", e);
            exit(1);
        }
        Ok(_) => (),
    }
}
