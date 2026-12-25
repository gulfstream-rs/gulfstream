use serde::Serialize;

string_enum! {
    /// Participation of an account in the revenue-share program.
    pub enum MonetizationStatus {
        Disabled => "disabled",
        Pending => "pending",
        Approved => "approved",
        Rejected => "rejected",
    }
}

string_enum! {
    pub enum PayoutStatus {
        Requested => "requested",
        Paid => "paid",
        Rejected => "rejected",
    }
}

/// Ledger view of a publisher account. All amounts are millionths of the
/// configured currency.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Balance {
    /// Publisher share of all billed impressions.
    pub earned_micros: i64,
    /// Manual corrections by an administrator.
    pub adjustments_micros: i64,
    pub paid_micros: i64,
    /// Reserved by an open payout request.
    pub requested_micros: i64,
    /// Earned within the hold period and not yet withdrawable.
    pub pending_micros: i64,
    pub available_micros: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Payout {
    pub id: String,
    pub account_id: String,
    pub account_email: String,
    pub amount_micros: i64,
    pub currency: String,
    pub method: String,
    pub details: String,
    pub status: String,
    /// Transfer reference recorded when the payout was made.
    pub reference: Option<String>,
    pub note: Option<String>,
    pub requested_at: String,
    pub resolved_at: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Adjustment {
    pub id: String,
    pub amount_micros: i64,
    pub reason: String,
    pub created_at: String,
}
