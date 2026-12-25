# Security

## Checklist

- Serve everything over HTTPS and set both `secure` cookie settings to `true`.
- Generate every secret separately with `scripts/generate-secrets.sh`, and keep them out of version control.
- Allow only exact origins in `server.cors_allowed_origins` when credentials are on.
- Leave `remote_imports.allow_private_networks` and `use_system_proxy` off unless you need them.
- List only your own proxies in `protection.trusted_proxies`.
- Run as an unprivileged user that can write only to the data directory. The Docker image does.
- Close registration when all accounts exist.
- Update regularly: the server, FFmpeg and the operating system.

## Built in

| Risk | Answer |
| --- | --- |
| Stolen database | Argon2id password hashes and keyed hashes of API keys, sessions and viewers, useless without the secrets |
| Forged requests from other sites | CSRF token for every change made with a cookie |
| Script injection | strict content security policy and automatic escaping in the web interface |
| Imports used to reach internal services | addresses checked and pinned for every request and redirect |
| Fake views and ad fraud | signed sessions, server-side time, billing caps, a hold before payouts |
| Exhaustion | limits for sizes, rates, time and concurrent requests |

Playback links with a token work for everyone who has them. Share them like a password.

Report vulnerabilities privately, as described in [SECURITY.md](https://github.com/gulfstream-rs/gulfstream/blob/main/SECURITY.md).
