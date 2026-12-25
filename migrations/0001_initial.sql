PRAGMA foreign_keys = ON;

CREATE TABLE accounts (
    id TEXT PRIMARY KEY NOT NULL,
    email TEXT NOT NULL UNIQUE COLLATE NOCASE,
    display_name TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT 'member' CHECK (role IN ('member', 'admin')),
    status TEXT NOT NULL CHECK (status IN ('active', 'suspended')),
    storage_quota_bytes INTEGER NOT NULL CHECK (storage_quota_bytes > 0),
    monetization_status TEXT NOT NULL DEFAULT 'disabled'
        CHECK (monetization_status IN ('disabled', 'pending', 'approved', 'rejected')),
    -- Publisher share in basis points; NULL uses the configured default.
    revenue_share_bps INTEGER CHECK (revenue_share_bps BETWEEN 0 AND 10000),
    payout_method TEXT,
    payout_details TEXT,
    terms_accepted_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE api_keys (
    id TEXT PRIMARY KEY NOT NULL,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    key_id TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    -- Keyed HMAC-SHA-256 of a 256-bit random secret.
    secret_hash TEXT NOT NULL,
    created_at TEXT NOT NULL,
    last_used_at TEXT,
    revoked_at TEXT
);
CREATE INDEX api_keys_account_id_idx ON api_keys(account_id);

CREATE TABLE browser_sessions (
    id TEXT PRIMARY KEY NOT NULL,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL,
    last_used_at TEXT NOT NULL,
    expires_at TEXT NOT NULL
);
CREATE INDEX browser_sessions_account_idx ON browser_sessions(account_id, created_at DESC);
CREATE INDEX browser_sessions_expiry_idx ON browser_sessions(expires_at);

CREATE TABLE media_files (
    id TEXT PRIMARY KEY NOT NULL,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    source_filename TEXT NOT NULL,
    original_object_key TEXT,
    source_url TEXT,
    source_mime_type TEXT,
    source_size_bytes INTEGER NOT NULL DEFAULT 0 CHECK (source_size_bytes >= 0),
    storage_bytes INTEGER NOT NULL DEFAULT 0 CHECK (storage_bytes >= 0),
    sha256 TEXT,
    title TEXT NOT NULL,
    description TEXT NOT NULL,
    visibility TEXT NOT NULL CHECK (visibility IN ('private', 'public', 'unlisted')),
    status TEXT NOT NULL CHECK (status IN ('importing', 'queued', 'processing', 'ready', 'failed', 'deleting', 'deleted')),
    duration_ms INTEGER,
    width INTEGER,
    height INTEGER,
    video_codec TEXT,
    audio_codec TEXT,
    error_message TEXT,
    poster_object_key TEXT,
    ads_enabled INTEGER NOT NULL DEFAULT 1 CHECK (ads_enabled IN (0, 1)),
    -- Client-supplied key that makes creation safe to retry.
    idempotency_key TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    published_at TEXT,
    deleted_at TEXT
);
CREATE UNIQUE INDEX media_files_idempotency_idx ON media_files(account_id, idempotency_key)
WHERE idempotency_key IS NOT NULL;
CREATE INDEX media_files_account_created_idx ON media_files(account_id, created_at DESC);
CREATE INDEX media_files_account_status_idx ON media_files(account_id, status);

CREATE TABLE media_variants (
    id TEXT PRIMARY KEY NOT NULL,
    media_id TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    width INTEGER NOT NULL CHECK (width > 0),
    height INTEGER NOT NULL CHECK (height > 0),
    bandwidth_bps INTEGER NOT NULL CHECK (bandwidth_bps > 0),
    codecs TEXT NOT NULL,
    playlist_object_key TEXT NOT NULL,
    storage_bytes INTEGER NOT NULL CHECK (storage_bytes >= 0),
    created_at TEXT NOT NULL,
    UNIQUE(media_id, name)
);
CREATE INDEX media_variants_media_id_idx ON media_variants(media_id);

CREATE TABLE media_jobs (
    id TEXT PRIMARY KEY NOT NULL,
    media_id TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('remote_import', 'transcode', 'delete')),
    status TEXT NOT NULL CHECK (status IN ('queued', 'running', 'succeeded', 'failed', 'cancelled')),
    payload_json TEXT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    maximum_attempts INTEGER NOT NULL CHECK (maximum_attempts > 0),
    run_after TEXT NOT NULL,
    locked_at TEXT,
    locked_by TEXT,
    error_message TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX media_jobs_claim_idx ON media_jobs(status, run_after, created_at);
CREATE INDEX media_jobs_media_id_idx ON media_jobs(media_id, created_at DESC);
CREATE UNIQUE INDEX media_jobs_active_kind_idx ON media_jobs(media_id, kind)
WHERE status IN ('queued', 'running');

CREATE TABLE playback_sessions (
    id TEXT PRIMARY KEY NOT NULL,
    media_id TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    viewer_hash TEXT NOT NULL,
    started_at TEXT NOT NULL,
    last_event_at TEXT NOT NULL,
    play_started_at TEXT,
    completed_at TEXT,
    last_position_ms INTEGER NOT NULL DEFAULT 0 CHECK (last_position_ms >= 0),
    watched_ms INTEGER NOT NULL DEFAULT 0 CHECK (watched_ms >= 0),
    bytes_served INTEGER NOT NULL DEFAULT 0 CHECK (bytes_served >= 0),
    -- ISO 3166-1 alpha-2 code; 'ZZ' when unknown. IP addresses are never stored.
    country_code TEXT NOT NULL DEFAULT 'ZZ',
    surface TEXT NOT NULL DEFAULT 'watch' CHECK (surface IN ('watch', 'embed')),
    device TEXT NOT NULL DEFAULT 'unknown'
        CHECK (device IN ('desktop', 'mobile', 'tablet', 'tv', 'unknown')),
    -- Referring host, 'direct' or 'internal'; never a full URL.
    referrer TEXT NOT NULL DEFAULT 'direct',
    -- Set once the session reaches the qualified (monetizable) watch threshold.
    qualified_at TEXT
);
CREATE INDEX playback_sessions_media_started_idx ON playback_sessions(media_id, started_at DESC);
CREATE INDEX playback_sessions_last_event_idx ON playback_sessions(last_event_at);

CREATE TABLE analytics_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    media_id TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    session_id TEXT REFERENCES playback_sessions(id) ON DELETE SET NULL,
    kind TEXT NOT NULL CHECK (kind IN ('view', 'play', 'pause', 'seek', 'heartbeat', 'ended', 'bytes_served')),
    position_ms INTEGER,
    watched_delta_ms INTEGER NOT NULL DEFAULT 0 CHECK (watched_delta_ms >= 0),
    bytes INTEGER NOT NULL DEFAULT 0 CHECK (bytes >= 0),
    occurred_at TEXT NOT NULL
);
CREATE INDEX analytics_events_account_time_idx ON analytics_events(account_id, occurred_at);
CREATE INDEX analytics_events_media_time_idx ON analytics_events(media_id, occurred_at);
CREATE INDEX analytics_events_time_idx ON analytics_events(occurred_at);

CREATE TABLE daily_viewers (
    day TEXT NOT NULL,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    media_id TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    viewer_hash TEXT NOT NULL,
    PRIMARY KEY(day, media_id, viewer_hash)
);
CREATE INDEX daily_viewers_account_day_idx ON daily_viewers(account_id, day);

CREATE TABLE daily_stats (
    day TEXT NOT NULL,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    media_id TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    views INTEGER NOT NULL DEFAULT 0 CHECK (views >= 0),
    unique_viewers INTEGER NOT NULL DEFAULT 0 CHECK (unique_viewers >= 0),
    play_starts INTEGER NOT NULL DEFAULT 0 CHECK (play_starts >= 0),
    completed_views INTEGER NOT NULL DEFAULT 0 CHECK (completed_views >= 0),
    watch_time_ms INTEGER NOT NULL DEFAULT 0 CHECK (watch_time_ms >= 0),
    bytes_served INTEGER NOT NULL DEFAULT 0 CHECK (bytes_served >= 0),
    qualified_views INTEGER NOT NULL DEFAULT 0 CHECK (qualified_views >= 0),
    PRIMARY KEY(day, media_id)
);
CREATE INDEX daily_stats_account_day_idx ON daily_stats(account_id, day);

-- At most one qualified view per viewer, media and day: refreshing the page
-- does not multiply monetizable views.
CREATE TABLE daily_qualified_viewers (
    day TEXT NOT NULL,
    media_id TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    viewer_hash TEXT NOT NULL,
    PRIMARY KEY(day, media_id, viewer_hash)
);

-- One row per media, day and value of a dimension (country, device, ...).
CREATE TABLE daily_breakdown_stats (
    day TEXT NOT NULL,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    media_id TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    dimension TEXT NOT NULL CHECK (dimension IN ('country', 'device', 'referrer', 'surface')),
    value TEXT NOT NULL,
    views INTEGER NOT NULL DEFAULT 0 CHECK (views >= 0),
    qualified_views INTEGER NOT NULL DEFAULT 0 CHECK (qualified_views >= 0),
    watch_time_ms INTEGER NOT NULL DEFAULT 0 CHECK (watch_time_ms >= 0),
    PRIMARY KEY(day, media_id, dimension, value)
);
CREATE INDEX daily_breakdown_stats_account_idx ON daily_breakdown_stats(account_id, dimension, day);

-- Monetization ---------------------------------------------------------------
-- Amounts are integer micros (millionths) of the configured currency. Rows
-- that explain money owed are never removed by a cascade.
CREATE TABLE ad_campaigns (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    advertiser TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('direct', 'vast')),
    status TEXT NOT NULL CHECK (status IN ('active', 'paused', 'archived')),
    -- JSON arrays; an empty targeting list matches everything.
    placements_json TEXT NOT NULL,
    countries_json TEXT NOT NULL,
    devices_json TEXT NOT NULL,
    creative_url TEXT,
    click_url TEXT,
    vast_url TEXT,
    cpm_micros INTEGER NOT NULL CHECK (cpm_micros >= 0),
    budget_micros INTEGER CHECK (budget_micros > 0),
    daily_budget_micros INTEGER CHECK (daily_budget_micros > 0),
    spent_micros INTEGER NOT NULL DEFAULT 0 CHECK (spent_micros >= 0),
    frequency_cap_per_day INTEGER CHECK (frequency_cap_per_day > 0),
    skip_after_seconds INTEGER CHECK (skip_after_seconds >= 0),
    weight INTEGER NOT NULL CHECK (weight > 0),
    starts_at TEXT,
    ends_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    CHECK ((kind = 'direct' AND creative_url IS NOT NULL) OR (kind = 'vast' AND vast_url IS NOT NULL))
);
CREATE INDEX ad_campaigns_status_idx ON ad_campaigns(status, created_at DESC);

CREATE TABLE ad_impressions (
    id TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES ad_campaigns(id) ON DELETE RESTRICT,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE RESTRICT,
    media_id TEXT NOT NULL REFERENCES media_files(id) ON DELETE RESTRICT,
    session_id TEXT REFERENCES playback_sessions(id) ON DELETE SET NULL,
    viewer_hash TEXT NOT NULL,
    -- Daily-rotating keyed hash of the client network, for abuse limits only.
    network_hash TEXT NOT NULL,
    placement TEXT NOT NULL CHECK (placement IN ('pre_roll', 'mid_roll')),
    country_code TEXT NOT NULL,
    -- Terms captured when the ad was selected.
    cpm_micros INTEGER NOT NULL CHECK (cpm_micros >= 0),
    share_bps INTEGER NOT NULL CHECK (share_bps BETWEEN 0 AND 10000),
    gross_micros INTEGER NOT NULL DEFAULT 0 CHECK (gross_micros >= 0),
    publisher_micros INTEGER NOT NULL DEFAULT 0 CHECK (publisher_micros BETWEEN 0 AND gross_micros),
    requested_at TEXT NOT NULL,
    started_at TEXT,
    viewed_at TEXT,
    first_quartile_at TEXT,
    midpoint_at TEXT,
    third_quartile_at TEXT,
    completed_at TEXT,
    skipped_at TEXT,
    clicked_at TEXT,
    failed_at TEXT
);
CREATE INDEX ad_impressions_session_idx ON ad_impressions(session_id);
CREATE INDEX ad_impressions_viewer_idx ON ad_impressions(viewer_hash, requested_at);
CREATE INDEX ad_impressions_network_idx ON ad_impressions(network_hash, viewed_at);
CREATE INDEX ad_impressions_requested_idx ON ad_impressions(requested_at);

-- The permanent accounting record behind balances and reports.
CREATE TABLE daily_ad_stats (
    day TEXT NOT NULL,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE RESTRICT,
    media_id TEXT NOT NULL REFERENCES media_files(id) ON DELETE RESTRICT,
    campaign_id TEXT NOT NULL REFERENCES ad_campaigns(id) ON DELETE RESTRICT,
    country_code TEXT NOT NULL,
    starts INTEGER NOT NULL DEFAULT 0 CHECK (starts >= 0),
    impressions INTEGER NOT NULL DEFAULT 0 CHECK (impressions >= 0),
    completes INTEGER NOT NULL DEFAULT 0 CHECK (completes >= 0),
    skips INTEGER NOT NULL DEFAULT 0 CHECK (skips >= 0),
    clicks INTEGER NOT NULL DEFAULT 0 CHECK (clicks >= 0),
    errors INTEGER NOT NULL DEFAULT 0 CHECK (errors >= 0),
    gross_micros INTEGER NOT NULL DEFAULT 0 CHECK (gross_micros >= 0),
    publisher_micros INTEGER NOT NULL DEFAULT 0 CHECK (publisher_micros >= 0),
    PRIMARY KEY(day, media_id, campaign_id, country_code)
);
CREATE INDEX daily_ad_stats_account_day_idx ON daily_ad_stats(account_id, day);
CREATE INDEX daily_ad_stats_campaign_day_idx ON daily_ad_stats(campaign_id, day);

CREATE TABLE account_adjustments (
    id TEXT PRIMARY KEY NOT NULL,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE RESTRICT,
    amount_micros INTEGER NOT NULL CHECK (amount_micros != 0),
    reason TEXT NOT NULL,
    created_by TEXT NOT NULL REFERENCES accounts(id) ON DELETE RESTRICT,
    created_at TEXT NOT NULL
);
CREATE INDEX account_adjustments_account_idx ON account_adjustments(account_id, created_at DESC);

CREATE TABLE payouts (
    id TEXT PRIMARY KEY NOT NULL,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE RESTRICT,
    amount_micros INTEGER NOT NULL CHECK (amount_micros > 0),
    currency TEXT NOT NULL,
    method TEXT NOT NULL,
    details TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('requested', 'paid', 'rejected')),
    reference TEXT,
    note TEXT,
    requested_at TEXT NOT NULL,
    resolved_at TEXT,
    resolved_by TEXT REFERENCES accounts(id) ON DELETE RESTRICT
);
CREATE INDEX payouts_account_idx ON payouts(account_id, requested_at DESC);
CREATE INDEX payouts_status_idx ON payouts(status, requested_at);
CREATE UNIQUE INDEX payouts_one_open_idx ON payouts(account_id) WHERE status = 'requested';
