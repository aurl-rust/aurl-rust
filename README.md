aurl-rust
====

## Description

*aurl-rust* is yet another implementation of [aurl](https://github.com/classmethod/aurl)

## Install

Get the binary from [Releases](https://github.com/cm-kazup0n/aurl-rust/releases).

or 

```
$ cargo install --git https://github.com/cm-kazup0n/aurl-rust.git --locked
```

installing with `--locked` is recommended.

The command is `aurl`.

> **Breaking change.** Up to 0.1.3 the command was `aurl-rust`: update your scripts and aliases. If you installed it with `cargo install`, run `cargo uninstall aurl-rust` before installing again, otherwise the old command stays. The releases up to 0.1.3 contain the old name. The Go [aurl](https://github.com/classmethod/aurl) also installs an `aurl` command; if you have both, the one that comes first in `PATH` runs.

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
          Timeout in seconds for the token request and the API request [default: 30]
  -d, --data <DATA>
          Request body
      --callback-port <CALLBACK_PORT>
          Override the port of the redirect URL for authorization_code grant (used for both redirect_uri and the local callback server)
      --non-interactive
          Never open a browser or wait for a sign-in. Exit with code 3 when a token needs one
      --json
          Print the result (and any error) as one JSON object on stdout
  -h, --help
          Print help

To create a profile from an authorization server's metadata, run `aurl init --help`.
```

- The response body (or the curl command with `--output curl`) is written to stdout. Logs and errors are written to stderr.
- HTTPS certificates are verified with the OS certificate store (rustls). To trust an additional CA, add it to the OS store (on Linux, `SSL_CERT_FILE` also works).
- Exit status: `0` success, `1` error (profile, option, authorization, network), `22` HTTP status 400 or above (same as `curl --fail`).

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

> **Breaking change.** The old `~/.aurl/profiles` (INI) and `~/.aurl/token/` are no longer read, and nothing is migrated. Create the profiles again with `aurl init`, or write them in the new format below. Once you no longer need them, delete `~/.aurl/`: it still holds your old client secrets and access tokens in plain text.

## Quick start: `aurl init`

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
- Dynamic client registration is not supported yet, so `--client-id` is required for a new profile.

## Profile

One profile is one TOML file, `<profiles dir>/<name>.toml`. The name may contain letters, digits, `.`, `_` and `-`, and must start with a letter or a digit. Values are strings. Unknown keys are ignored with a warning.

|key          | description | required | example |
|-------------|-------------|---------|---------|
|`auth_server` | URL of the authorization server (the OIDC `issuer`). The token and authorization endpoints are taken from its metadata. | required unless both endpoints below are set | `https://idp.example.com/realms/foo` |
|`auth_server_token_endpoint`| Token endpoint. When set, it wins over the metadata. See [RFC6749#section-3.2](https://datatracker.ietf.org/doc/html/rfc6749#section-3.2) | required without `auth_server` | `https://example.auth0.com/oauth/token`
|`auth_server_auth_endpoint` | Authorization endpoint (`authorization_code` only). When set, it wins over the metadata. See [RFC6749#section-3.1](https://datatracker.ietf.org/doc/html/rfc6749#section-3.1) | required for `authorization_code` without `auth_server` | `https://example.auth0.com/authorize`
|`grant_type` | `authorization_code` (or `auth`), `client_credentials` (or `client`), `password` | required | `authorization_code` |
|`client_id`  | Client id | required | `5D0AD236-796A-4098-8220-D04D8920F0CA` |
|`client_secret` | Client secret. A string, or a reference (see below) | optional | `{ env = "IDP_SECRET" }`
|`username`, `password` | For the `password` grant. `password` is a string or a reference | required for `password` | `{ env = "IDP_PASSWORD" }`
|`scopes`     | Scopes. See [RFC6749#section-3.3](https://datatracker.ietf.org/doc/html/rfc6749#section-3.3) | required | `openid profile`
|`redirect` | URL for receiving the authorization code. We recommend `localhost`. You MUST register the same URL in the authorization server. | required for `authorization_code` |  `http://localhost:8080/callback` |
|`default_content_type` | Content-Type used when you do not pass one with `-H` | optional, but recommended | `application/json` |
|`default_user_agent` | User-Agent used when you do not pass one with `-H` | optional | `my-tool/1.0` |
|`default_auth_header_template` | Put the access token in a custom header instead of `Authorization: Bearer`. | optional | `x-hogehoge=hoge $token`

### Token cache

aurl keeps the access token of each profile and reuses it until 30 seconds before it expires; from then on it requests a new token. So a token whose `expires_in` is 30 seconds or less is used once and requested again for the next command. A token response without `expires_in` (it is optional in [RFC 6749 §5.1](https://datatracker.ietf.org/doc/html/rfc6749#section-5.1)) is used for that request but not cached, and aurl says so on stderr. `expires_in` may be a number or a numeric string (`"3600"`); a value that is not a whole number of seconds is an error. The token is reused only while the token endpoint, `client_id`, `username` (for the `password` grant), `grant_type` (aliases are treated as the same value) and `scopes` stay the same. The token endpoint counts as the one aurl really uses, so an explicit `auth_server_token_endpoint` and the same URL taken from the metadata are the same. If you change one of them, for example by running `aurl init --client-id ...` or `aurl init --auth-server ...` for a different server, aurl requests a new token. Changing the client secret, the redirect URL or the default headers does not. Token files made by earlier versions have no such mark and are ignored.

### Secrets

`client_secret` and `password` accept either a plain string or a reference written as a table. A string is always a literal value, so a reference never looks like one.

```toml
client_secret = "plain-text-value"      # stored as is (not recommended)
client_secret = { env = "IDP_SECRET" }  # read from the environment variable when a token is requested
```

A reference can also be written as a table (`[client_secret]` with `env = "NAME"`). When `aurl init` updates such a secret it rewrites it in the inline form, and a comment above the `[client_secret]` header is lost, so prefer the inline form.

aurl reads a reference only when it has to request a token. While a cached token is valid, the variable does not need to be set. More sources (external commands for password managers and cloud secret managers, OS keychains) will use the same table form.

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
