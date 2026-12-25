---
layout: home
title: Self-hosted video server
---

<div class="home">

<div class="home-hero">

![](/logo.svg)

# Your own video platform

Gulfstream turns uploads into fast adaptive streams, plays them anywhere, shows who watched, and shares ad revenue with the people who made them. One Rust server, one configuration file, your hardware.

<div class="home-actions">

[Quick start](/guide/quick-start) [API reference](/reference/api)

</div>
</div>

<div class="home-wide">

![A file goes to Gulfstream, becomes several qualities, and plays on websites, phones and links](/how-it-works.svg)

</div>

<div class="home-row">
<div>

## Ads that pay the publisher

Sell video ads yourself or connect a network with a VAST tag. The server picks the campaign, bills an impression only after the viewer has really seen it, and credits the publisher at once.

[Set up ads and revenue share](/guide/monetization)

</div>
<div>

![An ad plays, is billed after two seconds on screen, and the publisher is credited](/ads.svg)

</div>
</div>

<div class="home-row is-flipped">
<div>

## An API that forgives

Uploads carry an idempotency key, so a retry never creates a second video. Errors have one shape with a stable code and a request ID. Overload answers with `Retry-After` instead of hanging.

[Read the API guide](/reference/api)

</div>
<div>

![Uploading a video with curl and polling until it is ready](/api.svg)

</div>
</div>

<div class="home-row">
<div>

## Made for a phone first

Upload, publish, read the numbers and pay publishers from the couch. The interface follows the light or dark theme of the device and talks to the same public API as your own code.

[Tour the web interface](/guide/web-interface)

</div>
<div class="home-shot">

![Dashboard with views, earnings and recent videos](/dashboard.png)

</div>
</div>

<div class="home-row is-flipped">
<div>

## Numbers you can invoice

Views need a real play. Watch time is measured by the server. Countries come from a local database or your CDN, bots and your own previews are left out, and IP addresses are never stored.

[How counting works](/guide/analytics)

</div>
<div>

![Advertisers pay 100 dollars; publisher and server owner share it](/revenue.svg)

</div>
</div>

<div class="home-row">
<div>

## Running in five minutes

You need Docker. FFmpeg, the database and the web interface are included.

[Full instructions](/guide/quick-start)

</div>
<div>

```bash
git clone https://github.com/gulfstream-rs/gulfstream.git
cd gulfstream
cp config/gulfstream.example.toml config/gulfstream.toml
./scripts/generate-secrets.sh > .env
docker compose up --build
```

</div>
</div>

</div>
