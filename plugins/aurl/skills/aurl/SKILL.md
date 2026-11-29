---
name: aurl
description: Call HTTP APIs protected by OAuth2 with the aurl command. Use it when a request needs an access token, when you need a curl command with a valid token, or when the user asks to create, check or sign in to an aurl profile. aurl signs in, caches and refreshes the token, and sends the request.
---

# aurl

`aurl` is an HTTP client that gets, caches and sends an OAuth2 access token for you. A profile holds the settings of one authorization server and client.

## Rules

- **Never read, print, copy or commit** anything under `~/.config/aurl/` or `~/.local/state/aurl/` (or the directories in `AURL_CONFIG_DIR` / `AURL_STATE_DIR`). They hold client secrets, access tokens and refresh tokens. This includes `cat`, `ls`, `grep`, an editor or a file-reading tool on those paths. To look at a profile, run `aurl profile show <name>`: it hides secrets. To look at a token, run `aurl status <name>`: it shows only whether a token is valid.
- Never put a secret in a command line, a file you create or your reply. Refer to it by an environment variable: `--client-secret-env NAME` writes `{ env = "NAME" }` to the profile. A profile may also refer to the OS keychain (`{ keychain = { service = "...", account = "..." } }`); `aurl profile show` shows only the service and account.
- Never ask for, read or echo an access token. Send requests with `aurl`, which adds the token itself.
- Do not write your own OAuth2 flow, token script or `curl` loop around aurl. If aurl can not do what you need, tell the user what is missing.
- If a profile has `allowed_hosts`, aurl refuses to send the token to other hosts. Do not look for a way around it (another profile, an edited profile, `aurl exec`). Tell the user instead.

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
- Do not pass `-v` and paste the log into your reply without reading it first. Secrets are hidden as `<redacted>`, but header names, URL paths and the values of other response headers stay visible.

## What to do for each exit status

| Status | Meaning | Next action |
|--------|---------|-------------|
| `0` | Success (a redirect aurl did not follow also exits `0`: check `status`) | Use the response |
| `1` | Error: profile, option, authorization, network, or a refused host | Read `error.message` / `error.next` (or stderr). Fix the cause once. Do not repeat the same command in a loop |
| `2` | The command line could not be parsed | Fix the options; run `aurl --help` |
| `3` | A person must sign in | Stop. Tell the user to run `aurl login <profile>` (see below). Do not sign in for them |
| `22` | The server answered HTTP 400 or above | The request reached the server. Read `status` and `body`. Fix the URL, method, headers or body, or report the server's answer. Do not retry unchanged |

A 401 or 403 with exit `22` is not a sign-in problem for aurl: it already renews the token once on 401. Report it, and suggest `aurl profile doctor <profile>` (scopes, audience or permissions may be wrong).

Retry only when the cause was a transient network error (timeout, connection reset), and then once.

## When the exit status is 3

A person has to sign in once (`authorization_code` or `device_code`). Do not try to do it yourself. Tell the user to run, in their own terminal:

```
aurl login <profile>
```

Then retry the request once. `aurl status <profile>` shows whether a token is cached (`--json` for a machine-readable form) and exits with `3` when a person must sign in. It never prints a token.

For `client_credentials` and `password` there is no person to wait for: exit `3` does not occur. For a machine without a browser, `device_code` prints a URL and a code on stderr for the user to approve elsewhere.

## `aurl` or `aurl exec`

Use plain `aurl` for every request you make. It adds the token, follows the redirect rules, honours `allowed_hosts` and hides secrets in logs.

`aurl exec <profile> -- <command>` starts a command with the token in an environment variable (`AURL_ACCESS_TOKEN`, or `--env NAME`). The command then holds the raw token and can send it anywhere or print it. So:

- Do not use it on your own initiative.
- Use it only when the user asks for a specific tool that can read a token only from the environment (for example `gh`), and always with `--non-interactive`.
- aurl refuses it for a profile with `allowed_hosts`. Do not work around that.
- Never use it to read the token (`aurl exec p -- env`, `echo $AURL_ACCESS_TOKEN`).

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
- Ask the user for the issuer URL, client id and grant. Do not guess them. A client secret goes in an environment variable that the user sets: use `--client-secret-env NAME`, never `--client-secret-stdin` with a value you know.
- To restrict where the token may go, the user adds `allowed_hosts = ["api.example.com"]` to the profile file. Suggest it; do not edit the profile yourself.
- `profile doctor` runs every check and tells what is wrong: a missing secret, a grant the server does not support, an unreachable token endpoint, a missing sign-in.
- `aurl logout <profile>` removes the cached tokens. It does not revoke them at the server.
