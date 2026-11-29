---
name: aurl
description: Call HTTP APIs protected by OAuth2 with the aurl command. Use it when a request needs an access token, when you need a curl command with a valid token, or when the user asks to create, check or sign in to an aurl profile. aurl signs in, caches and refreshes the token, and sends the request.
---

# aurl

`aurl` is an HTTP client that gets, caches and sends an OAuth2 access token for you. A profile holds the settings of one authorization server and client.

## Rules

- **Never read, print, copy or commit** anything under `~/.config/aurl/` or `~/.local/state/aurl/` (or the directories in `AURL_CONFIG_DIR` / `AURL_STATE_DIR`). They hold client secrets and access tokens. To look at a profile, run `aurl profile show <name>`: it hides secrets.
- Never put a secret in a command line, a file you create or your reply. Refer to it by an environment variable: `--client-secret-env NAME` writes `{ env = "NAME" }` to the profile. A profile may also refer to the OS keychain (`{ keychain = { service = "...", account = "..." } }`); `aurl profile show` shows only the service and account.
- Never ask for, read or echo an access token. Send requests with `aurl`, which adds the token itself.
- If a profile has `allowed_hosts`, aurl refuses to send the token to other hosts. Do not look for a way around it. Tell the user instead.

## Send a request

```
aurl -p <profile> --non-interactive --json <URL>
aurl -p <profile> --non-interactive --json -X POST -H 'Content-Type: application/json' -d '{"name":"x"}' <URL>
```

- Always pass `--non-interactive`. Without it, aurl may open a browser and wait for a person.
- With `--json`, stdout is one JSON object: `{"status", "headers", "body", "duration_ms", "token"}`. `token` is `cache` or `issued`. On failure it is `{"error": {"code", "message", "next"}}`. Read `error.message`, and `error.next` when it is present, for what to do.
- `error.code` `aurl_too_old` means the profile needs a newer aurl. Tell the user which version `error.next` names. Do not edit the profile or remove `min_aurl_version` to get around it.
- Without `--json`, stdout is the response body. Logs and errors go to stderr.
- To get a curl command instead of sending the request, add `--output curl --redact`. `--redact` hides the token, credential-like headers, query values and the body, so the command can be shown. Without `--redact` the command contains the token: show it to the user only if they asked, and never write it to a file.
- Do not use `aurl exec`, which puts the token in the environment of a command. Send the request with aurl itself.

Exit status: `0` success, `1` error, `3` a person must sign in, `22` the server answered HTTP 400 or above, `2` the command line could not be parsed.

## When the exit status is 3

A person has to sign in once. Do not try to do it yourself. Tell the user to run:

```
aurl login <profile>
```

Then retry the request. `aurl status <profile>` shows whether a token is cached (`--json` for a machine-readable form) and exits with `3` when a person must sign in. It never prints a token.

## Create or check a profile

```
aurl init --auth-server <issuer URL> --client-id <ID> -p <profile>
aurl init --preset keycloak --domain <host> --realm <realm> --client-id <ID> -p <profile>
aurl init --auth-server <issuer URL> --register -p <profile>
aurl profile list
aurl profile show <profile>
aurl profile validate <profile>
aurl profile doctor <profile>
```

- `init` reads the server's metadata (RFC 8414 / OpenID Connect discovery) and writes `~/.config/aurl/profiles/<profile>.toml`. Pass `--grant device_code` for a machine that can not open a browser, `--grant client_credentials` for a service account.
- `--register` registers a new client at the server (RFC 7591) and writes the issued client id.
- Presets: `auth0`, `okta` (`--domain`), `keycloak` (`--domain`, `--realm`), `entra` (`--tenant`), `google`.
- `profile doctor` runs every check and tells what is wrong: a missing secret, a grant the server does not support, an unreachable token endpoint, a missing sign-in.
- `aurl logout <profile>` removes the cached tokens.
