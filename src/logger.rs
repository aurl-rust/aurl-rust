use log::LevelFilter;
use log4rs::append::console::{ConsoleAppender, Target};
use log4rs::config::{Appender, Config, Root};
use log4rs::encode::pattern::PatternEncoder;

/// ログはすべて標準エラー出力に出す（標準出力はレスポンス本文と curl スニペット専用）
pub fn init_logger(verbose: bool) {
    let (level, pattern) = if verbose {
        (LevelFilter::Debug, "**** {m}{n}")
    } else {
        (LevelFilter::Info, "{m}{n}")
    };
    let stderr = ConsoleAppender::builder()
        .target(Target::Stderr)
        .encoder(Box::new(PatternEncoder::new(pattern)))
        .build();
    let config = Config::builder()
        .appender(Appender::builder().build("stderr", Box::new(stderr)))
        .build(Root::builder().appender("stderr").build(level));
    match config {
        Ok(config) => {
            if let Err(e) = log4rs::init_config(config) {
                eprintln!("can not initialize logger: {}", e);
            }
        }
        Err(e) => eprintln!("can not configure logger: {}", e),
    }
}
