# Environment variables

The server needs one variable, the path of its configuration. All others appear in the configuration as `${NAME}` and can have any name you like.

| Variable | Purpose |
| --- | --- |
| `GULFSTREAM_CONFIG` | path of the configuration file; `--config` has priority |
| `GULFSTREAM_ADMIN_TOKEN` | registration token in `admin_token` mode |
| `GULFSTREAM_PASSWORD_PEPPER` | protects password hashes |
| `GULFSTREAM_SESSION_SIGNING_KEY` | signs browser sessions and CSRF tokens |
| `GULFSTREAM_API_KEY_PEPPER` | protects API key hashes |
| `GULFSTREAM_PLAYBACK_SIGNING_KEY` | signs private links, playback sessions and ad events |
| `GULFSTREAM_VIEWER_HASH_KEY` | makes viewers anonymous |

`scripts/generate-secrets.sh` prints a value for each secret. Changing the pepper of passwords or API keys makes the existing ones useless; changing a signing key ends sessions and links.

`docker-compose.yml` also understands `GULFSTREAM_PORT`, `GULFSTREAM_DATA_DIRECTORY` and `GULFSTREAM_CONFIG_FILE`.
