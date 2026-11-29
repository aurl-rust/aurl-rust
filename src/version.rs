pub fn number() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn name() -> String {
    format!("aurl-rust {:}", number())
}
