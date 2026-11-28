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

## Usage

```
Usage: aurl-rust [OPTIONS] <URL>

Arguments:
  <URL>  Request URL

Options:
  -p, --profile <PROFILE>
          Profile name in ~/.aurl/profiles [default: default]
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
  -h, --help
          Print help
```

- The response body (or the curl command with `--output curl`) is written to stdout. Logs and errors are written to stderr.
- HTTPS certificates are verified with the OS certificate store (rustls). To trust an additional CA, add it to the OS store (on Linux, `SSL_CERT_FILE` also works).
- Exit status: `0` success, `1` error (profile, option, authorization, network), `22` HTTP status 400 or above (same as `curl --fail`).

## Profile

|parameter    | description | required | example |
|-------------|-------------|---------|---------|
|`[PROFILE]`  | Unique profile name | required |`[auth0]`|
|`default_content_type` | Explicit Response Content Type | not required, but recommended to set | `application/json` |
|`grant_type` | Specify Authorization grant flow. Allow grant flow are below. | required | `authorization_code` |
|`client_id`  | Specify ClientId for Auth Server | required | `5D0AD236-796A-4098-8220-D04D8920F0CA` |
|`client_secret` | Specify ClientSecret for Auth Server | required | `5C0927EC-C5B8-4237-A99A-EB71D6F41410`
|`auth_server_token_endpoint`| Specify Token Endpoint for Auth Server. See [RFC6749#section-3.2](https://datatracker.ietf.org/doc/html/rfc6749#section-3.2) | required | `https://example.auth0.com/oauth/token`
|`auth_server_auth_endpoint` | Specify Authorization Endpoint. See [RFC6749#section-3.1](https://datatracker.ietf.org/doc/html/rfc6749#section-3.1) | required | `https://example.auth0.com/authorize`
|`scopes`     | Specify scope for AccessToken. See [RFC6749#section-3.3](https://datatracker.ietf.org/doc/html/rfc6749#section-3.3) | required | `openid profile`
|`redirect` | Specify URL for getting Authorizatoin Code. We recommend that you specify `localhost`. You MUST setting explicit redirect URL in Authorization Server Settings. |  required |  `http://localhost:8080/callback` |
|`default_auth_header_template` |  When you get AccessToken, aurl set AccessToken in specify custom header. According to the following format. If you don't set, set AccessToken in `authorization` header as `Bearer` Token. | option | `x-hogehoge=hoge $token`

### example (set default_auth_header_template)

```properties
[auth0]
default_content_type = application/json
grant_type = authorization_code
client_id = XXXXXXXXXXXXXX
client_secret = XXXXXXXXXXXXXX
auth_server_token_endpoint = https://example.auth0.com/oauth/token
auth_server_auth_endpoint = https://example.auth0.com/authorize
scopes = openid profile
redirect = http://localhost:8080/callback
default_auth_header_template=x-hogehoge=hoge $token
```

### example (AccessToken as Bearer Token)

```properties
[auth0]
default_content_type = application/json
grant_type = authorization_code
client_id = XXXXXXXXXXXXXX
client_secret = XXXXXXXXXXXXXX
auth_server_token_endpoint = https://example.auth0.com/oauth/token
auth_server_auth_endpoint = https://example.auth0.com/authorize
scopes = openid profile
redirect = http://localhost:8080/callback
```
