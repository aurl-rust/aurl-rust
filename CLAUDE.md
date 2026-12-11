# CLAUDE.md

This file provides guidance for Claude Code when working on the aurl-rust repository.

## Project Overview

**aurl-rust** is an OAuth2-enabled HTTP client CLI tool written in Rust. It automatically handles OAuth2 authentication flows (Authorization Code with PKCE, Device Code (RFC 8628), Password, Client Credentials), manages access token caching, and makes HTTP requests with automatic token injection. It can also output curl command snippets instead of executing requests directly. `aurl init --auth-server <URL>` (or `--preset auth0|entra|okta|keycloak|google` with `--domain` / `--tenant` / `--realm`) creates a profile from the authorization server's metadata (RFC 8414 / OIDC discovery). `aurl login` / `logout` / `status` manage the cached token apart from requests. `aurl skill install --agent claude,cursor` writes the agent skill (also shipped as a Claude Code plugin: `.claude-plugin/marketplace.json`, `plugins/aurl/`; run `claude plugin validate .` and `claude plugin validate plugins/aurl` after changing them; `version` in `plugins/aurl/.claude-plugin/plugin.json` must equal the crate version, which a test checks, so bump both for a release). `aurl profile list` / `show` / `validate` / `doctor` inspect profiles (secrets are never printed; `doctor` runs every check and exits 1 if one fails).

## Build and Test Commands

```bash
# Build (debug)
cargo build

# Build (release)
cargo build --release

# Run all tests
cargo test --verbose

# Format code (required before committing)
cargo fmt

# Lint (warnings are treated as errors in CI)
cargo clippy -- -D warnings

# Run fmt check, clippy and tests (mirrors CI)
cargo fmt --check && cargo clippy -- -D warnings && cargo test --verbose

# Formal verification with Kani (Linux/macOS; CI job `kani`)
cargo install --locked --version 0.68.0 kani-verifier && cargo kani setup  # once
cargo kani                                  # all proof harnesses
cargo kani --harness fresh_token_is_valid   # one harness
```

### Formal verification (Kani)

Proof harnesses live in `#[cfg(kani)] mod verification` next to the code they check (they are not compiled by `cargo build/test`; `Cargo.toml` declares `cfg(kani)` so clippy does not warn). They prove properties for *every* input, which unit tests cannot:

| Harness | Property |
|---|---|
| `oauth2::token::verification::expires_at_is_total_and_not_before_now` | TTL computation never panics/overflows and is never before `now` |
| `oauth2::token::verification::fresh_token_is_valid` | a token saved with `expires_in` above the 30 s leeway is valid immediately |
| `oauth2::token::verification::short_lived_token_is_never_reused` | a token saved with `expires_in` of 30 s or less is invalid immediately |
| `oauth2::token::verification::validity_is_monotonic` | once expired, a token never becomes valid again; no TTL means invalid |
| `version::verification::version_order_is_lexicographic` | `Version` order is `(major, minor, patch)` lexicographic, for every `u64` triple |
| `request::dispatcher::verification::retry_loop_is_bounded` | whatever statuses the server returns, at most 2 attempts, and the first 401 from a server that was sent the token is always retried |

Use Kani for pure logic over integers/enums (time, counters, state decisions). Keep harnesses small: string parsing, URL handling, hashing and async/network code are too expensive to model check — cover those with proptest instead. When you change code a harness covers, update the harness in the same PR and run `cargo kani`. If Kani reports a counterexample, fix the code; only add `kani::assume`/`any_where` for preconditions that genuinely cannot happen, with a comment explaining why.

### Property tests (proptest)

`proptest` (dev-dependency) checks properties over many generated inputs inside the normal `cargo test` run: callback parsing never panics and round-trips any `code`/`state` (`authserver.rs`), redirect decisions never leave the policy scope, never downgrade https to http, keep credentials only while every hop is on the original origin and never repeat a request (`request/redirect.rs`; host patterns in `host_pattern.rs`), a redirected request never carries a sensitive header to another origin (`request/follow.rs`), `allowed_hosts` passes only a listed host over https or loopback http (`request/allowed_hosts.rs`), PKCE challenges are always 43 base64url chars (`oauth2/pkce.rs`), `-H` beats profile defaults regardless of header-name case (`settings.rs`), discovery URL candidates never panic and stay on the issuer's origin (`discovery.rs`), profile names never escape the profiles directory (`profile.rs`), redacted URLs keep no userinfo, query value or fragment (`redact.rs`), and `expires_in` is read the same from a number or its string while other values are errors (`oauth2/token.rs`), a secret command output is accepted only as one non-empty line (`command.rs`), `Version` parsing never panics and shows an accepted text back unchanged (`version.rs`; the order is covered by a unit test and the Kani harness), `security` arguments keep any service/account as the value of `-s` / `-a`, and a keychain reference round-trips through the profile file (`secret/toml.rs`). Prefer a property test over a single example when a function takes untrusted input (server responses, the redirect URL, CLI strings).

## Architecture

```
src/
├── main.rs           # Entry point; initializes logger and calls CLI execution
├── cli.rs            # Main CLI logic; `execute` dispatches to a request (loads the profile, resolves endpoints, runs the dispatcher), to `aurl init`, or to `login` / `logout` / `status`
├── options.rs        # Parses command-line arguments via clap (`Opts` for requests, one `*Opts` per subcommand, `Command` picks one by argv[1])
├── settings.rs       # Resolves Opts + profile into Settings, and InitOpts into InitSettings (the single place that maps options to behavior)
├── paths.rs          # Where files live: config (profiles) and state (tokens, metadata cache). XDG, `AURL_CONFIG_DIR` / `AURL_STATE_DIR`; pure and injectable
├── fsutil.rs         # `write_private_atomic` (temp file + rename) and `create_private_new` (fails if the file exists, even under concurrent runs; best-effort on filesystems without hard links); both mode 0600; `warn_if_others_can_access`, called where a profile or a token file is read (no check on Windows)
├── host_pattern.rs   # `HostPattern` (exact host, or `*.` for subdomains only), `is_subdomain` and `is_loopback`
├── profile.rs        # `ProfileStore`: one TOML file per profile; typed reads (`ProfileData`) and key-level updates that keep comments (`toml_edit`); a secret key is read and written through `secret::toml` (`profile.rs` only adds the key to its error). `min_aurl_version` parses to a `Version` (an invalid text is an error naming the key) and is read from the `DocumentMut` before any other key, so a newer aurl's key or secret source can not hide it. `require`, `read` and `update` refuse a profile that needs a newer aurl with `ProfileError::RequiresNewerAurl` before parsing the rest: request, `login`, `status`, `exec`, `profile validate` and `init` (which reads the profile before discovery, so it neither rewrites the file nor uses the network) stop there. `inspect` is the only read that does not refuse: it returns `Inspection::Unsupported` with whatever the other keys parse to, and only `profile show` (prints `min_aurl_version` and an `unsupported` note, exit 0) and `doctor` (fails its `aurl version` check and stops) use it. `logout` (`contains`) and `list` (`names`) never parse a profile. With `--json` the error code is `aurl_too_old` (`report.rs`). `ProfileData::parse` (no check) exists only in tests
├── digest.rs         # `sha256_hex`: hex SHA-256 of NUL-separated parts (token fingerprint; metadata cache file names, where a single part is the plain SHA-256)
├── error_chain.rs    # `with_causes`: error text including its causes (reqwest's Display omits them); `HttpError`: a `reqwest::Error` whose URL is redacted. Shared by request, oauth2 and discovery
├── redact.rs         # What may appear in logs and errors: `is_sensitive_header`, `redact_url`, `RedactedHeaders` and the helpers for hand-written `Debug`
├── command.rs        # Running a program for its stdout: `output_of` (no shell, empty stdin, output limited to `MAX_COMMAND_OUTPUT`), `single_line`, `CommandFailure` (its `Display` is the user-visible text) and `within` (the one timeout wrapper; the caller says what a timeout becomes). Depends on no other aurl module, so `secret` and `keychain` can both use it
├── secret/
│   ├── mod.rs        # `SecretRef` (literal, `{ env = "NAME" }`, `{ cmd = [...] }` or `{ keychain = { service, account } }`) and the redacting `Secret`; resolved only when a token is requested. `SecretRef::resolve` is the only place that rejects an empty value (`Keychain::read` returns the raw string). Depends on `command` and `keychain`
│   └── toml.rs       # The TOML form of a `SecretRef`, the only place that knows it: `parse` (error text without the key; `profile.rs` adds it), `to_value` (what `ProfileStore` writes) and `masked` (the text of `aurl init` and `aurl profile show`: `Masking` says what replaces a literal and the `cmd` arguments, so `init` shows `***` and `show` shows `<redacted>` with "(arguments hidden)"; names are quoted as TOML by `toml_edit`, never with `{:?}`). A secret source is added in `SecretRef`, `parse`, `to_value`, `masked` and `profile_view::secret_json` (the JSON of `show`)
├── keychain.rs       # `KeychainItem`, the `Keychain` trait (`read`, `presence`), `OsKeychain`, which delegates without a runtime branch to one `#[cfg]` module (`macos`: `security` through `SecurityTool`; `windows`: Credential Manager; `other`: `KeychainFailure::Unavailable` with the `cmd` hint). Each module has `read`, `presence` and `registration_hint`. `SecurityTool` is compiled for macOS and for unix tests, so its script tests run on Linux; `Tool`, `LineBreak` and `Unavailable` exist only where something constructs them (or in tests), so no `#[allow(dead_code)]`. The fake store is for tests. Imports `command`, never `secret`
├── discovery.rs      # RFC 8414 / OIDC metadata: candidate URLs, fetch, validation. Standalone (no oauth2/profile dependency) so MCP authorization checks can reuse it
├── auth_server_store.rs  # Metadata cache in the state dir, keyed by sha256 of the auth server URL
├── registration.rs  # Dynamic Client Registration (RFC 7591): `RegistrationRequest` (pure body) and `register`; standalone like `discovery.rs`. Used by `aurl init --register`, which registers only after a dry `plan` succeeded, refuses a profile that already has a client_id, and never stores `registration_access_token`
├── init.rs           # `aurl init`: `plan` (pure) decides what to write; `run` does discovery, registration and the writes; the profile text it prints hides secrets with `secret::toml::masked` (`***`)
├── preset.rs         # `Preset` (auth0, entra, okta, keycloak, google) builds the auth server URL for `aurl init --preset`; pure
├── profile_view.rs   # Output of `aurl profile list` / `show` / `validate` (pure; literal secrets are `<redacted>`, `cmd` shows only the program; the text form is `secret::toml::masked`, the JSON form `secret_json` stays here)
├── doctor/
│   ├── mod.rs        # `aurl profile doctor`: `Check` / `Status`, the pure checks (grant and PKCE support, secret availability from an observed `Presence`, cached token) and the report
│   └── probe.rs      # The I/O behind the checks: `observe` (an environment variable or a keychain item as `Presence`; `None` for a literal or `cmd`, which are not checked), `secret_check`, `token_endpoint`. The check sequence is `cli::doctor_checks`, which stays in `cli.rs` because it uses the endpoint resolution (`endpoints_for`) that returns `AppError`
├── skill.rs          # `aurl skill install|print|path`: the agent skill embedded from `plugins/aurl/skills/aurl/SKILL.md` (`include_str!`, so the plugin files and the binary can not drift), where each agent looks for it (`Agent`, `Scope`, `Roots`; `AURL_AGENT_HOME` replaces the home dir), and the install rules: a file that ends with aurl's version marker is replaced when the version differs, the same text is left alone, anything else is a conflict that stops every write unless `--force`
├── exec.rs           # `aurl exec`: environment variable name check, the exit code of the command (128 + signal), and `ExecError` (a profile with `allowed_hosts` is refused, because aurl can not limit where a command sends the token)
├── session.rs        # `Session`: what `login` / `status` show about a cached token, and when a person must sign in
├── oauth2/
│   ├── mod.rs            # AccessTokenError and re-exports
│   ├── config.rs         # OAuth2Config + Grant enum + Endpoints; built from ProfileData and discovered endpoints; required fields per grant are validated here, and the token endpoint must be https (http only for localhost, as `discovery::check_url`)
│   ├── grant.rs          # Token requests per grant (resolves secrets first); authorization code flow (PKCE + state verification)
│   ├── device.rs         # Device Code grant (RFC 8628): device authorization request, then polling the token endpoint (`authorization_pending`, `slow_down` adds 5 s, other errors fail). The user code and URL are logged (stderr); the device code is never logged
│   ├── pkce.rs           # PKCE verifier/challenge (S256) and random state
│   └── token.rs          # AccessToken and TokenCache (cache dir is injectable; tests use a temp dir)
├── authserver.rs     # Local callback server; parses code/state/error from the redirect, 404 for other paths
├── logger.rs         # Configures log4rs with debug/info verbosity levels
├── version.rs        # Version info; `Version` (`X.Y.Z`: three decimal numbers, no leading zeros, no pre-release) is the type of the profile's `min_aurl_version`; `Version::running()` is this aurl; `Version::running()` ignores a pre-release mark of the build (`1.3.0-rc.1` satisfies a minimum of `1.3.0`), while parsing rejects one
├── output.rs         # Generates curl command snippets
├── report.rs         # `--json` output: `Format`, and the JSON for a response, a curl snippet (both with `token`: `cache` or `issued`) and an error (`error.code`, `next`)
├── test_support.rs   # (tests only) local mock HTTP server that records requests, a proxy-free client, and `TempDir` (removed on drop)
└── request/
    ├── mod.rs
    ├── dispatcher.rs      # Orchestrates token retrieval, request building, and sending (takes Settings)
    ├── response.rs        # Response types and `describe`, the loggable form of a response
    ├── error.rs           # Request error types
    ├── allowed_hosts.rs   # Pure check of the profile's `allowed_hosts` against the URL and header names
    ├── redirect.rs        # `RedirectPolicy` and the pure `decide` / `decide_request`; the reqwest policy of the internal client
    ├── follow.rs          # The redirect loop of the API request: method, body and header changes per hop
    └── modifier/          # Composable request pipeline; each modifier owns only its data
        ├── mod.rs
        ├── auth_header.rs     # Authorization header (Bearer or AuthHeaderTemplate)
        ├── body.rs            # Request body
        ├── headers.rs         # Headers resolved by settings.rs
        └── timeout.rs         # Request timeout
```

`docs/recipes.md` holds setups per authorization server, grant and agent workflow; keep its commands and TOML in line with `aurl init --help` and the profile table of the README.

`tests/log_redaction.rs` runs the built binary against a local mock server and fails if a `SECRET-` value reaches the logs or an error message.

**Key design patterns:**
- Tokio async runtime for all I/O
- The clap types (`Opts`, `InitOpts`, `LoginOpts`, ...) are used only by `main.rs`, `options.rs`, `cli.rs` and `settings.rs`. `Settings::resolve` (and the `resolve` of each subcommand's settings) converts them once, applying precedence CLI > profile > built-in default. When adding an option, add it to `Settings` / `InitSettings`, map it in `resolve` (and the table at the top of `settings.rs`), and pass only the needed value to the component that uses it
- Files: profiles are `<config dir>/profiles/<name>.toml` (one file per profile, so an update can not touch another profile); tokens and the auth-server metadata cache are in the state dir. Never hard-code a path: take it from `ConfigPaths`, and use `AURL_CONFIG_DIR` / `AURL_STATE_DIR` (or a temp dir) in tests and manual checks. The old `~/.aurl/` layout is gone and is not read or migrated
- A profile stores `auth_server` (the issuer) instead of endpoints; endpoints come from the cached metadata (fetched on a cache miss, re-validated on every load, no expiry). A connect failure or a 404 from a token endpoint that came from the cache refetches the metadata and retries once (`cli::refreshing_stale_endpoint`, shared by requests and `login`); no retry for `authorization_code` (it would repeat the browser sign-in) or when the endpoint did not change. Timeouts, 401 and other errors never refresh it, and a failed refresh returns the original token endpoint error. Explicit `auth_server_*_endpoint` keys win. `aurl init` re-run on an existing profile changes only the keys you pass (`ProfileStore::update` keeps comments and untouched keys)
- Secrets (`client_secret`, `password`) are `SecretRef`s resolved just before a token request, never at profile load, so a valid cached token needs no secret. Resolved values use `Secret`, whose `Debug` is redacted. A `cmd` reference runs without a shell, with an empty stdin and the `--timeout` limit, and its stdout must be one line; errors name only the program, because arguments and output may be secret (stderr is inherited). A `keychain` reference (`{ keychain = { service, account } }`, both non-empty, `service` without `/`) is parsed on every OS and read through the `Keychain` trait (`keychain.rs`): macOS runs `/usr/bin/security find-generic-password -s .. -a .. -w` with the `cmd` machinery (exit code 44 is "not found"; `security_args` builds the arguments), Windows reads Credential Manager with `keyring` (target `<service>/<account>`, split back at the first `/`; a value with a line break is refused as on macOS; the dependency is `cfg(windows)` only), other systems fail at resolve time. Tests inject a fake store; `doctor` asks `Keychain::presence` (attributes only, never the value). New sources are added as new `SecretRef` variants with the same table syntax (#105)
- Two HTTP clients (`request::Clients`): `internal` sends token requests and discovery and only ever follows redirects within the same origin, so no option may change it; `api` sends the user's request and never follows redirects itself: `request::follow` does, because only that way can headers change between hops. Redirect rules live in `request::redirect`: `decide` compares URLs and stops on `Loop`; `decide_request` allows the same URL with another method, because a 303 back to the URL of a POST is normal. The reqwest policy of the internal client follows a `Loop` up to the limit for the same reason. Credentials are removed once a hop leaves the original origin and are never added back
- `allowed_hosts` limits where the token may go. Only the profile sets it (no CLI option may change or bypass it), and `Dispatcher::send` checks it before it loads or requests a token, so a refused request is neither sent nor printed as a curl command, and no token is requested for it. Anything new that sends the token, or hands it to the user or to a command, must apply the same check or refuse a profile that sets `allowed_hosts`: `aurl exec` does the latter, because aurl can not limit where the command sends the token (#105)
- Request modifiers implement `RequestModifier::apply(self, RequestBuilder)` and hold only their own data (no `Opts`/`OAuth2Config`)
- OAuth2 token caching in `<state dir>/token/<profile>.json` with TTL-based expiration (`TokenCache`; never write to the real config/state directories in tests). A cached token is reused until `EXPIRY_LEEWAY_SECS` before its expiry; a token without `expires_in` is never reused (it is stored only to keep its refresh token). The file also holds a fingerprint of the resolved configuration (`OAuth2Config::fingerprint`: grant, username for the password grant, token endpoint, client_id, scopes); a token is loaded only when the fingerprints match, so editing the profile never reuses another client's token. Files without a fingerprint are ignored
- An expired access token is renewed in `Dispatcher::renew`: with the refresh token if there is one (RFC 6749 §6), otherwise, or when the server rejects it (400/401/403), with the profile's grant. Other refresh failures are errors and keep the refresh token. A 401 from the API expires the cached access token only if it is the one that was sent (`TokenCache::expire`), keeping the refresh token. Refreshing holds `TokenCache::lock` and reads the cache again under it, because a server may revoke the whole token family when a rotated refresh token is used twice. The cache is written only when a token is obtained or expired, never on a cache hit, so a slow command can not put an old refresh token back. `login` saves, and `logout` deletes, under the same lock; `logout` needs only a valid profile name, never a readable profile or the network
- Logs and errors never carry secrets: a type that can hold one has a redacting `Debug` (built from `redact.rs`), a response is logged with `request::response::describe`, and a `reqwest::Error` is stored only as `HttpError`. When you add a log or an error path that touches headers, bodies or URLs, add a case to `tests/log_redaction.rs`. The curl snippet and the authorization URL contain such values by design
- Output: the response body / curl snippet goes to stdout (`main.rs`); all logs go to stderr (`logger.rs`). Exit codes are defined in `cli::exit_code` (0 success, 1 error, 3 sign-in needed: `--non-interactive` or `status`; a person is needed for `authorization_code` and `device_code`, 22 HTTP >= 400). With `--json`, stdout holds one JSON object for the result or the error (`report.rs`). Do not use `unwrap()`/`expect()` outside tests

## Comments

A comment is the last resort. Say what the code does with names and types, why with structure, tests, and this file, and a constraint with a type, a test, a lint, or a CI check.

- Do not write comments that narrate the code, restate a name or a type, or explain a design decision. Rename, split, encode it in a type or a test, or put it in this file or the PR description.
- Keep a comment only for a constraint that comes from outside the code and that we cannot change or check in code: a quirk of a dependency, a platform or a protocol. Name the constraint and where to check it (an RFC section, an issue link).
- Do not leave commented-out code, TODO notes, or comments about the change that introduced the line.
- A comment that says "do not change this" is a missing check. Encode the rule and delete the comment. If that is not possible, keep the comment and say so in the PR.
- Exceptions this file requires: the option-mapping table at the top of `settings.rs`, and the reason for each `kani::assume` / `any_where` (see Formal verification).
- Run `pstack:no-comments` before opening a PR.

## Runtime Configuration

Each profile is one TOML file, `~/.config/aurl/profiles/<name>.toml` (`$XDG_CONFIG_HOME/aurl/profiles/` or `AURL_CONFIG_DIR/profiles/` when set). Create it with `aurl init --auth-server <URL> --client-id <ID> -p <name>`, or write it by hand:

```toml
default_content_type = "application/json"
grant_type = "authorization_code"
auth_server = "https://example.auth0.com"     # endpoints are taken from its metadata
client_id = "YOUR_CLIENT_ID"
client_secret = { env = "AUTH0_CLIENT_SECRET" }   # or a plain string; a table is a reference (`env` or `cmd`)
scopes = "openid profile"
redirect = "http://localhost:8080/callback"
# Optional: explicit endpoints win over the metadata (use them for servers without discovery)
# auth_server_token_endpoint = "https://example.auth0.com/oauth/token"
# auth_server_auth_endpoint = "https://example.auth0.com/authorize"
# Optional: redirects of the API request (default: same origin, at most 5)
# redirect_policy = "allow-list"
# redirect_allow = ["*.example.com"]
# max_redirects = 5
# Optional but recommended: the only hosts the access token may be sent to
# allowed_hosts = ["api.example.com"]
# Optional: custom auth header instead of default "Authorization: Bearer <token>"
# default_auth_header_template = "x-custom-auth=$token"
```

Supported `grant_type` values: `authorization_code` (or `auth`), `device_code` (or `device`), `password`, `client_credentials` (or `client`). `device_code` needs `auth_server_device_endpoint` (or `device_authorization_endpoint` in the metadata).

## CI/CD

GitHub Actions runs on every push (`.github/workflows/test.yml`):
1. `cargo fmt --check` — format check (fails on unformatted code)
2. `cargo clippy --target <target> -- -D warnings` — lint with warnings as errors
3. `cargo build --target <target>` and `cargo test --verbose --target <target>` — build and run all tests
4. `kani` job (ubuntu) — `cargo kani` proves the harnesses in `src/**/verification`

Targets of the `build` jobs: `x86_64-apple-darwin`, `aarch64-apple-darwin` (both on macOS arm64) and `x86_64-pc-windows-gnu`. The Windows target is cross-compiled on ubuntu like the release: its tests are compiled but not run, and the same job runs clippy and the tests on the Linux host (the only Linux coverage). The cross toolchain setup must stay the same as in `release.yml`.

Branching: `main` is the only integration branch (the default branch). Always open PRs against `main` and check a PR's base branch before merging or labeling it. `dev` is no longer used.

CodeQL (`.github/workflows/codeql.yml`) analyzes `actions` and `rust` on pushes to `main`, weekly, and on manual dispatch. It does not run on pull requests, so check the code scanning alerts after merging.

`main` requires the `build` jobs, `msrv` and `kani` to pass, and no approval (`.github/rulesets/main.json`). No workflow reviews or approves pull requests. To merge a pull request when those checks pass, enable auto-merge on it (`gh pr merge --auto --merge <PR>`); without that it stays open. `test.yml` runs on `push`, so a pull request from a fork gets no checks. When you respond to a review comment, reply with what you fixed (with the commit SHA) or why you are declining before resolving the thread.

Release workflow (`.github/workflows/release.yml`) triggers on `v*` tag pushes, builds release binaries for `x86_64-apple-darwin`, `aarch64-apple-darwin`, `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-gnu`, and publishes a (non-draft) GitHub release with generated release notes.

## Rust Version

The toolchain is pinned in `rust-toolchain.toml` (currently `1.100.1`, with `rustfmt` and `clippy`); rustup installs it automatically (`rustup toolchain install` if missing). The crate uses edition 2024 and declares `rust-version = "1.89"` in `Cargo.toml` — the oldest Rust the code (`File::lock`) and the dependencies build with, verified by the `msrv` CI job (`cargo +<rust-version> check --locked`).

Dependabot (`.github/dependabot.yml`) opens weekly PRs for Cargo dependencies, GitHub Actions and the Rust toolchain. `dependabot-automerge.yml` enables auto-merge for patch and minor updates; enable it or merge by hand for the rest (major updates, or an update without a semver type). It merges with `GITHUB_TOKEN`, so such a merge starts no `push` workflows on `main` (CodeQL still runs weekly), and GitHub may refuse it for updates that change `.github/workflows/`. If a dependency update needs a newer Rust, `msrv` fails — raise `rust-version`. If a new Rust release adds lints, fix them in that PR.

## Claude Code Harness

Project settings live in `.claude/settings.json`:

- **Permissions**: `cargo build/check/test/fmt/clippy` and read-only `git status/diff/log` are pre-approved. Reading or editing `~/.config/aurl/` and `~/.local/state/aurl/` is denied because they hold client secrets and cached access tokens — never read, print, or commit their contents. The old `~/.aurl/` stays denied too: existing machines still have plain-text secrets and tokens there, which aurl no longer reads.
- **PostToolUse hook** (`.claude/hooks/fmt-rs.sh`): runs `cargo fmt` after any `.rs` file is edited.
- **Stop hook** (`.claude/hooks/check-on-stop.sh`): when uncommitted Rust/Cargo changes exist, runs `cargo fmt --check` and `cargo clippy -- -D warnings` before finishing, and sends failures back to be fixed. Tests are not run by the hook; run `cargo test --verbose` yourself before committing.
- **Plugins**: pstack is enabled via `extraKnownMarketplaces` / `enabledPlugins` (see [pstack](#pstack-project-plugin)).
- **Project skills** (`.claude/skills/`):
  - `refactor-planner`: design review and staged refactoring (fix confirmed bugs with tests first, then structural changes; one step per PR; verify each step end-to-end with the built binary against a local mock server)

## pstack (project plugin)

[pstack](https://github.com/michael-denyer/pstack-claude) (Claude Code port of Lauren Tan's pstack, MIT, third party) is enabled for this project in `.claude/settings.json`, pinned to commit `b15f9d8` (v0.9.159) with auto-update off. Model routing for its subagents comes from the project sheet:

@.claude/pstack-models.md

**Setup (once per clone, Claude Code 2.1.324+ for the SHA pin):** accept the workspace trust dialog, then `claude plugin install pstack@pstack-claude --scope project` if it is not installed automatically. Commands are `/pstack:<name>`.

**Precedence:** this file and the project skills (`.claude/skills/`) win over pstack skills and its SessionStart routing note. pstack decides *how* to work on a change; the project rules decide what a change must satisfy (tests, verification, PR language).

| Situation | Use | Project rule that still applies |
|---|---|---|
| Design review / refactoring request | `refactor-planner` (project skill) first; inside each step `pstack:architect`, `pstack:blast-radius` | bug fixes before structural changes, one step per PR, end-to-end check with the rebuilt binary against a mock server |
| Bug with known reproduction | `pstack:tdd` | the failing test must fail before the fix (verify it) |
| Multi-file feature / unknown cause | `pstack:poteto-mode` | options go through `Settings::resolve`; no `unwrap()`/`expect()` outside tests |
| Before opening a PR | `pstack:deslop`, `pstack:no-comments`, `pstack:thermos` | `cargo fmt --check && cargo clippy -- -D warnings && cargo test --verbose` (+ `cargo kani` if a harness area changed) |
| PR text, commit messages | `pstack:technical-writing`, `pstack:unslop` | titles, descriptions and comments on GitHub in Japanese |
| Review threads on a PR | `pstack:get-pr-comments` | reply with the fix or the reason before resolving a thread |
| Red CI / merge conflict on your own branch | `pstack:fix-ci`, `pstack:fix-merge-conflicts` | no force push, never skip or weaken a test or check |
| New risky invariant | `pstack:create-formal-verification-skill` | use the existing Kani / proptest setup above (harnesses in `#[cfg(kani)] mod verification`); do not add another verification tool without asking |
| Capturing a lesson (`pstack:reflect`, `pstack:correct`, `pstack:automate-me`) | edit project skills in their existing 10-section format and add to the 蓄積ノウハウ section | a recurring mistake is better fixed in a hook, lint or CI check than in prose |

pstack working files (`todo.md`, `decisions.tsv`, `.audit/`) are git-ignored; never commit them.

**Updating the pin:** read the upstream diff between the pinned commit and the new one (skills, `hooks/`, `agents/`), then change `ref` in `.claude/settings.json` and the commit/version above in one PR. Dependabot does not track it.

## GitHub Communication Language

When creating Pull Requests or filing Issues on GitHub, always write the title, description, and all comments in **Japanese**.
