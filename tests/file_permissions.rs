#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const PROFILE: &str = "grant_type = \"client_credentials\"\nclient_id = \"abc\"\nclient_secret = \"s\"\nscopes = \"read\"\nauth_server_token_endpoint = \"http://127.0.0.1:9/token\"\n";

struct Home(PathBuf);

impl Home {
    fn new() -> Home {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "aurl file permissions-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("config/profiles")).unwrap();
        fs::create_dir_all(dir.join("state/token")).unwrap();
        Home(dir)
    }

    fn profile(&self) -> PathBuf {
        self.0.join("config/profiles/dev.toml")
    }

    fn token(&self) -> PathBuf {
        self.0.join("state/token/dev.json")
    }

    fn stderr_of_a_request(&self) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_aurl"))
            .args(["-p", "dev", "--timeout", "5", "http://127.0.0.1:9/api"])
            .env("AURL_CONFIG_DIR", self.0.join("config"))
            .env("AURL_STATE_DIR", self.0.join("state"))
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .output()
            .unwrap();
        String::from_utf8(output.stderr).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_with_mode(file: &Path, text: &str, mode: u32) {
    fs::write(file, text).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
}

fn repair_command(file: &Path) -> String {
    format!("chmod 600 '{}'", file.display())
}

#[test]
fn a_profile_that_others_can_access_is_reported_with_the_command_to_fix_it() {
    for mode in [0o644, 0o640, 0o604, 0o620, 0o602] {
        let home = Home::new();
        write_with_mode(&home.profile(), PROFILE, mode);

        let stderr = home.stderr_of_a_request();

        assert!(
            stderr.contains(&repair_command(&home.profile())),
            "{mode:o}: {stderr}"
        );
        assert!(stderr.contains(&format!("0{mode:o}")), "{mode:o}: {stderr}");
    }
}

#[test]
fn a_token_file_that_others_can_access_is_reported() {
    let home = Home::new();
    write_with_mode(&home.profile(), PROFILE, 0o600);
    write_with_mode(&home.token(), "{}", 0o644);

    let stderr = home.stderr_of_a_request();

    assert!(stderr.contains(&repair_command(&home.token())), "{stderr}");
    assert!(
        !stderr.contains(&repair_command(&home.profile())),
        "{stderr}"
    );
}

#[test]
fn files_only_the_owner_can_access_are_not_reported() {
    for mode in [0o600, 0o400, 0o700] {
        let home = Home::new();
        write_with_mode(&home.profile(), PROFILE, mode);
        write_with_mode(&home.token(), "{}", 0o600);

        let stderr = home.stderr_of_a_request();

        assert!(!stderr.contains("chmod"), "{mode:o}: {stderr}");
    }
}
