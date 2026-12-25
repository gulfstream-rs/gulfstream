# How it works

![A file goes to Gulfstream, becomes several qualities, and plays on websites, phones and links](/how-it-works.svg)

Gulfstream is one process: an HTTP server, background workers and a SQLite database next to a storage directory.

## The way of a video

1. **Upload.** The file is streamed to temporary storage, limited, hashed, checked against the quota and moved to its final place. An import from a link is stored as a job first and downloaded by a worker.
2. **Processing.** FFprobe reads the file. FFmpeg writes one stream per quality and a still image into a staging directory. The finished directory is published in one step, so a half-converted video is never visible.
3. **Playback.** Opening the player creates a signed playback session. The player switches between qualities as the connection changes.
4. **Measurement.** Player events and served bytes become daily totals. When ads are on, the server chooses the campaign, verifies the impression and credits the publisher.

## Parts of the code

| Module | Responsibility |
| --- | --- |
| `domain` | Values such as visibility, job status and campaign kind |
| `application` | Accounts, uploads, analytics, ads, payouts: the rules and their SQL |
| `infrastructure` | Database, storage, FFmpeg, geolocation, rate limits |
| `http` | Routes, authentication, response formats, the player and the web shell |
| `workers` | Job execution, retries, retention |
| `web/`, `templates/` | Browser interface and player, without a framework or a build step |

The Rust library exposes only the configuration types and the entry point of the server. Everything else is private and may change.

## What happens when something fails

- **The server stops.** Running jobs are interrupted, get their attempt back and continue after the restart.
- **The server crashes.** A job belongs to a worker only for `jobs.lease_seconds`. When nobody renews the lease, another worker takes over; the previous owner can no longer publish.
- **A step fails.** The job is repeated with growing delays, up to `jobs.maximum_attempts`. A damaged file fails at once, because repeating cannot help.
- **Too many requests.** Above `server.max_in_flight_requests` the server answers `503` with `Retry-After` at once. Requests that take longer than `server.request_timeout_seconds` end the same way.
- **A client repeats an upload.** With the same `Idempotency-Key` it receives the video created before.
