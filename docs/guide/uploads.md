# Uploads and imports

## Upload a file

Send a multipart form to `POST /api/v1/media` with one `file`. `title`, `description` and `visibility` are optional.

```bash
curl "$URL/api/v1/media" \
  -H "Authorization: Bearer $KEY" \
  -H "Idempotency-Key: 5f0c1f1e-…" \
  -F 'title=Product trailer' \
  -F 'visibility=unlisted' \
  -F 'file=@trailer.mp4;type=video/mp4'
```

The answer is `202 Accepted`. `Location` points to the new video; request it until `status` is `ready` or `failed`.

The file is never held in memory. Its size, name and type are limited by the [`uploads`](/reference/configuration) settings, and the account quota is reserved in the same transaction that creates the video.

## Repeat safely

Networks fail in the middle of large uploads. Create one random `Idempotency-Key` per video and send it with every attempt: if the first attempt did arrive, you get that video back instead of a second one. The web interface does the same.

## Import from a link

```bash
curl "$URL/api/v1/media/imports" \
  -H "Authorization: Bearer $KEY" \
  -H 'Content-Type: application/json' \
  -d '{"url": "https://media.example.com/trailer.mp4", "title": "Product trailer"}'
```

The server downloads the file in the background, and `status` starts with `importing`. To keep imports from reaching your internal network, addresses are resolved and checked for every request and redirect; private, loopback and link-local destinations are refused unless `remote_imports.allow_private_networks` is on.

## Who can watch

| Visibility | Watch page | Embedding |
| --- | --- | --- |
| `private` | the owner, or anyone with a [temporary link](/guide/playback#private-videos) | no |
| `unlisted` | anyone who knows the address; hidden from search engines | yes |
| `public` | everyone | yes |

## Delete

`DELETE /api/v1/media/{id}` hides the video at once and removes its files in the background. Set `storage.preserve_deleted_media` to move them to the trash directory instead. Earnings and statistics stay in the reports.
