// SPDX-License-Identifier: GPL-3.0-only

pub(crate) fn for_copy(url: &str) -> String {
    let (page, fragment) = url.split_at(url.find('#').unwrap_or(url.len()));
    let Some((base, query)) = page.split_once('?') else {
        return url.to_owned();
    };
    if !base.split_once("://").is_some_and(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")
    }) {
        return url.to_owned();
    }
    let mut kept = Vec::new();
    for field in query.split('&') {
        let key = field
            .split_once('=')
            .map_or(field, |(key, _)| key)
            .to_ascii_lowercase();
        match key.as_str() {
            "sig" | "signature" | "x-amz-signature" | "x-goog-signature" | "oauth_signature"
            | "token" | "access_token" | "hmac" => return url.to_owned(),
            "fbclid" | "gclid" | "dclid" | "msclkid" | "gbraid" | "wbraid" | "ttclid"
            | "mc_cid" | "mc_eid" | "igshid" | "srsltid" => (),
            _ if key.starts_with("utm_") => (),
            _ => kept.push(field),
        }
    }
    if kept.is_empty() {
        format!("{base}{fragment}")
    } else {
        format!("{base}?{}{fragment}", kept.join("&"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_query_bytes_and_fragments() {
        assert_eq!(
            for_copy("https://a.test/?UTM_source=x&v=a%2Fb+z&v=2&gclid=x&t=32#?utm_id=y"),
            "https://a.test/?v=a%2Fb+z&v=2&t=32#?utm_id=y"
        );
        assert_eq!(
            for_copy("https://a.test/?fbclid=x#top"),
            "https://a.test/#top"
        );
        for url in [
            "mailto:x@y.test?utm_source=x",
            "https://a.test/?utm_id=x&X-Amz-Signature=s",
            "https://a.test/?ref=foo&next=utm_source",
        ] {
            assert_eq!(for_copy(url), url);
        }
    }
}
