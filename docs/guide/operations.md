# Operations

## Health

| Route | Use it for |
| --- | --- |
| `/health/live` | restart the process when it no longer answers |
| `/health/ready` | send traffic only while database, storage and FFmpeg work |

`/health/ready` answers `503` and names the failing check. Overload does not affect it, so a busy server is not mistaken for a broken one.

## Stop and update

On `SIGTERM` the server stops accepting requests, finishes open ones within `server.shutdown_grace_seconds`, stores collected statistics and hands running jobs back to the queue. Give the container at least that much time.

Before an update, make a backup and read the [changelog](https://github.com/gulfstream-rs/gulfstream/blob/main/CHANGELOG.md). `gulfstream check-config` tells you whether your configuration fits the new version.

## Backup

Save the database and the storage directory together:

```bash
sqlite3 data/gulfstream.db "VACUUM INTO 'backup/gulfstream.db'"
rsync -a --delete data/storage/ backup/storage/
```

Keep the secrets too. Without the password pepper nobody can sign in, and without the API key pepper no key works.

## Logs

`observability.log_filter` sets the detail, `json_logs` the format. Every request has an ID, returned as `X-Request-Id` and in error answers. Search the log for it when somebody reports a problem. Query strings are not logged, because they may contain tokens.

## Growth

One process serves many viewers: most of the work is reading files. In this order:

1. Put a CDN in front of `/stream`.
2. Raise `jobs.worker_count` when uploads wait too long and processors are idle.
3. Move the storage directory to a larger volume.

SQLite and the storage directory belong to one server. Do not start two processes on the same data.
