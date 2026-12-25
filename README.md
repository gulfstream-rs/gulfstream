<p align="center"><img src="docs/public/logo.svg" width="96" alt=""></p>
<h1 align="center">Gulfstream</h1>
<p align="center">Your own video platform: uploads, adaptive streaming, an embeddable player, audience analytics, and ads whose revenue you share with publishers.</p>
<p align="center">
  <a href="https://gulfstream-rs.github.io/gulfstream/">Documentation</a> ·
  <a href="https://gulfstream-rs.github.io/gulfstream/guide/quick-start">Quick start</a> ·
  <a href="https://gulfstream-rs.github.io/gulfstream/reference/api">API</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

![A file goes to Gulfstream, becomes several qualities, and plays on websites, phones and links](docs/public/how-it-works.svg)

One Rust server with one configuration file. FFmpeg prepares the videos, SQLite keeps the data, and the web interface needs no build step.

![Dashboard with views, earnings and recent videos](docs/public/dashboard.png)

## What you get

- **Videos.** Uploads from a browser, a phone or the API, imports from links, HLS in the qualities you define, still images, and private videos with temporary links.
- **A player people like.** Touch, keyboard, quality and speed, picture in picture, resume. Embeds with oEmbed and a `postMessage` API.
- **Honest numbers.** Views, unique viewers and server-measured watch time by country, device and source. Bots and your own previews do not count, and IP addresses are never stored.
- **Ads with revenue share.** Your own video ads or VAST networks, budgets and targeting, viewable impressions, holds, payouts.
- **An API that forgives.** Idempotent uploads, one error format, request IDs, `Retry-After`, and an OpenAPI 3.1 document that always matches the server.
- **A calm night.** Jobs survive crashes, overload is refused early, limits protect the line, and shutdown is clean.

## Quick start

You need Docker with Compose.

```bash
git clone https://github.com/gulfstream-rs/gulfstream.git
cd gulfstream
cp config/gulfstream.example.toml config/gulfstream.toml
./scripts/generate-secrets.sh > .env
docker compose up --build
```

Open <http://localhost:8080/app/register>, enter the `GULFSTREAM_ADMIN_TOKEN` from `.env`, and create your account. Then make it the administrator:

```bash
docker compose exec gulfstream gulfstream admin grant you@example.com
```

Images for `linux/amd64` and `linux/arm64` are published as `ghcr.io/gulfstream-rs/gulfstream`. To run without Docker, see [Run from source](https://gulfstream-rs.github.io/gulfstream/guide/quick-start#run-from-source).

## Share ad revenue

![An ad plays, is billed after two seconds on screen, and the publisher is credited](docs/public/ads.svg)

Publishers apply, you approve them and create a campaign. The server picks a campaign for each viewer, bills the impression once it has really been seen, and splits the revenue: by default 55 % for the publisher, or any share you set per account. After a hold against invalid traffic, publishers request payouts, and you confirm the transfer.

[Ads and revenue share](https://gulfstream-rs.github.io/gulfstream/guide/monetization)

## Use the API

![Uploading a video with curl and polling until it is ready](docs/public/api.svg)

```bash
curl http://localhost:8080/api/v1/media \
  -H "Authorization: Bearer $KEY" \
  -H "Idempotency-Key: $(uuidgen)" \
  -F 'title=My first video' -F 'visibility=unlisted' \
  -F 'file=@video.mp4;type=video/mp4'
```

Your server describes all endpoints at `/openapi.yaml`. The [API guide](https://gulfstream-rs.github.io/gulfstream/reference/api) explains errors, retries and lists.

## Development

Rust 1.100.1 is installed by `rustup` automatically. You also need Node.js 22 or newer, FFmpeg and FFprobe.

```bash
make verify                                                   # everything CI checks
node scripts/smoke-test.mjs http://localhost:8080 video.mp4   # test a running server
cd docs && npm ci && npm run docs:dev                         # documentation
```

See [CONTRIBUTING.md](CONTRIBUTING.md), and [SECURITY.md](SECURITY.md) for reporting vulnerabilities.

## License

[MIT](https://github.com/gulfstream-rs/gulfstream/blob/main/LICENSE). FFmpeg in the Docker image has its own license; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
