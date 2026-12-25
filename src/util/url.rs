/// Percent-encodes a URL for use as a query parameter value.
#[must_use]
pub fn percent_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::percent_encode;

    #[test]
    fn urls_are_percent_encoded() {
        assert_eq!(
            percent_encode("https://x.test/watch/a b?c=d"),
            "https%3A%2F%2Fx.test%2Fwatch%2Fa%20b%3Fc%3Dd"
        );
    }
}
