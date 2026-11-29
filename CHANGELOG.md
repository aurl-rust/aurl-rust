# Change Log

All notable changes to this project will be documented in this file.
The format is based on [Keep a Changelog](http://keepachangelog.com/) and this project adheres to [Semantic Versioning](http://semver.org/).

## [Unreleased]

- Add `min_aurl_version = "X.Y.Z"` to the profile. An older aurl refuses to use the profile instead of ignoring keys it does not know. Only versions that include this key honor it: 1.0.1 and earlier ignore it
- `min_aurl_version` is checked before the other keys of the profile, so a key or a secret source that this aurl can not read no longer hides the `requires aurl ...` message (#165). `aurl init` refuses a profile that needs a newer aurl, without changing it or contacting the server. `profile show` and `profile doctor` report the version even when the other keys can not be read. With `--json` the error code is `aurl_too_old`, with `error.next`
- Add `keychain` as a secret source: `client_secret = { keychain = { service = "aurl", account = "idp" } }`. On macOS aurl reads the item with `/usr/bin/security`, on Windows from Credential Manager. `aurl profile doctor` checks that the item exists without reading it. `service` must not contain `/` (so the Windows target name `<service>/<account>` is unambiguous), and a Windows value with a line break is refused, as on macOS

## [1.0.1] - 2026-11-29

- Add `aurl --version` (and `-V`), which prints `aurl <version>`

## [1.0.0] - 2026-11-29

### Breaking changes and how to move

- **The command is `aurl`.** It was `aurl-rust`. Update your scripts and aliases. If you installed with `cargo install`, run `cargo uninstall aurl-rust` first, otherwise the old command stays. The crate, the repository and the release archive names are unchanged
- **Profiles moved and changed format.** `~/.aurl/profiles` (INI) is no longer read and nothing is migrated. A profile is now one TOML file, `~/.config/aurl/profiles/<name>.toml` (`$XDG_CONFIG_HOME`, or `AURL_CONFIG_DIR`). Create it again with `aurl init`, or write it by hand (see the README). Delete `~/.aurl/` when you no longer need it: it holds your old client secrets and tokens in plain text
- **Tokens and the metadata cache moved** to `~/.local/state/aurl/` (`$XDG_STATE_HOME`, or `AURL_STATE_DIR`). `~/.aurl/token/` is not read, so sign in again. A token file now carries a fingerprint of the profile (grant, user name, token endpoint, client id, scopes), and a file without one is ignored: editing a profile never reuses another client's token
- A profile can name the server with `auth_server` (the OIDC `issuer`) instead of the endpoints; the endpoints come from the server's metadata. Explicit `auth_server_token_endpoint` / `auth_server_auth_endpoint` still win
- `login`, `logout`, `status`, `init`, `profile` and `skill` as the first argument are commands, not URLs

### Added

- `aurl init --auth-server <URL>` creates or updates a profile from the server's metadata (RFC 8414, OpenID Connect discovery). Re-running it changes only the options you pass and keeps comments. If the cached endpoint stops working, aurl fetches the metadata again and retries once
- `aurl init --preset auth0|entra|okta|keycloak|google` builds the server URL for a service (`--domain`, `--tenant`, `--realm`)
- `aurl init --register` registers a client at the server (RFC 7591) and writes the issued `client_id`
- `device_code` grant (RFC 8628) for machines that can not open a browser
- Token requests ask for JSON (`Accept: application/json`), and an error returned with status 200 is reported as an authorization failure (GitHub-style servers)
- `aurl profile list`, `show`, `validate` and `doctor`; `show` never prints a secret and `doctor` runs every check and exits with status 1 if one fails
- `aurl skill install --agent claude,cursor`, `print` and `path`, and a Claude Code plugin (`/plugin marketplace add aurl-rust/aurl-rust`): a skill that tells AI agents how to use aurl and what they must never read
- `client_secret` and `password` can be references: `{ env = "NAME" }`, or the output of a command, `{ cmd = ["program", "argument"] }`
- `aurl exec <profile> -- <command>` runs a command with the access token in `AURL_ACCESS_TOKEN` (or `--env NAME`) and exits with its status; it refuses a profile that sets `allowed_hosts`
- `--redact` hides the token, credential-like headers, query values and the body in the curl command of `--output curl`
- `--json` (one JSON object on stdout for the result or the error, with `error.code` and `error.next`) and `--non-interactive` (never open a browser; exit with status 3 when a person must sign in)

### Changed and fixed

- Add `aurl login`, `aurl logout` and `aurl status`; `status` exits with 3 when a person must sign in, and the `auth_required` error points to `aurl login`
- **Breaking:** `login`, `logout` and `status` as the first argument are commands, not URLs
- Use the refresh token to renew an expired or rejected access token, so `authorization_code` does not open the browser again while the refresh token is accepted
- A cached token is no longer rewritten when it is used
- `rust-version` is now 1.89 (file locking in the standard library)
- `client_secret` and `password` can be read from the output of a command: `{ cmd = ["program", "argument"] }`, run without a shell only when a token is requested
- CI compiles each release target of its matrix (it checked only the host of each runner before)
- Warn on stderr when a profile or a token file is accessible to other users (not on Windows)
- Add the profile key `allowed_hosts`: the access token is sent only to the listed hosts, over https (http only for localhost) and without a custom `Host` header
- Add `--follow-redirects`, `--redirect-allow` and `--max-redirects` (profile keys `redirect_policy`, `redirect_allow`, `max_redirects`) to follow redirects to other origins. The auth header and credential-like `-H` headers are never sent to another origin
- Redirects of the API request: a loop now stops at the first repeated request, aurl no longer adds a `Referer` header, and a 401 refreshes the token only if the token was sent to the server that answered
- **Breaking:** rename the command from `aurl-rust` to `aurl` (the crate, the repository and the release archive names are unchanged)
- Stop installing the unused `version` binary with `cargo install`
- Remove the Claude review, review reply and auto-merge workflows; `main` requires the CI jobs to pass, and auto-merge is enabled per pull request (automatically for Dependabot patch and minor updates)
- Run CodeQL on pushes to `main` and weekly instead of on every pull request
- Enable the pstack Claude Code plugin for the project (pinned commit, no auto-update); CLAUDE.md defines how it fits the existing skills
- Add property tests (proptest) for callback parsing, the same-origin redirect policy, PKCE challenges and header precedence
- Add formal verification with Kani for token expiry and the 401 retry loop (`cargo kani`, CI job `kani`)
- Fix an overflow when the token endpoint returns a huge `expires_in` (debug builds panicked; release builds treated the token as already expired and fetched a new one every time)
- Correct `rust-version` to 1.88 (the oldest Rust the dependencies build with) and check it in CI (`msrv` job)
- Dependabot also updates the Rust toolchain (`rust-toolchain.toml`)
- Update reqwest 0.11 → 0.13, rand 0.8 → 0.10, sha2 0.10 → 0.11 (and tokio, serde, hyper, etc. through the lockfile)
- TLS now uses rustls with the OS certificate store (rustls-platform-verifier) instead of native-tls/OpenSSL; OpenSSL is no longer required
- Error messages include the underlying cause (e.g. `invalid peer certificate: UnknownIssuer`)
- Update clap 3 → 4 (options and defaults are unchanged; help and error messages use the clap 4 format)
- Update dirs 4 → 7, webbrowser 0.8 → 1, tini 1.0 → 1.3, and base64 0.13 → 0.23 (drop base64-url; PKCE uses the URL-safe no-padding engine)
- Update the Rust toolchain from 1.60.0 to 1.100.1 and the edition from 2021 to 2024
- Update dependencies within their current version ranges (`cargo update`), which is required to build on the new toolchain
- Remove the unused `async-trait` dependency
- Fix the release workflow to add cross-compilation targets to the pinned toolchain and install MinGW for the Windows build
- Write the response body to stdout and all logs/errors to stderr
- Exit with status 22 when the HTTP status is 400 or above (1 for other errors)
- `--output curl` now includes the request body (`--data-raw`) and quotes values for the shell
- Remove remaining `unwrap()` calls outside tests (HTTP client creation, home directory lookup, logger setup, curl output)
- Verify the `state` parameter in the authorization code callback (CSRF protection)
- Report authorization errors (`error` / `error_description`) returned to the callback
- Callback server answers 404 to unrelated paths (e.g. favicon) and keeps waiting; it no longer echoes the code to the browser
- Validate required profile fields per grant type when the profile is loaded; other profiles in the file are not affected
- Treat non-2xx token endpoint responses as errors
- Do not print access tokens in debug logs
- Print the authorization URL and continue when the browser can not be opened
- Validate options (headers, auth header template) before requesting an access token
- Fix `-H` consuming the following URL argument
- Fix `--auth-header-template` being ignored (it now overrides `default_auth_header_template`)
- Fix 401 responses never triggering a token refresh and retry
- Exit with status 1 instead of aborting on errors
- Treat header names case-insensitively, trim values, and report malformed `-H` values as errors
- Fix authserver HTTP Response

## [0.1.3]

### Changed

- Add LocalServer for getting Authorization Code automaticaly
- Remove redandunt Test Code
- toolchains to 1.60.0

## [0.1.2]

### Changed

- update toolchain and depencency crates
    - rust editons to 2021
    - toolchains to 1.59.0
- Delete verbose log / fix log levels of some messages.

## [0.1.1]

### Added

Add some options (see README for details)

- `--data` option for sending request (raw) body
- `---timeout` option for setting request timeout
- `--output` option for showing curl snipets of the request
- `--auth_header_template` option for modify header name of access token
