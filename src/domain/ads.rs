use serde::Serialize;

string_enum! {
    pub enum CampaignKind {
        /// Video creative and landing page booked directly with the operator.
        Direct => "direct",
        /// Tag of an ad server or exchange answering with VAST XML.
        Vast => "vast",
    }
}

string_enum! {
    pub enum CampaignStatus {
        Active => "active",
        Paused => "paused",
        Archived => "archived",
    }
}

string_enum! {
    pub enum AdPlacement {
        PreRoll => "pre_roll",
        MidRoll => "mid_roll",
    }
}

string_enum! {
    pub enum AdEventKind {
        Start => "start",
        /// The ad stayed visible long enough to be billable.
        Impression => "impression",
        FirstQuartile => "first_quartile",
        Midpoint => "midpoint",
        ThirdQuartile => "third_quartile",
        Complete => "complete",
        Skip => "skip",
        Click => "click",
        Error => "error",
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Campaign {
    pub id: String,
    pub name: String,
    pub advertiser: String,
    pub kind: String,
    pub status: String,
    pub placements: Vec<String>,
    pub creative_url: Option<String>,
    pub click_url: Option<String>,
    pub vast_url: Option<String>,
    pub cpm_micros: i64,
    pub budget_micros: Option<i64>,
    pub daily_budget_micros: Option<i64>,
    pub frequency_cap_per_day: Option<i64>,
    pub skip_after_seconds: Option<i64>,
    pub countries: Vec<String>,
    pub devices: Vec<String>,
    pub weight: i64,
    pub starts_at: Option<String>,
    pub ends_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// Lifetime delivery.
    pub delivery: AdTotals,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct AdTotals {
    pub starts: i64,
    pub impressions: i64,
    pub completes: i64,
    pub skips: i64,
    pub clicks: i64,
    pub errors: i64,
    pub gross_micros: i64,
    pub publisher_micros: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdPoint {
    pub day: String,
    #[serde(flatten)]
    pub totals: AdTotals,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdBreakdownEntry {
    pub id: String,
    pub label: String,
    #[serde(flatten)]
    pub totals: AdTotals,
}
