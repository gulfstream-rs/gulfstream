# Processing

Work on videos is stored in the database, not in memory, so it survives restarts.

## Tasks

| `kind` | What it does |
| --- | --- |
| `remote_import` | downloads, checks and stores a linked file |
| `transcode` | creates the qualities and the still image |
| `delete` | removes the files of a deleted video |

| `status` | Meaning |
| --- | --- |
| `queued` | waits for a worker, or for `run_after` before the next attempt |
| `running` | a worker is on it |
| `succeeded` | done |
| `failed` | gave up; `error_message` says why |
| `cancelled` | the video was deleted meanwhile |

See them under **Processing** in the web interface, or with `GET /api/v1/jobs` and `GET /api/v1/media/{id}/jobs`.

## Qualities

Each `[[transcoding.profiles]]` block defines one quality: height, codecs, bitrates and frame rate. Qualities above the resolution of the source are left out, except that the source resolution itself is always covered. Vertical videos are measured by their short side, so a 1080 × 1920 clip is “1080p” too.

`transcoding.retain_original` keeps the uploaded file. Turn it off to save space once the qualities exist.

## Still image

With `transcoding.poster_enabled`, a frame at `poster_position_fraction` of the length becomes the picture in the library, in the player and in link previews.

## When it fails

Temporary problems are repeated after `jobs.retry_base_delay_seconds`, then twice as long, up to `jobs.maximum_attempts`. Files that are damaged or contain no video fail at once. `POST /api/v1/media/{id}/retry` starts over, for example after a change of the configuration.
