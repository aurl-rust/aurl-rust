use std::io::Write;
use std::process::exit;

use log::error;

mod auth_server_store;
mod authserver;
mod cli;
mod command;
mod digest;
mod discovery;
mod doctor;
mod error_chain;
mod exec;
mod fsutil;
mod host_pattern;
mod init;
mod keychain;
mod logger;
mod oauth2;
mod options;
mod output;
mod paths;
mod preset;
mod profile;
mod profile_view;
mod redact;
mod registration;
mod report;
mod request;
mod secret;
mod session;
mod settings;
mod skill;
#[cfg(test)]
mod test_support;
mod version;

fn print_line(line: &str) -> std::io::Result<()> {
    let mut stdout = std::io::stdout();
    writeln!(stdout, "{}", line).and_then(|_| stdout.flush())
}

#[tokio::main]
async fn main() {
    let command = options::parse_command();
    logger::init_logger(command.verbose());
    let json = command.json();
    match cli::execute(command).await {
        Ok(outcome) => {
            if !outcome.body.is_empty()
                && let Err(e) = print_line(&outcome.body)
            {
                error!("can not write output: {}", e);
                exit(cli::exit_code::ERROR);
            }
            exit(outcome.exit_code());
        }
        Err(e) => {
            error!("{}", e);
            if json && let Err(write_error) = print_line(&report::error(&e)) {
                error!("can not write output: {}", write_error);
            }
            exit(e.exit_code());
        }
    }
}
