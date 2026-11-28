use std::io::Write;
use std::process::exit;

use log::error;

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
        Ok(outcome) => {
            // 本文は標準出力へ（ログやエラーは標準エラー出力）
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
