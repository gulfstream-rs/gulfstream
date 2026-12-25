# Playback protection

Whatever a browser can play, a determined person can record. These settings make bulk downloads and hotlinking unattractive, keep one client from using up the line, and keep the numbers honest. They live in the `[protection]` section; `0` turns a limit off.

| Setting | Effect |
| --- | --- |
| `api_requests_per_second`, `api_request_burst` | requests to the API per client |
| `auth_attempts_per_minute` | sign-in and registration attempts per client |
| `stream_requests_per_second`, `stream_request_burst` | playlists, segments and ranges per client; normal playback stays far below |
| `sessions_per_minute` | players opened per client |
| `max_concurrent_streams_per_client` | downloads at the same time |
| `segment_bytes_per_second`, `source_bytes_per_second` | speed of one response after a fast start (`…_burst_bytes`) |
| `global_bytes_per_second` | speed of all video traffic together |
| `block_cross_site_requests` | other sites cannot play your streams outside the embedded player |
| `expose_original_with_hls` | whether viewers may load the uploaded file; owners always can |

A client that exceeds a limit receives `429` with `Retry-After`.

## Behind a proxy or CDN

Limits, countries and ad caps depend on the address of the visitor. Tell the server which peers may report it:

```toml
[protection]
trusted_proxies = ["10.0.0.0/8"]
client_ip_header = "x-forwarded-for"
```

The header is ignored when the connection comes from anywhere else, so it cannot be forged. IPv6 clients are grouped by their /64 network. Limits are kept in memory of the process.

## Choose a speed limit

Start from the bitrate of the best quality. For 6 Mbit/s (750 kB/s):

- `segment_bytes_per_second = 3000000`, four times the bitrate, still lets the player change to a better quality;
- `source_bytes_per_second = 2500000` with a burst of `16000000` plays originals smoothly but slows down saving them;
- `global_bytes_per_second` at 80 % of your line keeps the interface responsive.

## At the edge

Let a CDN cache `/stream`. Segments never change and carry a long cache lifetime by default. For premium content, add DRM through a packager and license service; that is outside the scope of Gulfstream.
