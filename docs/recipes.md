# Recipes

Setups for common authorization servers, grants and agent workflows. Every profile is one file, `~/.config/aurl/profiles/<name>.toml`; see the [README](../README.md#profile) for all keys. Replace the placeholders (`<...>`, `example.com`).

Check any profile with `aurl profile doctor <name>`.

## An AI agent calls an API, a person signs in once

The person signs in. The agent only reuses the cached token and the refresh token.

```toml
# ~/.config/aurl/profiles/dev.toml
auth_server = "https://idp.example.com/realms/foo"
grant_type = "authorization_code"
client_id = "my-client"
scopes = "openid profile offline_access"
redirect = "http://localhost:8080/callback"
default_content_type = "application/json"
allowed_hosts = ["api.example.com"]
```

```
$ aurl login dev                                              # the person, in a terminal
$ aurl skill install --agent claude,cursor                    # once, so the agent knows the rules
$ aurl -p dev --non-interactive --json https://api.example.com/me   # the agent
```

- `offline_access` asks for a refresh token on many servers, so the person signs in rarely.
- `allowed_hosts` keeps the token from going to a URL the agent got wrong or from an injection. It is the reason `aurl exec` is refused for this profile.
- Exit status `3` means the sign-in expired: the agent tells the person to run `aurl login dev` again.

## No browser: SSH, containers, headless agents

```
$ aurl init --auth-server https://idp.example.com --grant device_code --client-id my-client -p remote
$ aurl login remote
Open https://idp.example.com/activate and enter the code WXYZ-9999
```

aurl prints the URL and the code on stderr and waits until the person approves on any device. Afterwards `aurl -p remote --non-interactive ...` uses the cached token. The server must publish `device_authorization_endpoint`, or you set `auth_server_device_endpoint`.

## A secret from a password manager

```toml
client_secret = { cmd = ["op", "read", "op://vault/item/secret"] }
```

The command runs only when a token is requested, without a shell, and its output must be one line. Whoever can write the profile can run commands as you, so keep it `chmod 600`. More in the [README](../README.md#secret-commands).

## A server without metadata

Set the endpoints yourself instead of `auth_server`:

```toml
grant_type = "client_credentials"
client_id = "my-client"
client_secret = { env = "MY_SECRET" }
scopes = "read"
auth_server_token_endpoint = "https://auth.example.com/oauth/token"
```

`authorization_code` also needs `auth_server_auth_endpoint` and `redirect`; `device_code` needs `auth_server_device_endpoint`.

## A custom auth header

When the API wants the token somewhere other than `Authorization: Bearer`:

```toml
default_auth_header_template = "x-api-token=$token"
```

`--auth-header-template` overrides it for one request.

## Show a curl command to a person

```
$ aurl -p dev --output curl --redact https://api.example.com/me
```

`--redact` hides the token, credential-like headers, query values and the body, so the command is safe to paste into a chat or an issue. Without it the command contains the token.

## A tool that reads the token from the environment

```
$ aurl exec github --non-interactive --env GITHUB_TOKEN -- gh api /user
```

The command and everything it starts can read the token while it runs, and aurl can not limit where it sends it. So `aurl exec` is refused for a profile with `allowed_hosts`: `github` here is a profile without it, not the `dev` profile above. Prefer `aurl` itself whenever the tool is just an HTTP client.

## Install aurl and the agent skill with mise

```toml
# mise.toml
[tools."github:aurl-rust/aurl-rust"]
version = "1.0.1"
postinstall = '"$MISE_TOOL_INSTALL_PATH/aurl" skill install --agent claude'
```

## Exit statuses in a script

```sh
aurl -p dev --non-interactive https://api.example.com/jobs
case $? in
  0)  ;;
  3)  echo "sign in first: aurl login dev" >&2; exit 3 ;;
  22) echo "the API answered an error" >&2; exit 22 ;;
  *)  echo "aurl failed" >&2; exit 1 ;;
esac
```
