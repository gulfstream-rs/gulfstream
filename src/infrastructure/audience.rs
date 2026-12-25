//! Classification of viewers from request headers.

use axum::http::{HeaderMap, header};

use crate::domain::analytics::DeviceClass;

/// Referrer value of sessions without a referring page.
pub const DIRECT_REFERRER: &str = "direct";
/// Referrer value of navigation within this site.
pub const INTERNAL_REFERRER: &str = "internal";

const MAXIMUM_HOST_BYTES: usize = 253;

/// User agent text, or an empty string.
#[must_use]
pub fn user_agent(headers: &HeaderMap) -> &str {
    headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
}

/// Whether the user agent contains one of the configured fragments. Requests
/// without a user agent are automated.
#[must_use]
pub fn is_excluded(user_agent: &str, fragments: &[String]) -> bool {
    let agent = user_agent.to_ascii_lowercase();
    agent.trim().is_empty()
        || fragments
            .iter()
            .any(|fragment| agent.contains(&fragment.to_ascii_lowercase()))
}

/// Coarse device class. Unrecognized agents count as desktop browsers.
#[must_use]
pub fn device_class(user_agent: &str) -> DeviceClass {
    let agent = user_agent.to_ascii_lowercase();
    let contains = |fragments: &[&str]| fragments.iter().any(|fragment| agent.contains(fragment));
    if agent.is_empty() {
        DeviceClass::Unknown
    } else if contains(&[
        "smart-tv",
        "smarttv",
        "googletv",
        "appletv",
        "android tv",
        "hbbtv",
        "tizen",
        "web0s",
        "webos",
        "bravia",
        "roku",
        " aft",
    ]) && !contains(&["mobile"])
    {
        DeviceClass::Tv
    } else if contains(&["ipad", "tablet", "kindle", "silk/"])
        || (agent.contains("android") && !agent.contains("mobile"))
    {
        DeviceClass::Tablet
    } else if contains(&["mobi", "iphone", "ipod", "android"]) {
        DeviceClass::Mobile
    } else {
        DeviceClass::Desktop
    }
}

/// Host of the referring page. Full URLs are never kept: they can contain
/// personal data.
#[must_use]
pub fn referrer(headers: &HeaderMap, public_base_url: &str) -> String {
    let Some(host) = headers
        .get(header::REFERER)
        .and_then(|value| value.to_str().ok())
        .and_then(host_of)
    else {
        return DIRECT_REFERRER.to_owned();
    };
    if host_of(public_base_url).is_some_and(|own| own == host) {
        INTERNAL_REFERRER.to_owned()
    } else {
        host
    }
}

fn host_of(url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url).ok()?;
    let host = parsed
        .host_str()?
        .trim_start_matches("www.")
        .to_ascii_lowercase();
    (!host.is_empty() && host.len() <= MAXIMUM_HOST_BYTES).then_some(host)
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn devices_are_classified() {
        for (agent, expected) in [
            (
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Safari/605.1.15",
                DeviceClass::Desktop,
            ),
            (
                "Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) Mobile/15E148",
                DeviceClass::Mobile,
            ),
            (
                "Mozilla/5.0 (Linux; Android 16; Pixel 10) Chrome/140 Mobile Safari",
                DeviceClass::Mobile,
            ),
            (
                "Mozilla/5.0 (Linux; Android 15; SM-X910) Chrome/140 Safari",
                DeviceClass::Tablet,
            ),
            (
                "Mozilla/5.0 (Web0S; Linux/SmartTV) Chrome/108 Safari",
                DeviceClass::Tv,
            ),
            ("", DeviceClass::Unknown),
        ] {
            assert_eq!(device_class(agent), expected, "{agent}");
        }
    }

    #[test]
    fn automated_agents_are_excluded() {
        let fragments = ["Bot".to_owned(), "curl/".to_owned()];
        assert!(is_excluded(
            "Mozilla/5.0 (compatible; Googlebot/2.1)",
            &fragments
        ));
        assert!(is_excluded("curl/8.9", &fragments));
        assert!(is_excluded("  ", &fragments));
        assert!(!is_excluded(
            "Mozilla/5.0 (Macintosh) Safari/605.1.15",
            &fragments
        ));
    }

    #[test]
    fn referrers_are_reduced_to_hosts() {
        let base = "https://video.example.com";
        let with = |value: &'static str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::REFERER, HeaderValue::from_static(value));
            referrer(&headers, base)
        };
        assert_eq!(with("https://www.Blog.example/post?user=1"), "blog.example");
        assert_eq!(with("https://video.example.com/app"), INTERNAL_REFERRER);
        assert_eq!(with("not a url"), DIRECT_REFERRER);
        assert_eq!(referrer(&HeaderMap::new(), base), DIRECT_REFERRER);
    }
}
