# Quick start

## With Docker

You need Docker with Compose. FFmpeg, the database and the web interface are part of the image.

```bash
git clone https://github.com/gulfstream-rs/gulfstream.git
cd gulfstream

cp config/gulfstream.example.toml config/gulfstream.toml
./scripts/generate-secrets.sh > .env

docker compose up --build
```

| Open | To |
| --- | --- |
| `http://localhost:8080/app` | use the web interface |
| `http://localhost:8080/openapi.yaml` | get the API description of this server |
| `http://localhost:8080/health/ready` | check that everything works |

## Create your account

Registration asks for a token at first, so that nobody else can join your server. It is `GULFSTREAM_ADMIN_TOKEN` in `.env`.

1. Open `/app/register` and create the account.
2. Make it an administrator. This works only from the machine that runs the server:

```bash
docker compose exec gulfstream gulfstream admin grant you@example.com
```

Reload the page: the **Administration** section appears. To let everyone register, set `registration.mode = "open"`.

## Upload with the API

Create a key under **Account → API keys** and copy it; it is shown once.

![Uploading a video with curl and polling until it is ready](/api.svg)

```bash
export KEY='gfs_…'
export URL=http://localhost:8080

curl "$URL/api/v1/media" \
  -H "Authorization: Bearer $KEY" \
  -H "Idempotency-Key: $(uuidgen)" \
  -F 'title=My first video' \
  -F 'visibility=unlisted' \
  -F 'file=@video.mp4;type=video/mp4'
```

```json
{"id": "4d65d154-7674-46c1-b87c-e20f4bda2bb0", "status": "queued"}
```

Ask for `/api/v1/media/{id}` until `status` is `ready`. The answer then contains `watch_url` to share and `embed_url` for an `<iframe>`.

## Run from source

Requirements: Rust 1.100.1 (installed by `rustup` automatically), FFmpeg with FFprobe, and a C compiler for SQLite.

```bash
cp config/gulfstream.example.toml config/gulfstream.toml
./scripts/generate-secrets.sh > .env
set -a; . ./.env; set +a
cargo run --release -- --config config/gulfstream.toml
```

Adjust `transcoding.ffmpeg_path` and `ffprobe_path` if the programs are not in `/usr/bin`. `gulfstream check-config` validates the file without starting the server.

## Before you go public

- Put a reverse proxy with HTTPS in front, and set `server.public_base_url` to the public address.
- Set `browser_auth.session_cookie_secure` and `analytics.cookie_secure` to `true`.
- List the proxy in `protection.trusted_proxies` and name its `client_ip_header`. Otherwise every visitor looks like one client to rate limits, analytics and ad caps.
- Limit `server.cors_allowed_origins` to your own sites.
- Back up the database together with the storage directory.

More in [Operations](/guide/operations) and [Security](/guide/security).
