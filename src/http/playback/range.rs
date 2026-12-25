use axum::http::HeaderValue;

use crate::error::AppError;

/// Resolves a `Range` header to an inclusive byte range.
///
/// As RFC 9110 requires, ranges this server does not understand (other units,
/// malformed values) are ignored and the whole file is sent. Several ranges
/// are allowed to be answered that way too. Only a well-formed range outside
/// the file is an error.
pub(super) fn parse_range(
    value: Option<&HeaderValue>,
    total: u64,
) -> Result<Option<(u64, u64)>, AppError> {
    let Some((start, end)) = value
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("bytes="))
        .and_then(|range| range.trim().split_once('-'))
    else {
        return Ok(None);
    };
    let unsatisfiable = || AppError::RangeNotSatisfiable { total };
    if start.is_empty() {
        let Ok(suffix) = end.parse::<u64>() else {
            return Ok(None);
        };
        if suffix == 0 || total == 0 {
            return Err(unsatisfiable());
        }
        return Ok(Some((total.saturating_sub(suffix), total - 1)));
    }
    let Ok(start) = start.parse::<u64>() else {
        return Ok(None);
    };
    let end = if end.is_empty() {
        u64::MAX
    } else if let Ok(end) = end.parse::<u64>() {
        end
    } else {
        return Ok(None);
    };
    if start > end {
        return Ok(None);
    }
    if start >= total {
        return Err(unsatisfiable());
    }
    Ok(Some((start, end.min(total - 1))))
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::parse_range;
    use crate::error::AppError;

    fn parse(value: &'static str, total: u64) -> Result<Option<(u64, u64)>, AppError> {
        parse_range(Some(&HeaderValue::from_static(value)), total)
    }

    #[test]
    fn standard_open_and_suffix_ranges_are_supported() {
        for (value, expected) in [
            ("bytes=10-19", (10, 19)),
            ("bytes=90-", (90, 99)),
            ("bytes=90-500", (90, 99)),
            ("bytes=-10", (90, 99)),
            ("bytes=-500", (0, 99)),
        ] {
            assert_eq!(parse(value, 100).expect(value), Some(expected), "{value}");
        }
    }

    #[test]
    fn unsupported_ranges_are_ignored() {
        for value in [
            "bytes=0-1,4-5",
            "bytes=abc",
            "bytes=5-1",
            "items=0-1",
            "bytes=x-9",
        ] {
            assert_eq!(parse(value, 100).expect(value), None, "{value}");
        }
        assert_eq!(parse_range(None, 100).expect("absent"), None);
    }

    #[test]
    fn ranges_outside_the_file_are_rejected() {
        for (value, total) in [("bytes=100-101", 100), ("bytes=-0", 100), ("bytes=0-", 0)] {
            assert!(
                matches!(
                    parse(value, total),
                    Err(AppError::RangeNotSatisfiable { total: size }) if size == total
                ),
                "{value}"
            );
        }
    }
}
