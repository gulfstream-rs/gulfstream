# Player and embedding

## Watch page

Every video has a page at `/watch/{id}`. The player works with touch, mouse and keyboard, follows the light or dark theme of the device and remembers where a viewer stopped.

| Key | Action |
| --- | --- |
| <kbd>Space</kbd> <kbd>K</kbd> | play or pause |
| <kbd>←</kbd> <kbd>→</kbd> | 5 seconds back or forward |
| <kbd>J</kbd> <kbd>L</kbd> | 10 seconds back or forward |
| <kbd>↑</kbd> <kbd>↓</kbd> <kbd>M</kbd> | volume, mute |
| <kbd>0</kbd>–<kbd>9</kbd> | jump to a tenth of the video |
| <kbd><</kbd> <kbd>></kbd> | speed |
| <kbd>F</kbd> | full screen |

On touch screens, tap twice on the left or right side to skip. Add `?t=90` (or `1m30s`, `1:30`) to a link to start later.

## Embed

Copy the code from **Share** in the web interface or in the player:

```html
<iframe src="https://video.example.com/embed/VIDEO_ID"
  title="My video" style="width:100%;aspect-ratio:16/9;border:0"
  allow="autoplay; fullscreen; picture-in-picture"
  allowfullscreen loading="lazy"></iframe>
```

| Parameter | Effect |
| --- | --- |
| `autoplay=1` | starts by itself, muted, because browsers require it |
| `muted=1`, `muted=0` | starts without or with sound |
| `loop=1` | repeats |
| `start=90` | starts at this position |

`embed.allowed_origins` limits which sites may show the player. Analytics and ads work without third-party cookies: every player carries a signed session.

WordPress, Ghost, Notion and other tools that support oEmbed turn a pasted watch link into a player on their own, using `/oembed`.

## Control the player from your page

```js
const player = document.querySelector('iframe').contentWindow;
player.postMessage({ type: 'gulfstream:command', command: 'seek', value: 42 }, 'https://video.example.com');

window.addEventListener('message', (event) => {
  if (event.origin !== 'https://video.example.com' || event.data?.type !== 'gulfstream:event') return;
  console.log(event.data.event, event.data.currentTime);
});
```

Commands: `play`, `pause`, `mute`, `unmute` and `seek` with a `value` in seconds.

Events: `ready`, `play`, `pause`, `seeked`, `volumechange`, `ended`, `timeupdate` (once per second), `ad-start` and `ad-end`. Each carries `currentTime`, `duration`, `muted` and `paused`.

## Private videos

Create a temporary link in **Share**, or with the API:

```bash
curl -X POST "$URL/api/v1/media/$ID/playback-tokens" -H "Authorization: Bearer $KEY"
```

`watch_url` works for `security.playback_token_ttl_seconds`. Opening it exchanges the token for a cookie limited to this video and removes it from the address. The viewer can then watch for `security.playback_session_ttl_seconds`. Signed-in owners open their private videos directly.

## Change the player

The page comes from `player.template_path` and must contain these markers, checked at startup:

| Marker | Content |
| --- | --- |
| <code v-pre>{{TITLE}}</code> | title of the video |
| <code v-pre>{{HEAD_TAGS}}</code> | canonical link, link preview, oEmbed discovery |
| <code v-pre>{{HLS_SCRIPT}}</code> | script tag of hls.js, or nothing |
| <code v-pre>{{PLAYER_CONFIG_JSON}}</code> | everything the script needs: stream, poster, session, ads, options |

Optional: <code v-pre>{{DESCRIPTION}}</code>, <code v-pre>{{SITE_NAME}}</code> and <code v-pre>{{BRAND_COLOR}}</code>.

`player.hls_javascript_url` loads hls.js, protected by its integrity hash. Browsers that play HLS themselves do not need it. To avoid the third-party request, host the file yourself and change both settings.
