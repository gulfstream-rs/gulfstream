# Ads and revenue share

Your server can show video ads and share the revenue with the publishers whose videos carry them. Nothing appears to viewers until you create a campaign.

![An ad plays, is billed after two seconds on screen, and the publisher is credited](/ads.svg)

## Start earning

1. **Check the program.** The `[monetization]` section sets the currency, the publisher share (`default_revenue_share_bps = 5500` is 55 %), the hold and the smallest payout.
2. **Approve publishers.** They apply under **Earnings**. You approve them under **Administration → Accounts**, or let `auto_approve` do it. An account can have its own share.
3. **Create a campaign** under **Administration → Campaigns**.

## Campaigns

| Type | You enter | Use it when |
| --- | --- | --- |
| Own video ad | address of an MP4 file and the page a click opens | you sell ads yourself |
| Ad network | address of a VAST tag | a network fills the space |

For both you set the price per 1,000 views (CPM), a total and a daily budget, countries, devices, a limit per viewer and day, the time until the ad can be skipped, a period and the placement: before the video, during it, or both. Among the campaigns that fit, one is drawn at random according to its weight.

Breaks during the video come after every `mid_roll_interval_seconds` of watched time. Videos shorter than `minimum_media_seconds` never show ads, and publishers can turn them off for single videos.

### VAST tags

The player understands linear MP4 ads of VAST 2 to 4, including wrappers, tracking, clicks and skip offsets. In the address, `[CACHEBUSTING]`, `[TIMESTAMP]` and `[PAGEURL]` are filled in. The network has to allow requests from your site through CORS. Interactive formats (VPAID, SIMID) are not supported.

The server cannot know what a network pays for a single view. It uses the CPM of the campaign. Compare it with the statement of the network and correct differences with an adjustment.

## What is billed

An impression counts once, after the ad has been visible for `viewable_seconds`: two seconds by default, as the IAB and MRC recommend for video. The server checks the time itself; an earlier message from the browser is ignored.

Not billed are:

- ads shown to signed-in owners in their own videos, and to bots;
- impressions above the daily limits per viewer and per network (`maximum_billable_impressions_per_…`);
- ads that failed or were closed too early;
- impressions beyond the budget.

If an ad does not load within `ad_load_timeout_seconds`, the video simply starts.

## From view to payout

![Advertisers pay 100 dollars; publisher and server owner share it](/revenue.svg)

The share is fixed at the moment of the impression. Later changes affect only new ones.

| Balance | Meaning |
| --- | --- |
| On hold | earned during the last `hold_days`; time to find invalid traffic |
| Available | can be paid out from `minimum_payout_micros` |
| Requested | reserved by an open request |
| Paid | confirmed by you |

Publishers request payouts themselves. **Gulfstream does not move money.** Transfer the amount with your bank or payment service, then mark the request as paid and enter the reference. Rejecting it returns the amount to the balance.

With **Adjust balance** you correct an account, for example after fraud. The publisher sees the amount and the reason.

## With the API

Amounts are whole millionths of the currency: `1000000` is 1.00.

```bash
curl "$URL/api/v1/admin/campaigns" \
  -H "Authorization: Bearer $ADMIN_KEY" -H 'Content-Type: application/json' \
  -d '{
    "name": "Spring launch", "advertiser": "Example Brand",
    "kind": "direct", "status": "active", "placements": ["pre_roll"],
    "creative_url": "https://cdn.example.com/ad.mp4", "click_url": "https://example.com",
    "cpm_micros": 12500000, "budget_micros": 500000000,
    "countries": ["DE", "AT"], "skip_after_seconds": 5
  }'

curl "$URL/api/v1/monetization/earnings?from=2026-12-01" -H "Authorization: Bearer $KEY"
```

::: tip Before you start
Ads need the consent of viewers in many countries, and paying publishers has tax consequences. Add your rules as `terms_url`; publishers accept them when they apply.
:::
