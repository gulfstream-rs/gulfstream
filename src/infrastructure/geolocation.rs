//! Country attribution for playback analytics.
//!
//! Countries come from a header set by a trusted proxy (for example
//! Cloudflare's `CF-IPCountry`) when configured, otherwise from a local
//! MaxMind DB file. Supported free databases: DB-IP "IP to Country Lite"
//! (CC BY 4.0), MaxMind GeoLite2 Country (GeoLite2 EULA) and IPinfo Lite
//! (CC BY-SA 4.0). Only the ISO 3166-1 alpha-2 code is kept; IP addresses are
//! never stored.

use std::{
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{Arc, PoisonError, RwLock},
    time::SystemTime,
};

use anyhow::Context;
use axum::http::{HeaderMap, HeaderName};
use maxminddb::{PathElement, Reader};

use crate::{config::GeolocationConfig, http::client::ClientAddress};

/// Code stored when the country cannot be determined (ISO 3166 user-assigned
/// "unknown or unspecified").
pub const UNKNOWN_COUNTRY: &str = "ZZ";

struct Database {
    reader: Reader<Vec<u8>>,
    modified: SystemTime,
}

pub struct Geolocation {
    path: Option<PathBuf>,
    database: RwLock<Option<Arc<Database>>>,
    header: Option<HeaderName>,
}

impl std::fmt::Debug for Geolocation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Geolocation")
            .field("path", &self.path)
            .field("header", &self.header)
            .finish()
    }
}

impl Geolocation {
    pub fn load(config: &GeolocationConfig) -> anyhow::Result<Self> {
        let header = config
            .country_header
            .as_deref()
            .map(str::parse::<HeaderName>)
            .transpose()
            .context("parse geolocation.country_header")?;
        let database = config
            .database_path
            .as_deref()
            .map(open_database)
            .transpose()?
            .map(Arc::new);
        Ok(Self {
            path: config.database_path.clone(),
            database: RwLock::new(database),
            header,
        })
    }

    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.path.is_some() || self.header.is_some()
    }

    /// Loads the database again when its file changed. A broken replacement
    /// is reported and the previous database stays in use.
    pub fn reload_if_changed(&self) -> anyhow::Result<()> {
        let Some(path) = self.path.as_deref() else {
            return Ok(());
        };
        let modified = std::fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .with_context(|| format!("inspect geolocation database {}", path.display()))?;
        if self
            .current()
            .is_some_and(|database| database.modified == modified)
        {
            return Ok(());
        }
        let database = Arc::new(open_database(path)?);
        *self
            .database
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(database);
        Ok(())
    }

    /// Resolves the viewer's country, or [`UNKNOWN_COUNTRY`].
    #[must_use]
    pub fn country(&self, headers: &HeaderMap, client: ClientAddress) -> String {
        self.header
            .as_ref()
            .filter(|_| client.via_trusted_proxy)
            .and_then(|name| headers.get(name))
            .and_then(|value| value.to_str().ok())
            .and_then(normalize_country)
            .or_else(|| client.ip.and_then(|ip| self.lookup(ip)))
            .unwrap_or_else(|| UNKNOWN_COUNTRY.to_owned())
    }

    fn current(&self) -> Option<Arc<Database>> {
        self.database
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn lookup(&self, ip: IpAddr) -> Option<String> {
        let database = self.current()?;
        let result = database.reader.lookup(ip).ok()?;
        // GeoIP2/GeoLite2/DB-IP layout first, then the IPinfo Lite layout.
        let paths: [&[PathElement<'_>]; 3] = [
            &[PathElement::Key("country"), PathElement::Key("iso_code")],
            &[
                PathElement::Key("registered_country"),
                PathElement::Key("iso_code"),
            ],
            &[PathElement::Key("country_code")],
        ];
        paths.into_iter().find_map(|path| {
            result
                .decode_path::<String>(path)
                .ok()
                .flatten()
                .as_deref()
                .and_then(normalize_country)
        })
    }
}

fn open_database(path: &Path) -> anyhow::Result<Database> {
    let modified = std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .with_context(|| format!("inspect geolocation database {}", path.display()))?;
    let reader = Reader::open_readfile(path)
        .with_context(|| format!("open geolocation database {}", path.display()))?;
    tracing::info!(
        path = %path.display(),
        database_type = %reader.metadata().database_type,
        build_epoch = reader.metadata().build_epoch,
        "geolocation database loaded"
    );
    Ok(Database { reader, modified })
}

/// Accepts ISO 3166-1 alpha-2 codes; rejects CDN placeholders such as `XX`
/// (unknown) and `T1` (Tor).
#[must_use]
pub fn normalize_country(value: &str) -> Option<String> {
    let code = value.trim().to_ascii_uppercase();
    let valid = code.len() == 2
        && code.bytes().all(|byte| byte.is_ascii_uppercase())
        && code != "XX"
        && code != UNKNOWN_COUNTRY;
    valid.then_some(code)
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn geolocation(country_header: Option<&str>) -> Geolocation {
        Geolocation::load(&GeolocationConfig {
            database_path: None,
            country_header: country_header.map(str::to_owned),
            reload_interval_seconds: 1,
        })
        .expect("config")
    }

    #[test]
    fn country_header_is_validated_and_requires_a_trusted_proxy() {
        let geolocation = geolocation(Some("cf-ipcountry"));
        let proxied = ClientAddress {
            ip: None,
            via_trusted_proxy: true,
        };
        let mut headers = HeaderMap::new();
        headers.insert("cf-ipcountry", HeaderValue::from_static("de"));
        assert_eq!(geolocation.country(&headers, proxied), "DE");
        assert_eq!(
            geolocation.country(&headers, ClientAddress::default()),
            UNKNOWN_COUNTRY,
            "clients cannot choose their own country"
        );
        for placeholder in ["XX", "T1", "", "DEU", "d1"] {
            headers.insert(
                "cf-ipcountry",
                HeaderValue::from_str(placeholder).expect("value"),
            );
            assert_eq!(geolocation.country(&headers, proxied), UNKNOWN_COUNTRY);
        }
    }

    #[test]
    fn missing_sources_yield_unknown() {
        let geolocation = geolocation(None);
        assert!(!geolocation.is_enabled());
        geolocation.reload_if_changed().expect("nothing to reload");
        let client = ClientAddress {
            ip: "192.0.2.1".parse().ok(),
            via_trusted_proxy: false,
        };
        assert_eq!(
            geolocation.country(&HeaderMap::new(), client),
            UNKNOWN_COUNTRY
        );
    }
}
