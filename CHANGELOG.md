# Change Log

All notable changes to this project will be documented in this file.
The format is based on [Keep a Changelog](http://keepachangelog.com/) and this project adheres to [Semantic Versioning](http://semver.org/).

## [Unreleased]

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
