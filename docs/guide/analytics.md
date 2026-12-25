# Analytics

Every number comes from real playback. There are no estimates and no sampling.

## What is counted

| Metric | Meaning |
| --- | --- |
| Views | playbacks that really started; opening the page is not a view |
| Unique viewers | different people in the selected period |
| Watch time | measured by the server; it can never grow faster than the clock |
| Qualified views | at least `qualified_view_seconds` watched, or `qualified_view_minimum_fraction` of a shorter video; once per viewer, video and day |
| Completed | the end was reached after watching at least `completed_view_minimum_fraction` |
| Traffic | bytes actually sent |

Each view also has a country, a kind of device, the site it came from, and the player it used: the watch page or an embed.

## What is left out

- Your own views while you are signed in. Set `analytics.count_owner_views` to include them.
- Bots, link previews and monitoring tools listed in `analytics.excluded_user_agents`.

They can still watch, but neither statistics nor ads notice them.

## Countries

Without further setup every country is unknown (`ZZ`). There are two sources, and you can use both:

**A header of your CDN.** Set `geolocation.country_header`, for example `cf-ipcountry`. It is trusted only from the networks in `protection.trusted_proxies`, so visitors cannot invent a country.

**A local database.** Download a country file in MaxMind DB format and set `geolocation.database_path`:

- [DB-IP Country Lite](https://db-ip.com/db/download/ip-to-country-lite): no account needed, requires attribution
- [MaxMind GeoLite2 Country](https://dev.maxmind.com/geoip/geolite2-free-geolocation-data): free account
- [IPinfo Lite](https://ipinfo.io/lite): free account, requires attribution

Replace the file whenever a new version appears. The server notices it within `reload_interval_seconds`, no restart needed.

::: warning Behind a proxy
Set `protection.trusted_proxies` and `client_ip_header`. Otherwise the server sees the address of the proxy, and every viewer has the same country.
:::

## Privacy

IP addresses are never stored. Viewers are told apart by a keyed hash of a random cookie. Embedded players on other sites often get no cookie; there the hash is built from address and browser and changes every day. Only the host of the referring page is kept, never its full address.

Single events and sessions are deleted after `raw_event_retention_days` and `playback_session_retention_days`. The daily totals remain.

## Get the numbers

```bash
curl "$URL/api/v1/analytics/breakdown?dimension=country&from=2026-12-01&to=2026-12-31" \
  -H "Authorization: Bearer $KEY"
```

| Endpoint | Answers |
| --- | --- |
| `/analytics/summary` | totals of a period |
| `/analytics/time-series` | one point per day, including days without views |
| `/analytics/breakdown` | `dimension`: `country`, `device`, `referrer` or `surface` |
| `/analytics/top-media` | most watched videos |

All of them accept `from` and `to`; all but the last one also accept `media_id`. Days are UTC days.
