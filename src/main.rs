use std::io::Write;
use std::process::exit;

use log::error;

mod auth_server_store;
mod authserver;
mod cli;
mod digest;
mod discovery;
mod error_chain;
mod fsutil;
mod host_pattern;
mod init;
mod logger;
mod oauth2;
mod options;
mod output;
mod paths;
mod profile;
mod request;
mod secret;
mod settings;
#[cfg(test)]
mod test_support;
mod version;

#[tokio::main]
async fn main() {
    let command = options::parse_command();
    logger::init_logger(command.verbose());
    match cli::execute(command).await {
        Ok(outcome) => {
            let mut stdout = std::io::stdout();
            if let Err(e) = writeln!(stdout, "{}", outcome.body).and_then(|_| stdout.flush()) {
                error!("can not write output: {}", e);
                exit(cli::exit_code::ERROR);
            }
            exit(outcome.exit_code());
        }
        Err(e) => {
            error!("{}", e);
            exit(cli::exit_code::ERROR);
        }
    }
}
