# Accounts and access

## Who can register

`registration.mode` decides:

| Mode | Effect |
| --- | --- |
| `admin_token` | only people who know the registration token (the example configuration) |
| `open` | everyone |
| `disabled` | nobody; existing accounts keep working |

## Administrators

The first administrator is appointed on the machine that runs the server:

```bash
gulfstream admin grant you@example.com
gulfstream admin revoke you@example.com
```

After that, administrators manage accounts in the web interface: role, suspension, storage limit, participation in ads and revenue share. An administrator cannot change their own role or status, so the last one cannot be locked out by accident.

Suspending an account signs it out everywhere, blocks its API keys and stops playback of its videos.

## API keys

Programs send a key with every request:

```http
Authorization: Bearer gfs_…
```

A key has the full rights of its account. It is shown once, stored only as a keyed hash, and can be revoked at any time. Never put it into a web page or an app: let your own backend call the API.

## Browser sessions

`POST /api/v1/auth/login` sets an HttpOnly cookie and returns `csrf_token`. Every request that changes something must repeat this token in the header named by `browser_auth.csrf_header_name`. The token stays the same for the whole session and is available again from `GET /api/v1/auth/session`.

Sessions end after `session_ttl_seconds`, or after `session_idle_timeout_seconds` without use. Changing the password ends all other sessions.

Passwords are hashed with Argon2id and a secret pepper. Sign-in and registration attempts are limited per address by `protection.auth_attempts_per_minute`.
