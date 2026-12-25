# API

![Uploading a video with curl and polling until it is ready](/api.svg)

This page explains the rules all endpoints share. Fields, parameters and examples of each one are in the [OpenAPI document](./openapi.md) of your server.

## Basics

- Address: `https://your-server/api/v1` (`routes.api`)
- Sign in with `Authorization: Bearer <key>`; [create a key](/guide/quick-start#upload-with-the-api) in the web interface
- Send and receive JSON; uploads are multipart forms
- Times are RFC 3339 in UTC, reporting days are UTC days, sizes are bytes
- Money is a whole number of millionths: `1000000` is 1.00

Unknown fields are refused, so a typing error does not go unnoticed.

## Errors

Every error looks the same:

```json
{
  "error": {
    "code": "storage_quota_exceeded",
    "message": "account storage quota would be exceeded",
    "request_id": "0d9f6b9e-0f43-4c53-9d3e-0f6a2f5f8d11"
  }
}
```

Decide by `code`; `message` is for people and may change. `request_id` is also in the `X-Request-Id` header and in the server log. You can send your own `X-Request-Id`.

| Status | `code` | What to do |
| --- | --- | --- |
| 400 | `bad_request`, `remote_rejected` | correct the request |
| 401 | `unauthorized`, `invalid_credentials` | check the key or sign in again |
| 403 | `forbidden`, `csrf_rejected`, `account_suspended` | the account may not do this |
| 404 | `not_found` | does not exist or belongs to someone else |
| 405 | `method_not_allowed` | use a method listed in `Allow` |
| 409 | `conflict`, `media_not_ready` | the current state does not allow it |
| 413 | `payload_too_large`, `storage_quota_exceeded` | smaller file, or more space |
| 415 | `unsupported_media_type` | other file type |
| 416 | `range_not_satisfiable` | range outside the file |
| 429 | `rate_limited` | wait for `Retry-After` seconds |
| 500 | `internal_error` | report the `request_id` |
| 503 | `overloaded`, `timeout` | wait for `Retry-After` seconds, then repeat |

## Repeat safely

Reading, `PUT`, `PATCH` and `DELETE` can be repeated without harm. When you create a video, send an `Idempotency-Key`: a repeated request with the same key returns the video created before.

```js
async function call(url, init = {}, attempts = 5) {
  for (let attempt = 1; ; attempt += 1) {
    const response = await fetch(url, init);
    if (![429, 503].includes(response.status) || attempt === attempts) return response;
    const seconds = Number(response.headers.get('retry-after')) || 2 ** attempt;
    await new Promise((resolve) => setTimeout(resolve, seconds * 1000));
  }
}
```

## Lists

```bash
curl "$URL/api/v1/media?status=ready&search=trailer&page=2&page_size=25" -H "Authorization: Bearer $KEY"
```

```json
{"items": [], "page": 2, "page_size": 25, "total": 31, "total_pages": 2}
```

## Endpoints

### Videos

| Method | Path | Purpose |
| --- | --- | --- |
| `POST` | `/media` | upload |
| `POST` | `/media/imports` | import from a link |
| `GET` | `/media` | list, search, filter |
| `GET` `PATCH` `DELETE` | `/media/{id}` | read, change, delete |
| `GET` | `/media/{id}/poster` | still image |
| `POST` | `/media/{id}/retry` | process again |
| `POST` | `/media/{id}/playback-tokens` | temporary link |
| `GET` | `/media/{id}/jobs`, `/jobs` | processing |

### Analytics

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/dashboard` | summary of the account |
| `GET` | `/analytics/summary`, `/analytics/time-series` | totals and daily values |
| `GET` | `/analytics/breakdown` | by country, device, referrer or player |
| `GET` | `/analytics/top-media` | most watched videos |

### Earnings

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/monetization` | status, share, balance |
| `POST` | `/monetization/application` | join the program |
| `PUT` | `/monetization/payout-method` | where to send money |
| `GET` | `/monetization/earnings`, `/monetization/earnings/breakdown` | revenue per day, video or country |
| `GET` | `/monetization/adjustments` | corrections |
| `GET` `POST` | `/monetization/payouts` | list or request payouts |

### Account

| Method | Path | Purpose |
| --- | --- | --- |
| `POST` | `/accounts` | register |
| `GET` `PATCH` | `/account` | read or rename |
| `PUT` | `/account/password` | change the password |
| `GET` `POST` | `/account/api-keys` | list or create keys |
| `DELETE` | `/account/api-keys/{id}` | revoke a key |
| `POST` | `/auth/login`, `/auth/logout` | browser session |
| `GET` | `/auth/session` | current session and CSRF token |

### Administration

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/admin/overview` | totals of the server |
| `GET` | `/admin/accounts` | search accounts |
| `GET` `PATCH` | `/admin/accounts/{id}` | details, access, share |
| `POST` | `/admin/accounts/{id}/adjustments` | correct a balance |
| `GET` `POST` | `/admin/campaigns` | list or create campaigns |
| `GET` `PUT` | `/admin/campaigns/{id}` | read or replace a campaign |
| `GET` | `/admin/ads/report`, `/admin/ads/breakdown` | ad revenue |
| `GET` | `/admin/payouts` | requests |
| `PATCH` | `/admin/payouts/{id}` | mark as paid or reject |
