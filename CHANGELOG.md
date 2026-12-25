# Changelog

All notable changes to Gulfstream are documented here. Releases follow Semantic Versioning.

## 6.0.0 — 2026-12-25

Breaking changes (no upgrade from 5.x):

- The database schema changed. Start with a new database file; databases of 5.x are refused at startup.
- The API moved to `/api/v1` in the example configuration, and several responses changed. `/analytics/countries` became `/analytics/breakdown?dimension=country`.
- The configuration has new required settings, including the `[monetization]` section. Start from `config/gulfstream.example.toml` and check it with `gulfstream check-config`.
- Forwarded client addresses and countries are ignored unless the peer is listed in `protection.trusted_proxies`.
- Player templates use the markers `{{TITLE}}`, `{{HEAD_TAGS}}`, `{{HLS_SCRIPT}}` and `{{PLAYER_CONFIG_JSON}}`.

Added:

- **Ads and revenue share.** Campaigns with own video ads or VAST tags, pre-roll and mid-roll, budgets, targeting, frequency caps and weights. Impressions are billed after they were viewable, with caps against invalid traffic. Publishers have a balance with a hold, adjustments and payout requests.
- **Administration.** Administrator role, granted with `gulfstream admin grant EMAIL`; pages and endpoints for accounts, campaigns, payouts and totals of the server.
- **Analytics** by device, referrer and player besides country, and the most watched videos. Bots, link previews and the owner's own views are not counted. A replaced country database is picked up without a restart.
- **Still images** for the library, the player and link previews.
- `Idempotency-Key` for uploads and imports, `X-Request-Id` on every answer and in errors, `total_pages` in lists, password change, rate limits for the API and for sign-in attempts, request timeouts, and `503` with `Retry-After` under overload.
- Logo, favicon and animated diagrams; `scripts/smoke-test.mjs` checks a running server from outside.

Changed:

- New web interface, designed for phones first: tab bar, poster library, upload queue, charts, earnings and administration. It follows the theme of the device and runs under a strict content security policy.
- New player with ads, `ad-start` and `ad-end` events, and controls that adapt to its size.
- Rewritten documentation with a new home page.
- API keys are stored as keyed hashes, which makes authentication fast; passwords keep Argon2id.
- Unreadable files fail at once instead of being processed repeatedly. Interrupted jobs get their attempt back.
- Rust 1.100.1 and the latest versions of all dependencies, GitHub Actions and images; `chrono` was replaced by `jiff`.

Fixed:

- Qualities now cover the resolution of the source, and vertical or rotated videos are measured correctly.
- Watch time, completion and unique viewers can no longer be inflated by the browser.

## 5.0.1 — 2026-10-19

- Updated `rustls` to 0.23.46 (RUSTSEC-2026-0346, RUSTSEC-2026-0347, RUSTSEC-2026-0348, RUSTSEC-2026-0349).

## 5.0.0 — 2026-10-14

Breaking changes (no in-place upgrade from 4.x):

- The database schema is a single initial migration again. Databases created by 4.x are rejected at startup (modified migration checksum); start with a new database file.
- `[protection]`, `[embed]`, and `[geolocation]`, `routes.embed`, `routes.oembed`, `analytics.qualified_view_seconds`, and `analytics.qualified_view_minimum_fraction` are required configuration. Start from `config/gulfstream.example.toml`.
- Protection defaults now follow the recommended values: originals are paced at 2.5 MB/s after a 16 MB burst, cross-site media requests are rejected, and viewers no longer receive the original file once HLS renditions exist.
- The player template must contain the `{{FALLBACK_URL_JSON}}`, `{{SITE_NAME}}`, `{{PLAYER_OPTIONS_JSON}}`, and `{{HEAD_LINKS}}` markers.
- The watch page now sends `Content-Security-Policy: frame-ancestors 'self'`; use the embed route to show videos on other sites.

Changes:

- Redesigned the management interface: dark theme by default with a persisted light theme, desktop sidebar, tablet icon rail, mobile bottom tab bar, global media search, account menu, collapsible filters, recent uploads, and cancellable uploads.
- Added an inline player preview, temporary signed links for private media, share-link copying, and automatic status refresh while media is processing.
- Redesigned the watch page player with custom accessible controls, quality and speed selection, keyboard and touch gestures, picture-in-picture, fullscreen, buffering and error states, hls.js error recovery, and automatic fallback to the original file.
- Fixed reloading a private watch page after token redemption, watch links failing with extra query parameters, and dashboard playback depending on `server.public_base_url`.
- Web interface assets are now served with `Cache-Control: no-cache`, so browsers revalidate them instead of mixing stale and updated JavaScript modules after an upgrade.
- Introduced auto-escaping HTML templating in the browser code and JSON escaping for inline-script values on the server; single-pass template substitution prevents marker injection through media metadata.
- Split `util` and HTTP playback modules into focused submodules and extended web validation to icons and the player template.
- Added third-party embedding: a chromeless `/embed/{id}` player (public and unlisted media) with `autoplay`, `muted`, `loop`, and `start` options, `frame-ancestors` control through `embed.allowed_origins`, a `postMessage` API, an oEmbed provider (`/oembed`) with discovery links, and an embed-code builder on the media page. Analytics events from embeds are authorized by a signed session token, so they work without third-party cookies.
- Improved the player: share dialog (link at current time and embed code), title bar in embeds and full screen, "Tap to unmute" for muted autoplay, resume position with "Start over", end screen, `?t=` start offsets on watch links, and canonical, Open Graph, and `noindex` metadata.
- Added playback protection (`[protection]`): per-client stream request and session rate limits with `429 Retry-After`, concurrent-stream limits, per-response pacing for segments and originals after an initial burst, a global egress cap, cross-site hotlink blocking, an option to withhold originals from viewers when HLS exists, and trusted proxy client-address resolution.
- Added country analytics from a trusted CDN header or a MaxMind DB country database (DB-IP Lite, GeoLite2, IPinfo Lite), `GET /analytics/countries`, and a top-countries report.
- Added qualified views (server-measured watch time ≥ `analytics.qualified_view_seconds` or a fraction of short videos, once per viewer, media, and day) as the monetization unit, reported in all analytics totals.
- Redesigned dashboard and analytics metrics with count-aware grids that never leave a single card on a row, a views chart on the dashboard, and human-readable watch time.
- Added `maxminddb` 0.32.0; updated `h2` to 0.4.20 and `rustls` to 0.23.45 (RUSTSEC-2026-0258, RUSTSEC-2026-0285) and replaced the yanked `chacha20` 0.10.1 with 0.10.2.

## 4.0.1 — 2026-08-08

- Updated `base64` to 0.23.0 and `toml` to 1.1.4+spec-1.1.0.
- Updated GitHub Actions: `actions/checkout` to v7, `actions/configure-pages` to v6, `actions/deploy-pages` to v5, and `docker/login-action` to v4.6.0.

## 4.0.0 — 2026-08-06

- Reorganized backend code into private domain, application, infrastructure, HTTP, worker, presentation, and runtime boundaries.
- Reduced the public Rust API to configuration loading and the documented server runtime entry point.
- Added typed media/job states and shared pagination contracts and normalization.
- Rebuilt the management interface with responsive navigation, drag-and-drop upload progress, configurable pagination, automatic refresh, status breakdowns, analytics charts, accessible feedback, and safe destructive actions.
- Added locale, time-zone, brand-color, refresh-interval, and page-size presentation configuration with startup validation.
- Added deterministic crate include rules, docs.rs metadata, rustfmt policy, cargo-deny policy, contributor guidance, pull-request and issue templates, and stronger CI/release gates.
- Expanded architecture, dashboard, configuration, contributor, and release documentation.

## 3.0.0 — 2026-08-06

- Added configurable account registration, password authentication, browser sessions, CSRF protection, and revocable API keys.
- Added direct uploads, protected remote imports, durable processing jobs, FFprobe inspection, and adaptive HLS generation through FFmpeg.
- Added public, unlisted, and private playback with signed authorization, byte-range delivery, and real persisted analytics.
- Added the browser application for registration, login, dashboard, uploads, media management, processing, analytics, and account management.
- Added the OpenAPI 3.1 contract, VitePress documentation, Docker deployment, CI, documentation publishing, crates.io publishing, and dependency updates.
