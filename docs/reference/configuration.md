# Configuration

Everything is set in one TOML file. There are no hidden defaults: a missing or unknown setting stops the start and names the line. Check a file without starting the server:

```bash
gulfstream --config config/gulfstream.toml check-config
```

`${NAME}` inside a value is replaced by an environment variable, so that secrets stay out of the file.

## Settings to look at first

| Setting | Why |
| --- | --- |
| `server.public_base_url` | watch links, embeds and previews are built from it |
| `server.cors_allowed_origins` | sites whose scripts may call the API |
| `registration.mode` | who can create an account |
| `web.site_name`, `tagline`, `brand_color` | your name and color in the interface, player and embeds |
| `uploads.maximum_source_bytes` | largest video; `server.max_request_body_bytes` must be a little larger |
| `registration.default_storage_quota_bytes` | space of a new account |
| `transcoding.profiles` | qualities, and with them the processing time |
| `protection.trusted_proxies` | required behind a proxy |
| `geolocation` | needed for [countries](/guide/analytics#countries) |
| `monetization` | [ads and revenue share](/guide/monetization) |

## All settings

This is the example file of the current version, with every setting and its explanation.

<<< @/../config/gulfstream.example.toml
