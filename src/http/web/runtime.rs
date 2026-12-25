use serde::Serialize;

use crate::{
    domain::{
        account::{AccountRole, AccountStatus},
        ads::{AdPlacement, CampaignKind, CampaignStatus},
        analytics::{BreakdownDimension, DeviceClass},
        media::{JobKind, JobStatus, MediaStatus, Visibility},
        monetization::{MonetizationStatus, PayoutStatus},
    },
    state::AppState,
};

#[derive(Debug, Serialize)]
pub(super) struct RuntimeConfig {
    site: SiteConfig,
    links: LinkConfig,
    presentation: PresentationConfig,
    routes: UiRoutes,
    api: ApiEndpoints,
    registration: RegistrationUiConfig,
    features: FeatureConfig,
    limits: LimitConfig,
    options: OptionConfig,
    embed: EmbedUiConfig,
    monetization: Option<MonetizationUiConfig>,
    csrf_header_name: String,
}

#[derive(Debug, Serialize)]
struct EmbedUiConfig {
    enabled: bool,
    default_width: u32,
    default_height: u32,
}

/// Program settings; absent when monetization is disabled.
#[derive(Debug, Serialize)]
struct MonetizationUiConfig {
    currency: String,
    default_revenue_share_bps: u32,
    payout_methods: Vec<String>,
}

#[derive(Debug, Serialize)]
struct SiteConfig {
    name: String,
    tagline: String,
}

#[derive(Debug, Serialize)]
struct LinkConfig {
    repository: String,
    documentation: String,
    support: Option<String>,
}

#[derive(Debug, Serialize)]
struct PresentationConfig {
    date_locale: String,
    time_zone: Option<String>,
    brand_color: String,
    dashboard_refresh_seconds: u64,
    jobs_refresh_seconds: u64,
    page_size_options: Vec<u32>,
}

#[derive(Debug, Serialize)]
struct UiRoutes {
    dashboard: String,
    register: String,
    login: String,
    upload: String,
    media: String,
    jobs: String,
    analytics: String,
    monetization: String,
    account: String,
    admin: String,
    admin_accounts: String,
    admin_campaigns: String,
    admin_payouts: String,
    watch: String,
    embed: String,
}

#[derive(Debug, Serialize)]
struct ApiEndpoints {
    accounts: String,
    login: String,
    session: String,
    logout: String,
    account: String,
    password: String,
    api_keys: String,
    api_key_template: String,
    media: String,
    media_imports: String,
    media_item_template: String,
    media_poster_template: String,
    media_jobs_template: String,
    media_retry_template: String,
    media_playback_token_template: String,
    jobs: String,
    dashboard: String,
    analytics_summary: String,
    analytics_time_series: String,
    analytics_breakdown: String,
    analytics_top_media: String,
    monetization: String,
    monetization_application: String,
    monetization_payout_method: String,
    monetization_earnings: String,
    monetization_earnings_breakdown: String,
    monetization_adjustments: String,
    monetization_payouts: String,
    admin_overview: String,
    admin_accounts: String,
    admin_account_template: String,
    admin_adjustments_template: String,
    admin_campaigns: String,
    admin_campaign_template: String,
    admin_ads_report: String,
    admin_ads_breakdown: String,
    admin_payouts: String,
    admin_payout_template: String,
}

#[derive(Debug, Serialize)]
struct RegistrationUiConfig {
    mode: String,
    admin_header_name: String,
}

#[derive(Debug, Serialize)]
struct FeatureConfig {
    remote_imports: bool,
    transcoding: bool,
    analytics: bool,
    geolocation: bool,
    qualified_view_seconds: u64,
}

#[derive(Debug, Serialize)]
struct LimitConfig {
    maximum_upload_bytes: u64,
    maximum_display_name_bytes: usize,
    maximum_api_key_name_bytes: usize,
    maximum_text_field_bytes: usize,
    minimum_password_bytes: usize,
    maximum_password_bytes: usize,
    maximum_page_size: u32,
    maximum_reporting_days: i64,
}

#[derive(Debug, Serialize)]
struct OptionConfig {
    media_statuses: &'static [MediaStatus],
    media_visibilities: &'static [Visibility],
    default_visibility: Visibility,
    job_statuses: &'static [JobStatus],
    job_kinds: &'static [JobKind],
    breakdown_dimensions: &'static [BreakdownDimension],
    devices: &'static [DeviceClass],
    account_statuses: &'static [AccountStatus],
    account_roles: &'static [AccountRole],
    monetization_statuses: &'static [MonetizationStatus],
    payout_statuses: &'static [PayoutStatus],
    campaign_kinds: &'static [CampaignKind],
    campaign_statuses: &'static [CampaignStatus],
    ad_placements: &'static [AdPlacement],
}

pub(super) fn build(state: &AppState) -> RuntimeConfig {
    let web = &state.config.routes.web;
    let api = &state.config.routes.api;
    RuntimeConfig {
        site: SiteConfig {
            name: state.config.web.site_name.clone(),
            tagline: state.config.web.tagline.clone(),
        },
        links: LinkConfig {
            repository: state.config.web.repository_url.clone(),
            documentation: state.config.web.documentation_url.clone(),
            support: state.config.web.support_url.clone(),
        },
        presentation: PresentationConfig {
            date_locale: state.config.web.date_locale.clone(),
            time_zone: state.config.web.time_zone.clone(),
            brand_color: state.config.web.brand_color.clone(),
            dashboard_refresh_seconds: state.config.web.dashboard_refresh_seconds,
            jobs_refresh_seconds: state.config.web.jobs_refresh_seconds,
            page_size_options: state.config.web.page_size_options.clone(),
        },
        routes: UiRoutes {
            dashboard: web.clone(),
            register: format!("{web}/register"),
            login: format!("{web}/login"),
            upload: format!("{web}/upload"),
            media: format!("{web}/media"),
            jobs: format!("{web}/jobs"),
            analytics: format!("{web}/analytics"),
            monetization: format!("{web}/monetization"),
            account: format!("{web}/account"),
            admin: format!("{web}/admin"),
            admin_accounts: format!("{web}/admin/accounts"),
            admin_campaigns: format!("{web}/admin/campaigns"),
            admin_payouts: format!("{web}/admin/payouts"),
            watch: state.config.routes.watch.clone(),
            embed: state.config.routes.embed.clone(),
        },
        api: ApiEndpoints {
            accounts: format!("{api}/accounts"),
            login: format!("{api}/auth/login"),
            session: format!("{api}/auth/session"),
            logout: format!("{api}/auth/logout"),
            account: format!("{api}/account"),
            password: format!("{api}/account/password"),
            api_keys: format!("{api}/account/api-keys"),
            api_key_template: format!("{api}/account/api-keys/{{api_key_id}}"),
            media: format!("{api}/media"),
            media_imports: format!("{api}/media/imports"),
            media_item_template: format!("{api}/media/{{media_id}}"),
            media_poster_template: format!("{api}/media/{{media_id}}/poster"),
            media_jobs_template: format!("{api}/media/{{media_id}}/jobs"),
            media_retry_template: format!("{api}/media/{{media_id}}/retry"),
            media_playback_token_template: format!("{api}/media/{{media_id}}/playback-tokens"),
            jobs: format!("{api}/jobs"),
            dashboard: format!("{api}/dashboard"),
            analytics_summary: format!("{api}/analytics/summary"),
            analytics_time_series: format!("{api}/analytics/time-series"),
            analytics_breakdown: format!("{api}/analytics/breakdown"),
            analytics_top_media: format!("{api}/analytics/top-media"),
            monetization: format!("{api}/monetization"),
            monetization_application: format!("{api}/monetization/application"),
            monetization_payout_method: format!("{api}/monetization/payout-method"),
            monetization_earnings: format!("{api}/monetization/earnings"),
            monetization_earnings_breakdown: format!("{api}/monetization/earnings/breakdown"),
            monetization_adjustments: format!("{api}/monetization/adjustments"),
            monetization_payouts: format!("{api}/monetization/payouts"),
            admin_overview: format!("{api}/admin/overview"),
            admin_accounts: format!("{api}/admin/accounts"),
            admin_account_template: format!("{api}/admin/accounts/{{account_id}}"),
            admin_adjustments_template: format!("{api}/admin/accounts/{{account_id}}/adjustments"),
            admin_campaigns: format!("{api}/admin/campaigns"),
            admin_campaign_template: format!("{api}/admin/campaigns/{{campaign_id}}"),
            admin_ads_report: format!("{api}/admin/ads/report"),
            admin_ads_breakdown: format!("{api}/admin/ads/breakdown"),
            admin_payouts: format!("{api}/admin/payouts"),
            admin_payout_template: format!("{api}/admin/payouts/{{payout_id}}"),
        },
        registration: RegistrationUiConfig {
            mode: state.config.registration.mode.as_str().to_owned(),
            admin_header_name: state.config.registration.admin_header_name.clone(),
        },
        features: FeatureConfig {
            remote_imports: state.config.remote_imports.enabled,
            transcoding: state.config.transcoding.enabled,
            analytics: state.config.analytics.enabled,
            geolocation: state.geolocation.is_enabled(),
            qualified_view_seconds: state.config.analytics.qualified_view_seconds,
        },
        limits: LimitConfig {
            maximum_upload_bytes: state.config.uploads.maximum_source_bytes,
            maximum_display_name_bytes: state.config.registration.maximum_display_name_bytes,
            maximum_api_key_name_bytes: state.config.registration.maximum_api_key_name_bytes,
            maximum_text_field_bytes: state.config.uploads.maximum_text_field_bytes,
            minimum_password_bytes: state.config.browser_auth.minimum_password_bytes,
            maximum_password_bytes: state.config.browser_auth.maximum_password_bytes,
            maximum_page_size: state.config.api.maximum_page_size,
            maximum_reporting_days: state.config.analytics.maximum_reporting_days,
        },
        options: OptionConfig {
            media_statuses: MediaStatus::ALL,
            media_visibilities: Visibility::ALL,
            default_visibility: state.config.uploads.default_visibility,
            job_statuses: JobStatus::ALL,
            job_kinds: JobKind::ALL,
            breakdown_dimensions: BreakdownDimension::ALL,
            devices: DeviceClass::ALL,
            account_statuses: AccountStatus::ALL,
            account_roles: AccountRole::ALL,
            monetization_statuses: MonetizationStatus::ALL,
            payout_statuses: PayoutStatus::ALL,
            campaign_kinds: CampaignKind::ALL,
            campaign_statuses: CampaignStatus::ALL,
            ad_placements: AdPlacement::ALL,
        },
        embed: EmbedUiConfig {
            enabled: state.config.embed.enabled,
            default_width: state.config.embed.default_width,
            default_height: state.config.embed.default_height,
        },
        monetization: state.config.monetization.enabled.then(|| {
            let settings = &state.config.monetization;
            MonetizationUiConfig {
                currency: settings.currency.clone(),
                default_revenue_share_bps: settings.default_revenue_share_bps,
                payout_methods: settings.payout_methods.clone(),
            }
        }),
        csrf_header_name: state.config.browser_auth.csrf_header_name.clone(),
    }
}
