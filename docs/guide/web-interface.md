# Web interface

![Dashboard with views, earnings and recent videos](/dashboard.png)

Everything is available on a phone: the main sections are in a bar at the bottom, the rest under **More**. On large screens the same entries form a sidebar. Colors follow the light or dark theme of the device; choose another one under **Account → Appearance**.

| Section | What you do there |
| --- | --- |
| Home | see views, earnings, storage and the latest videos |
| Library | search and filter videos |
| Upload | send several files one after another, or import from a link |
| Video | preview, edit, share, embed, statistics, processing history |
| Analytics | compare periods; countries, devices, sources and top videos |
| Earnings | join the ad program, see revenue, request payouts |
| Processing | follow conversions |
| Account | name, password, API keys, theme |

Administrators also have:

| Section | What you do there |
| --- | --- |
| Overview | totals of the whole server, ad revenue and your part of it |
| Accounts | approve publishers, set shares and storage, suspend, adjust balances |
| Campaigns | create and pause ads |
| Payouts | confirm or reject requests |

## Your brand

```toml
[web]
site_name = "Tidewater"
tagline = "Films from the coast"
brand_color = "#0b7d88"
date_locale = "en-US"
time_zone = "Europe/Berlin"
```

Name and color also apply to the player. Text on the color turns black or white by itself, whichever is easier to read. `web.enabled = false` leaves only the API and the player.

## Change more

The interface consists of plain files, with no build step:

```text
web/
├── shell.html         page frame, logo and icons
└── assets/
    ├── boot.js        theme and brand color before the first paint
    ├── app.js         start and list of pages
    ├── core/          API client, templates, formatting, navigation
    ├── components/    charts, dialogs, tables, forms
    ├── pages/         one module per page
    └── styles/        colors and layout
```

It uses only the public [API](/reference/api). A strict content security policy forbids inline scripts and styles. `make web` checks syntax, imports, icons and endpoints; the server checks the required markers of the templates at startup.
