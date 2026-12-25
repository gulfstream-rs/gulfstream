use serde::Serialize;

string_enum! {
    /// Attribute by which views can be broken down.
    pub enum BreakdownDimension {
        Country => "country",
        Device => "device",
        Referrer => "referrer",
        Surface => "surface",
    }
}

string_enum! {
    /// Coarse device class derived from the user agent.
    pub enum DeviceClass {
        Desktop => "desktop",
        Mobile => "mobile",
        Tablet => "tablet",
        Tv => "tv",
        Unknown => "unknown",
    }
}

string_enum! {
    /// Where a playback session started.
    pub enum PlaybackSurface {
        Watch => "watch",
        Embed => "embed",
    }
}

string_enum! {
    pub enum PlaybackEventKind {
        Play => "play",
        Pause => "pause",
        Seek => "seek",
        Heartbeat => "heartbeat",
        Ended => "ended",
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct AnalyticsTotals {
    pub views: i64,
    pub unique_viewers: i64,
    pub play_starts: i64,
    pub completed_views: i64,
    pub watch_time_ms: i64,
    pub bytes_served: i64,
    /// Views with enough server-measured watch time to count as engaged.
    pub qualified_views: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct AnalyticsPoint {
    pub day: String,
    #[serde(flatten)]
    pub totals: AnalyticsTotals,
}

#[derive(Clone, Debug, Serialize)]
pub struct BreakdownEntry {
    /// Dimension value: an ISO 3166-1 alpha-2 country (`ZZ` when unknown), a
    /// device class, a referrer host or a playback surface.
    pub value: String,
    pub views: i64,
    pub qualified_views: i64,
    pub watch_time_ms: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct MediaRanking {
    pub media_id: String,
    pub title: String,
    pub views: i64,
    pub qualified_views: i64,
    pub watch_time_ms: i64,
}
