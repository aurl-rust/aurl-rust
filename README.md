<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/logo/horizontal-dark.svg">
    <img src="docs/logo/horizontal.svg" alt="aurl" width="280">
  </picture>
</p>

aurl-rust
====

**aurl — token-aware HTTP CLI for scripts and AI agents.**

## Concept

`aurl` is an HTTP command for APIs protected by OAuth2. It signs in, keeps and renews the token, and sends your request with it, so an AI agent or a script can call the API without handling the token itself or waiting for a browser.

## Relationship to the original

aurl-rust is yet another implementation of [aurl](https://github.com/classmethod/aurl) by Classmethod, written in Rust. The idea comes from the original: an HTTP client that takes care of the OAuth2 sign-in for you. Thanks to its authors.

## What aurl does

aurl signs in with the grant of a profile (Authorization Code with PKCE, Device Code, Client Credentials, Password), caches and refreshes the access token, and sends your request with it. Where `curl` needs a token you fetched by hand, aurl does that for you, and it is built to be run by something that is not a person:

|you need|aurl gives you|
|--------|--------------|
|an agent or a script that must never wait for a browser|`--non-interactive`: it never opens a browser or waits, and exits with status `3` when a person must sign in. `22` means HTTP 400 or above, as in `curl --fail`|
|one sign-in for many runs|a token cache with refresh tokens; parallel runs wait for each other, so a rotated refresh token is not used twice|
|secrets that stay out of files, logs and chat|`client_secret = { env = ... }` or `{ cmd = [...] }` (a password manager), read only when a token is requested; logs and errors hide credentials; `--output curl --redact` for a command you can share|
|a token that goes only where you say|`allowed_hosts` in the profile; credentials are dropped when a redirect leaves the origin|
|a tool that reads the token from the environment|`aurl exec`, with the limits described [below](#run-a-command-with-the-token-aurl-exec)|
|an agent that knows all this|an agent skill (`SKILL.md`) for Claude Code and Cursor: what to run, what never to read, and what to do for each exit status|
|a profile without writing TOML|`aurl init` reads the server's metadata, and has presets for Auth0, Entra ID, Okta, Keycloak and Google|

More setups (an agent workflow, device code, password managers, servers without metadata, exit statuses in a script) are in [docs/recipes.md](docs/recipes.md).

## Install

Get the binary from [Releases](https://github.com/cm-kazup0n/aurl-rust/releases).

or 

```
$ cargo install --git https://github.com/cm-kazup0n/aurl-rust.git --locked
```

installing with `--locked` is recommended.

or with [mise](https://mise.jdx.dev/) (v1.0.0 and later; macOS x86_64 and arm64, Linux x86_64, Windows x86_64):

```
$ mise use -g github:aurl-rust/aurl-rust
$ mise use -g github:aurl-rust/aurl-rust@1.0.1    # a version
```

mise downloads the release archive for your OS (`aurl-rust-<target>.zip`, which holds only the `aurl` command). The releases before 1.0.0 have other file names, a macOS build only and the command `aurl-rust`, so a version older than 1.0.0 does not work.

mise hides a release that is younger than its `minimum_release_age` setting. Until a release is old enough, `mise use -g github:aurl-rust/aurl-rust` picks the newest release it can see, which is 0.1.3 and fails with `No matching asset found`. Give the version (`@1.0.1`) to install right after a release.

To write the agent skill when mise installs aurl, add `postinstall` to `mise.toml` (see [Agent skill](#agent-skill)):

```toml
[tools."github:aurl-rust/aurl-rust"]
version = "1.0.1"
postinstall = '"$MISE_TOOL_INSTALL_PATH/aurl" skill install --agent claude'
```

The command is `aurl`.

> **Breaking change.** Up to 0.1.3 the command was `aurl-rust`: update your scripts and aliases. If you installed it with `cargo install`, run `cargo uninstall aurl-rust` before installing again, otherwise the old command stays. The releases up to 0.1.3 contain the old name. The Go [aurl](https://github.com/classmethod/aurl) also installs an `aurl` command; if you have both, the one that comes first in `PATH` runs.

## Quick start

Create a profile, sign in as a person, install the agent skill, then let the agent call the API.

```
$ aurl init --auth-server https://idp.example.com/realms/foo --client-id my-client -p dev
$ aurl login dev                                                  # a person: opens the browser once
$ aurl skill install --agent claude,cursor                        # tells the agent how to use aurl
$ aurl -p dev --non-interactive --json https://api.example.com/me # the agent (or a script), as often as it likes
```

- For an API that can be reached without a person (a service account), use `--grant client_credentials` and `--client-secret-env NAME`. There is nothing to sign in to, so skip `aurl login`.
- For a machine with no browser, use `--grant device_code`.
- If the last command exits with `3`, a person must run `aurl login dev` again.
- Add `allowed_hosts = ["api.example.com"]` to the profile so the token can go to that host only ([Allowed hosts](#allowed-hosts)).
- Check the profile with `aurl profile doctor dev`.

## Agent skill

A skill (`SKILL.md`) tells AI agents how to call OAuth2-protected APIs with aurl, and what they must never read or print (the profile directory and the token cache). It also says what to do for each exit status (`3`: ask the person to run `aurl login`; `1` and `22`: read the error, do not retry in a loop) and to use `aurl` rather than `aurl exec`.

Claude Code, as a plugin:

```
/plugin marketplace add aurl-rust/aurl-rust
/plugin install aurl@aurl
```

Claude Code and Cursor, from the binary (needed after `cargo install`; with mise, `postinstall` can do it, see [Install](#install)):

```
$ aurl skill install --agent claude,cursor            # your home directory: ~/.claude/skills/aurl/ and ~/.cursor/skills/aurl/
$ aurl skill install --agent claude --scope project   # the current directory: ./.claude/skills/aurl/
$ aurl skill path --agent cursor                      # where it would write
$ aurl skill print                                    # the skill on stdout, to copy by hand
```

`install` writes nothing unless you give `--agent`. Run it again after you update aurl: a file that an older aurl wrote is replaced, a file that is already current is left alone, and any other file (your own, or an edited copy) is kept and reported unless you pass `--force`. Plugin users get updates with the plugin. `AURL_AGENT_HOME` replaces the home directory.

## Usage

```
Usage: aurl [OPTIONS] <URL>

Arguments:
  <URL>  Request URL

Options:
  -p, --profile <PROFILE>
          Profile name (a file in the profiles directory, ~/.config/aurl/profiles/<name>.toml by default) [default: default]
  -X, --request <REQUEST>
          HTTP method [default: GET]
  -H, --header <HEADER>
          Request header "NAME: VALUE". Can be specified multiple times
  -v, --verbose
          Print debug logs (to stderr)
      --auth-header-template <AUTH_HEADER_TEMPLATE>
          Custom auth header "NAME=VALUE" with a $token placeholder (overrides default_auth_header_template in the profile)
      --output <OUTPUT>
          Output mode (case insensitive). curl: print a curl command instead of sending. none: send the request and print the response body [default: none]
      --timeout <TIMEOUT>
          Timeout in seconds for the token request, the API request and each secret command [default: 30]
  -d, --data <DATA>
          Request body
      --callback-port <CALLBACK_PORT>
          Override the port of the redirect URL for authorization_code grant (used for both redirect_uri and the local callback server)
      --non-interactive
          Never open a browser or wait for a sign-in. Exit with code 3 when a token needs one
      --redact
          With --output curl: hide the token, credential-like headers, query values and the body in the command
      --json
          Print the result (and any error) as one JSON object on stdout
      --follow-redirects <POLICY>
          Which redirects of the API request to follow [default: same-origin]. Credentials are never sent to another origin [possible values: same-origin, same-host, allow-list, any, none]
      --redirect-allow <HOST>
          Also follow redirects to this host (*.example.com for its subdomains). Can be specified multiple times; selects allow-list
      --max-redirects <N>
          Maximum number of redirects to follow [default: 5]
  -h, --help
          Print help
  -V, --version
          Print version

To create a profile from an authorization server's metadata, run `aurl init --help`. To sign in, sign out or check a token, run `aurl login --help`, `aurl logout --help` or `aurl status --help`.
```

- The response body (or the curl command with `--output curl`) is written to stdout. Logs and errors are written to stderr.
- HTTPS certificates are verified with the OS certificate store (rustls). To trust an additional CA, add it to the OS store (on Linux, `SSL_CERT_FILE` also works).
- Exit status: `0` success, `1` error (profile, option, authorization, network), `3` a person must sign in (with `--non-interactive`, and from `aurl status`), `22` HTTP status 400 or above (same as `curl --fail`). A command line that can not be parsed exits with `2`.

### Sign in, sign out and status

A request signs in by itself when it has no usable token. These commands do it separately, for example so that a person signs in once and an agent or a script only uses the cached token.

```
$ aurl login dev                                   # a person, once
$ aurl -p dev --non-interactive https://api.example.com/me   # an agent, as often as it likes
$ aurl status dev
profile: dev
grant: authorization_code
token: valid (expires in 3512 seconds)
refresh token: yes
sign-in needed: no
$ aurl logout dev
```

The profile is given as an argument or with `-p`, and is `default` when you give neither.

|command|what it does|
|-------|------------|
|`aurl login`|Gets a new token with the grant of the profile, also when the cached one is still valid, and caches it. With `authorization_code` it opens the browser. A failed login keeps the cached token. `--callback-port` and `--timeout` work as for a request|
|`aurl logout`|Removes the cached access token and refresh token of the profile. It works without a network and with a broken profile. **It does not revoke the tokens** at the authorization server, and does not sign you out in the browser|
|`aurl status`|Shows the cached token without requesting a token or reading secrets. It fetches the metadata of the authorization server only when it is not cached. Exit status `3` when a person must sign in: `authorization_code` with no valid access token and no refresh token|

`status` does not ask the server. A refresh token that the server no longer accepts still shows `sign-in needed: no`, and the request then exits with status `3`.

With `--json`, `login` and `status` print `{"profile", "grant", "state", "refresh_token", "sign_in_needed"}`, where `state` is `valid`, `expired` or `none`, plus `expires_in` (seconds) when it is `valid`. `logout` prints `{"profile", "removed"}`. No command prints a token.

### Run a command with the token: `aurl exec`

```
$ aurl exec dev -- sh -c 'curl -s -H "Authorization: Bearer $AURL_ACCESS_TOKEN" https://api.example.com/me'
$ aurl exec dev --env GITHUB_TOKEN -- gh api /user
```

`aurl exec` gets a token like a request does (cached, refreshed, or issued), starts the command with it in `AURL_ACCESS_TOKEN` (or `--env NAME`), and exits with the status of the command. It prints nothing itself. Use it for a tool that reads a token from the environment. With `--non-interactive` it exits with status `3` when a person must sign in, as a request does.

aurl can not limit where a command it starts sends the token, so **`aurl exec` refuses a profile that sets `allowed_hosts`**. Send the request with aurl itself in that case. The token is in the environment of the command (and of the processes it starts) while it runs.

### Redirects

By default aurl follows up to 5 redirects of your request within the same origin (scheme, host and port). Choose another policy with `--follow-redirects`, or with `redirect_policy` in the profile.

|policy|follows|
|------|-------|
|`same-origin` (default)|the origin of the URL you gave|
|`same-host`|the same host (any port) and its subdomains. `api.example.com` allows `eu.api.example.com`, but not `example.com` or `www.example.com`|
|`allow-list`|the same origin, and the hosts in `--redirect-allow` / `redirect_allow` (`example.com` is that host only, `*.example.com` is its subdomains only)|
|`any`|every host|
|`none`|nothing. You get the 3xx response, as with `curl`|

```
$ aurl --redirect-allow files.example.com https://api.example.com/download
$ aurl --follow-redirects none https://api.example.com/old-path
```

- **Credentials are never sent to another origin**, with any policy. Once a redirect leaves the origin of the URL you gave, aurl drops its auth header (`Authorization: Bearer` or your auth header template), the `-H` headers whose name suggests a credential (see the next section) and `Host`, and does not add them again even if a later redirect comes back. Other `-H` headers and, with 307 and 308, the body are forwarded, so do not put a secret in them when you allow other origins. To send the token to another host, run aurl again with that URL.
- A redirect from `https` to `http` is never followed.
- 303 changes the request to `GET` without a body (`HEAD` stays `HEAD`). 301 and 302 do the same for `POST`. Otherwise the method and the body are kept.
- aurl stops when it would send the same method to the same URL again (a loop), or after `--max-redirects` redirects.
- When aurl does not follow a redirect, it prints the reason to stderr and returns the 3xx response. The exit status is `0`.
- A 401 after a redirect gets a new token and repeats the request once, only if the token was sent to the server that answered 401.
- aurl does not add a `Referer` header, and keeps no cookies between redirects.
- `--timeout` covers the request and its redirects together.
- These settings apply to your request only. Token requests and metadata discovery always stay within their own origin. `--output curl` prints the command without following anything.

`--redirect-allow` replaces `redirect_allow` of the profile, and can be combined only with `--follow-redirects allow-list`.

### Allowed hosts

By default aurl sends the access token to whatever URL you give it. To limit where the token of a profile may go, list the hosts in `allowed_hosts`:

```toml
allowed_hosts = ["api.example.com", "*.internal.example.com"]
```

```
$ aurl -p dev https://other.example.net/
Refused to send the token. other.example.net is not in `allowed_hosts` of the profile
```

- `example.com` is that host only, `*.example.com` is its subdomains only. Every port and path of a listed host is allowed.
- The URL must be `https` (`http` is accepted only for `localhost`, `127.0.0.1` and `[::1]`).
- A `Host` header can not be set, with `-H` or with an auth header template.
- A refused request is not sent: no token is requested for it, and `--output curl` prints no command. aurl may still fetch the metadata of your authorization server first. The exit status is `1`, and the error code of `--json` is `host_not_allowed`.
- Only the profile sets this list. No command line option changes it. An empty list is an error.
- It does not apply to token requests or metadata discovery, which go to your authorization server. Redirects follow [their own rules](#redirects), and never carry the token to another origin.
- It protects against a wrong or injected URL. It does not protect against someone who can edit the profile or read the token cache. Check the spelling of the key: an unknown key is ignored with a warning, so a misspelled one limits nothing.

### Secrets in logs and errors

The logs of `-v`, and the error messages about options and HTTP requests, hide these as `<redacted>`:

- the values of `-H` in the list of options, and of headers whose name suggests a credential (`Authorization`, `Cookie`, `Set-Cookie`, or a name containing `auth`, `token`, `secret`, `key`, `password` or `credential`) in the response
- the value part of `--auth-header-template`
- the user info, the query values and the fragment of URLs (also in the `Location` response header)

The body given with `-d` is shown only as its size. Header names, URL paths and query keys stay visible, and so do the values of other response headers, so read a log before you share it.

These outputs contain secrets by design:

- `--output curl` prints the token, the headers and the body, so that the command can be run as is.
- `--json` prints the response headers (`Set-Cookie` included) as received, because they are part of the result.
- With `authorization_code`, aurl prints the authorization URL even without `-v`, so that you can open it yourself when no browser starts. Its `state` and `code_challenge` are not enough to get a token: that needs the `code_verifier`, which is never printed.

## Files

aurl keeps its files in two places. Both follow the XDG Base Directory convention.

|what|default location|override|
|----|----------------|--------|
|profiles (you edit them)|`~/.config/aurl/profiles/<name>.toml`|`$XDG_CONFIG_HOME/aurl/...`, or `AURL_CONFIG_DIR` (used as is)|
|access tokens, cached metadata (aurl writes them, safe to delete)|`~/.local/state/aurl/token/<profile>.json`, `~/.local/state/aurl/auth_servers/`|`$XDG_STATE_HOME/aurl/...`, or `AURL_STATE_DIR` (used as is)|

On Windows the defaults are under `%APPDATA%` and `%LOCALAPPDATA%`. Files aurl writes are readable only by you (`0600`).

Outside Windows, when a profile or a token file that aurl reads gives any permission to your group or to other users, aurl warns on stderr with the command to fix it, and goes on. A profile you write by hand is usually `0644`, so run this once:

```
$ chmod 600 ~/.config/aurl/profiles/dev.toml
```

> **Breaking change.** The old `~/.aurl/profiles` (INI) and `~/.aurl/token/` are no longer read, and nothing is migrated. Create the profiles again with `aurl init`, or write them in the new format below. Once you no longer need them, delete `~/.aurl/`: it still holds your old client secrets and access tokens in plain text.

## Create a profile: `aurl init`

```
$ aurl init --auth-server https://idp.example.com/realms/foo --client-id my-client -p dev
$ aurl -p dev https://api.example.com/me
```

`aurl init` fetches the authorization server's metadata ([RFC 8414](https://datatracker.ietf.org/doc/html/rfc8414) `/.well-known/oauth-authorization-server`, then OpenID Connect `/.well-known/openid-configuration`), checks it, and writes the profile. Give the server's URL (the OIDC `issuer`), not the `/.well-known/...` URL.

- The metadata's `issuer` must match the URL you gave. The URL must be `https` (`http` is accepted only for `localhost`).
- The profile stores `auth_server`, not the endpoints. aurl reads the endpoints from the cached metadata, and fetches them when the cache is missing or no longer valid. The cache has no expiry. If the token endpoint taken from the cache refuses the connection (refused, DNS or TLS failure) or answers 404, aurl fetches the metadata once more and retries once with the new endpoint. A timeout, a 401 and other errors do not refresh the cache, and neither does an explicit `auth_server_token_endpoint`. If the metadata can not be fetched, you get the original token endpoint error. With `authorization_code` aurl updates the cache but does not retry, because that would open the browser again: run the command again. A moved authorization endpoint is not detected; Run `aurl init` again to refresh the cache yourself.
- Without `--grant`, aurl picks `authorization_code` when the server supports it with PKCE (S256), and otherwise tells you what the server supports.
- Running `aurl init` for a profile that already exists changes only the options you pass. Other keys and comments stay as they are.
- The client secret is never taken as a command-line argument. Use `--client-secret-env NAME` (the profile then refers to the variable) or `--client-secret-stdin` (the profile stores it in plain text).
- Warnings (for example, a server that does not list `client_secret_basic`, or endpoints on another origin) go to stderr. The summary of the profile, without secrets, goes to stdout.
- `--client-id` is required for a new profile, unless you pass `--register`.

### Presets

`--preset` builds the server URL for a service, so you do not have to look it up. Use it instead of `--auth-server`.

|`--preset`|options|server|
|----------|-------|------|
|`auth0`, `okta`|`--domain <host>`|`https://<host>`|
|`keycloak`|`--domain <host>`, `--realm <name>`|`https://<host>/realms/<name>`|
|`entra`|`--tenant <id, domain or common>`|`https://login.microsoftonline.com/<tenant>/v2.0`|
|`google`|none|`https://accounts.google.com`|

```
$ aurl init --preset keycloak --domain kc.example.com --realm foo --client-id my-client -p dev
```

### Register a client

`--register` registers a new client at the server's `registration_endpoint` ([RFC 7591](https://datatracker.ietf.org/doc/html/rfc7591)) and writes the issued `client_id` (and `client_secret`, in plain text, with a warning) to the profile. It does not take `--client-id` or `--client-secret-*`, and it refuses a profile that already has a `client_id`. A public client is registered for `authorization_code` and `device_code`, a confidential one for `client_credentials` and `password`.

```
$ aurl init --auth-server https://idp.example.com --register -p dev
```

### No browser: `device_code`

For an SSH session, a container or an agent, use the device authorization grant ([RFC 8628](https://datatracker.ietf.org/doc/html/rfc8628)). aurl prints a URL and a code on stderr, then waits until you approve the sign-in on any device.

```
$ aurl init --auth-server https://idp.example.com --grant device_code --client-id my-client -p dev
$ aurl login dev
Open https://idp.example.com/activate and enter the code WXYZ-9999
```

The device authorization endpoint is taken from the metadata (`device_authorization_endpoint`), or from `auth_server_device_endpoint`. Like `authorization_code`, it needs a person: `--non-interactive` exits with status `3` and `aurl status` shows `sign-in needed`.

### Check a profile: `aurl profile`

```
$ aurl profile list              # names
$ aurl profile show dev          # the settings; secrets are hidden
$ aurl profile validate dev      # complete? endpoints known?
$ aurl profile doctor dev        # every check, and what is wrong
```

`doctor` checks the profile, the endpoints, whether the server supports the grant (and PKCE), whether a secret variable is set, whether the token endpoint answers, and the cached token. It runs every check and exits with status `1` if one fails. All of them take `--json`.

## Profile

One profile is one TOML file, `<profiles dir>/<name>.toml`. The name may contain letters, digits, `.`, `_` and `-`, and must start with a letter or a digit. Values are strings unless the table says otherwise. Unknown keys are ignored with a warning.

|key          | description | required | example |
|-------------|-------------|---------|---------|
|`auth_server` | URL of the authorization server (the OIDC `issuer`). The token and authorization endpoints are taken from its metadata. | required unless both endpoints below are set | `https://idp.example.com/realms/foo` |
|`auth_server_token_endpoint`| Token endpoint. When set, it wins over the metadata. See [RFC6749#section-3.2](https://datatracker.ietf.org/doc/html/rfc6749#section-3.2) | required without `auth_server` | `https://example.auth0.com/oauth/token`
|`auth_server_auth_endpoint` | Authorization endpoint (`authorization_code` only). When set, it wins over the metadata. See [RFC6749#section-3.1](https://datatracker.ietf.org/doc/html/rfc6749#section-3.1) | required for `authorization_code` without `auth_server` | `https://example.auth0.com/authorize`
|`auth_server_device_endpoint` | Device authorization endpoint (`device_code` only). When set, it wins over the metadata. See [RFC8628#section-3.1](https://datatracker.ietf.org/doc/html/rfc8628#section-3.1) | required for `device_code` without `auth_server` | `https://idp.example.com/device`
|`grant_type` | `authorization_code` (or `auth`), `device_code` (or `device`), `client_credentials` (or `client`), `password` | required | `authorization_code` |
|`client_id`  | Client id | required | `5D0AD236-796A-4098-8220-D04D8920F0CA` |
|`client_secret` | Client secret. A string, or a reference (see below) | optional | `{ env = "IDP_SECRET" }`
|`username`, `password` | For the `password` grant. `password` is a string or a reference | required for `password` | `{ env = "IDP_PASSWORD" }`
|`scopes`     | Scopes. See [RFC6749#section-3.3](https://datatracker.ietf.org/doc/html/rfc6749#section-3.3) | required | `openid profile`
|`redirect` | URL for receiving the authorization code. We recommend `localhost`. You MUST register the same URL in the authorization server. | required for `authorization_code` |  `http://localhost:8080/callback` |
|`default_content_type` | Content-Type used when you do not pass one with `-H` | optional, but recommended | `application/json` |
|`default_user_agent` | User-Agent used when you do not pass one with `-H` | optional | `my-tool/1.0` |
|`default_auth_header_template` | Put the access token in a custom header instead of `Authorization: Bearer`. | optional | `x-hogehoge=hoge $token`
|`redirect_policy` | Which redirects of your request to follow. See [Redirects](#redirects). Not related to `redirect`. | optional | `same-host`
|`redirect_allow` | Array of hosts for `allow-list`. Setting it alone selects `allow-list`. | optional | `["cdn.example.com", "*.files.example.com"]`
|`max_redirects` | Integer. Maximum number of redirects to follow (default 5). | optional | `10`
|`allowed_hosts` | Array of hosts the access token may be sent to. See [Allowed hosts](#allowed-hosts). Without it, every host is allowed. | optional, but recommended | `["api.example.com"]`
|`min_aurl_version` | The oldest aurl that may use the profile: three decimal numbers `X.Y.Z` (no pre-release or build part). See [Minimum version](#minimum-version). | optional | `1.2.0`

### Minimum version

Unknown keys are ignored with a warning, so an older aurl would silently skip a key that a newer one understands. Set `min_aurl_version = "1.2.0"` and an older aurl stops instead: `request`, `login`, `status`, `exec` and `profile validate` exit with status `1` before they touch the network or a secret, and say `profile `idp` requires aurl 1.2.0 or later (running 1.1.0)`. aurl checks this key before any other key, so the message is the same when the profile also has a key or a secret source (for example `client_secret = { vault = ... }`) that only the newer aurl can read. With `--json` the error code is `aurl_too_old`, and `error.next` says which version to install. `aurl init` refuses such a profile the same way: it does not change the file and does not contact the server. `profile show` still prints what it can (at least `min_aurl_version`), says it is unsupported and exits with status `0`, `profile doctor` fails its `aurl version` check (and runs no other check), and `logout` and `profile list` are not affected. `aurl init` never writes the key and keeps it when you edit a profile with it. A text that is not `X.Y.Z` is an error that names the key.

Only an aurl that knows the key can honor it. Versions up to 1.0.1 ignore it.

### Token cache

aurl keeps the access token of each profile and reuses it until 30 seconds before it expires; from then on it gets a new token, with the refresh token when it has one. So a token whose `expires_in` is 30 seconds or less is used once and replaced for the next command. An access token without `expires_in` (it is optional in [RFC 6749 §5.1](https://datatracker.ietf.org/doc/html/rfc6749#section-5.1)) is used for that request but not reused, and aurl says so on stderr. `expires_in` may be a number or a numeric string (`"3600"`); a value that is not a whole number of seconds is an error. The token is reused only while the token endpoint, `client_id`, `username` (for the `password` grant), `grant_type` (aliases are treated as the same value) and `scopes` stay the same. The token endpoint counts as the one aurl really uses, so an explicit `auth_server_token_endpoint` and the same URL taken from the metadata are the same. If you change one of them, for example by running `aurl init --client-id ...` or `aurl init --auth-server ...` for a different server, aurl requests a new token. Changing the client secret, the redirect URL or the default headers does not. Token files made by earlier versions have no such mark and are ignored.

#### Refresh tokens

When the token response has a `refresh_token`, aurl stores it with the access token and uses it ([RFC 6749 §6](https://datatracker.ietf.org/doc/html/rfc6749#section-6)) when the access token has expired or the API answers 401. With `authorization_code` this renews the token without a browser, also with `--non-interactive`.

- Many servers issue a refresh token only when you ask for it, often with the `offline_access` scope: add it to `scopes`.
- When the server returns a new refresh token, aurl keeps the new one. Otherwise it keeps the one it has.
- When the server rejects the refresh token (status 400, 401 or 403), aurl removes the cached token and requests a new one with the grant of the profile. With `authorization_code` and `--non-interactive` it exits with status 3 instead.
- Other failures (a timeout, a connection error, 429, 5xx) are errors, and the refresh token is kept. If a server keeps failing for a dead token, run `aurl logout`.
- Commands that run at the same time wait for each other while refreshing, so a refresh token is not used twice. For this aurl keeps an empty `<profile>.lock` file next to the token file.
- The refresh token is in the token file in plain text (readable only by you). It usually lives much longer than the access token.

### Secrets

`client_secret` and `password` accept either a plain string or a reference written as a table. A string is always a literal value, so a reference never looks like one.

```toml
client_secret = "plain-text-value"      # stored as is (not recommended)
client_secret = { env = "IDP_SECRET" }  # read from the environment variable when a token is requested
client_secret = { cmd = ["op", "read", "op://vault/item/secret"] }  # the output of a command, run when a token is requested
client_secret = { keychain = { service = "aurl", account = "idp/client_secret" } }  # macOS Keychain or Windows Credential Manager
```

A reference can also be written as a table (`[client_secret]` with `env = "NAME"`). When `aurl init` updates such a secret it rewrites it in the inline form, and a comment above the `[client_secret]` header is lost, so prefer the inline form.

aurl reads a reference only when it has to request a token. While a cached token is valid, the variable does not need to be set and the command does not run.

#### Keychain

`keychain` reads the secret from the OS credential store when a token is requested. `service` and `account` are both required and must not be empty. `service` must not contain `/` (on any OS, so a profile works on all of them); `account` may, as in `idp/client_secret`. The profile can be read on every OS (`aurl profile show` and `validate` work), but the secret is read only on macOS and Windows. On other systems use `cmd` with `secret-tool` or `pass`.

- **macOS**: aurl runs `/usr/bin/security find-generic-password -s <service> -a <account> -w` (no shell; the same limits as `cmd`: `--timeout`, one line, 64 KiB). Add the item once with `security add-generic-password -s aurl -a idp/client_secret -w`, which asks for the value. Exit status 44 of `security` means the item does not exist, and aurl says so with the command to add it. aurl does not call the Keychain API itself, so a new aurl binary does not ask you to allow access again. An item created with `security add-generic-password` trusts `/usr/bin/security`, so any other process of the same user can also read it with `security find-generic-password -w`, without a dialog. That is no worse than `env` or a plain-text profile, but do not expect the isolation of a Keychain item that only one app may read.
- **Windows**: aurl reads the generic credential in Credential Manager whose network address (target name) is `<service>/<account>`. The first `/` separates the two, so two different items never share a target name. A value that contains a line break (`\n` or `\r`, also at the end) is refused, as on macOS. **This path has not been tried on a real Windows machine**: the maintainers have none, and CI only compiles the Windows tests. If you use Windows, please try it and tell us the result in [an issue](https://github.com/aurl-rust/aurl-rust/issues): create a generic credential with the network address `aurl-test/idp`, point a profile at `service = "aurl-test"`, `account = "idp"`, and run `aurl profile doctor` and a request.
- Errors name only the service and the account, never the value. `aurl profile doctor` checks that the item exists without reading its value; when it can not tell, it reports `not checked`.

Why aurl runs `security` instead of calling the Keychain API itself: the Keychain remembers which program may read an item by its code signature. A program with another signature is asked about again, and "Always Allow" lasts only while the signature stays the same. The release binaries of aurl are not signed with an Apple Developer ID: the arm64 binary has an ad-hoc signature that changes with every release, and the x86_64 binary has none. A permission given to aurl would therefore not survive an update. An item created with `security` trusts the `security` tool, which Apple signs. In a check on macOS 26, reading such an item through `security` raised no prompt with either of two aurl releases.

Create the item with `security`, as shown above. An item created by another app, such as Keychain Access, trusts that app and may ask you the first time `security` reads it.

Signed and notarized macOS releases cost an Apple Developer Program membership every year. If you want them, please sponsor the project.

#### Secret commands

`cmd` is a list: the program, then its arguments. Use it to read a secret from a password manager or a cloud secret manager.

- **The command runs with your permissions and your environment.** Whoever can write the profile can run any command as you, so keep the profile writable only by you (`chmod 600`).
- No shell is involved: `$HOME`, `~`, pipes and quotes are not interpreted. If you need them, run a shell yourself: `{ cmd = ["sh", "-c", "pass show idp | head -n 1"] }`.
- The standard output must be exactly one line; its final line break is removed. A failure (a non-zero exit status, no output, more than one line, more than 64 KiB, or text that is not UTF-8) is an error, and no token is requested.
- The standard input is empty, so the command can not read what you type through it. Its standard error goes to your terminal as is, so it shows whatever the command prints there.
- Each command must finish within `--timeout` (30 seconds by default), also with `--non-interactive`.
- aurl never prints the arguments or the output. Other users of the machine may see the arguments in the process list, so do not put the secret itself in them.

### Example: authorization code with PKCE

```toml
auth_server = "https://example.auth0.com"
grant_type = "authorization_code"
client_id = "XXXXXXXXXXXXXX"
client_secret = { env = "AUTH0_CLIENT_SECRET" }
scopes = "openid profile"
redirect = "http://localhost:8080/callback"
default_content_type = "application/json"
```

### Example: a server without metadata, and a custom auth header

```toml
grant_type = "authorization_code"
client_id = "XXXXXXXXXXXXXX"
client_secret = { env = "AUTH0_CLIENT_SECRET" }
auth_server_token_endpoint = "https://example.auth0.com/oauth/token"
auth_server_auth_endpoint = "https://example.auth0.com/authorize"
scopes = "openid profile"
redirect = "http://localhost:8080/callback"
default_auth_header_template = "x-hogehoge=hoge $token"
```
