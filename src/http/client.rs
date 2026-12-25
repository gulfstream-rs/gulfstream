//! Client address resolution for rate limiting and geolocation.

use std::{
    convert::Infallible,
    net::{IpAddr, SocketAddr},
};

use axum::{
    extract::{ConnectInfo, FromRequestParts},
    http::{HeaderMap, HeaderName, request::Parts},
};
use ipnet::IpNet;

use crate::{infrastructure::protection::ClientKey, state::AppState};

/// The requesting client's address.
///
/// Forwarding headers count only when the TCP peer is listed in
/// `protection.trusted_proxies`. List headers such as `X-Forwarded-For` are
/// read from the right, skipping further trusted proxies: everything left of
/// the first untrusted entry is controlled by the client.
#[derive(Clone, Copy, Debug, Default)]
pub struct ClientAddress {
    pub ip: Option<IpAddr>,
    /// Whether the request arrived through a trusted proxy.
    pub via_trusted_proxy: bool,
}

impl ClientAddress {
    #[must_use]
    pub fn key(self) -> Option<ClientKey> {
        self.ip.map(ClientKey::from_ip)
    }
}

impl FromRequestParts<AppState> for ClientAddress {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Infallible> {
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(address)| address.ip().to_canonical());
        let protection = &state.config.protection;
        let header = protection
            .client_ip_header
            .as_deref()
            .and_then(|name| name.parse::<HeaderName>().ok());
        Ok(resolve(
            &parts.headers,
            header.as_ref(),
            &protection.trusted_proxies,
            peer,
        ))
    }
}

fn resolve(
    headers: &HeaderMap,
    header: Option<&HeaderName>,
    trusted: &[IpNet],
    peer: Option<IpAddr>,
) -> ClientAddress {
    let is_trusted = |ip: IpAddr| trusted.iter().any(|network| network.contains(&ip));
    let via_trusted_proxy = peer.is_some_and(is_trusted);
    let forwarded = header.filter(|_| via_trusted_proxy).and_then(|name| {
        let mut furthest = None;
        for entry in headers
            .get_all(name)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(','))
            .rev()
        {
            // A malformed hop ends the part of the chain that can be trusted.
            let Some(ip) = parse_entry(entry.trim()) else {
                break;
            };
            furthest = Some(ip);
            if !is_trusted(ip) {
                break;
            }
        }
        furthest
    });
    ClientAddress {
        ip: forwarded.or(peer),
        via_trusted_proxy,
    }
}

/// Parses `203.0.113.7`, `[2001:db8::1]:443` or `203.0.113.7:8080`.
fn parse_entry(entry: &str) -> Option<IpAddr> {
    entry
        .parse::<IpAddr>()
        .ok()
        .or_else(|| entry.parse::<SocketAddr>().ok().map(|address| address.ip()))
        .map(|ip| ip.to_canonical())
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    const HEADER: HeaderName = HeaderName::from_static("x-forwarded-for");

    fn forwarded(value: &'static str, peer: &str) -> Option<IpAddr> {
        let trusted = ["192.0.2.0/24".parse().expect("network")];
        let mut headers = HeaderMap::new();
        headers.insert(HEADER, HeaderValue::from_static(value));
        resolve(&headers, Some(&HEADER), &trusted, peer.parse().ok()).ip
    }

    fn ip(value: &str) -> Option<IpAddr> {
        value.parse().ok()
    }

    #[test]
    fn headers_from_untrusted_peers_are_ignored() {
        assert_eq!(forwarded("198.51.100.9", "203.0.113.5"), ip("203.0.113.5"));
    }

    #[test]
    fn nearest_untrusted_hop_is_the_client() {
        assert_eq!(
            forwarded("10.0.0.1, 198.51.100.9", "192.0.2.1"),
            ip("198.51.100.9")
        );
        assert_eq!(
            forwarded("1.1.1.1, 198.51.100.9, 192.0.2.7", "192.0.2.1"),
            ip("198.51.100.9")
        );
        assert_eq!(
            forwarded("[2001:db8::1]:443", "192.0.2.1"),
            ip("2001:db8::1")
        );
        assert_eq!(forwarded("garbage", "192.0.2.1"), ip("192.0.2.1"));
    }

    #[test]
    fn header_must_be_configured() {
        let mut headers = HeaderMap::new();
        headers.insert(HEADER, HeaderValue::from_static("198.51.100.9"));
        let resolved = resolve(&headers, None, &[], ip("192.0.2.1"));
        assert_eq!(resolved.ip, ip("192.0.2.1"));
        assert!(!resolved.via_trusted_proxy);
    }
}
