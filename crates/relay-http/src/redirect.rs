use relay_domain::Method;

/// What to do with a redirect response.
pub(crate) struct Next {
    pub url: reqwest::Url,
    pub method: Method,
    /// Whether the body is sent again (307 and 308 only).
    pub keep_body: bool,
    /// Whether credentials may follow (same origin only).
    pub keep_credentials: bool,
}

pub(crate) fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

/// The follow-up request for a redirect, or `None` when `location` is unusable.
pub(crate) fn next(
    status: u16,
    current: &reqwest::Url,
    method: &Method,
    location: &str,
) -> Option<Next> {
    let url = current.join(location).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let preserves = matches!(status, 307 | 308);
    let method = if preserves || matches!(method.as_str(), "GET" | "HEAD") {
        method.clone()
    } else {
        Method::get()
    };
    let same_origin = url.scheme() == current.scheme()
        && url.host_str() == current.host_str()
        && url.port_or_known_default() == current.port_or_known_default();
    Some(Next { url, method, keep_body: preserves, keep_credentials: same_origin })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> reqwest::Url {
        reqwest::Url::parse(text).expect("url")
    }

    #[test]
    fn post_becomes_get_except_for_307_and_308() {
        let current = url("https://a.test/form");
        let next_303 = next(303, &current, &Method::post(), "/done").expect("next");
        assert_eq!(next_303.method.as_str(), "GET");
        assert!(!next_303.keep_body);
        assert_eq!(next_303.url.as_str(), "https://a.test/done");
        let next_307 = next(307, &current, &Method::post(), "again").expect("next");
        assert_eq!(next_307.method.as_str(), "POST");
        assert!(next_307.keep_body);
        assert_eq!(next_307.url.as_str(), "https://a.test/again");
    }

    #[test]
    fn credentials_do_not_cross_origins() {
        let current = url("https://a.test/x");
        assert!(next(302, &current, &Method::get(), "/y").expect("next").keep_credentials);
        assert!(
            !next(302, &current, &Method::get(), "https://b.test/y")
                .expect("next")
                .keep_credentials
        );
        assert!(
            !next(302, &current, &Method::get(), "http://a.test/y").expect("next").keep_credentials
        );
        assert!(next(302, &current, &Method::get(), "ftp://a.test/y").is_none());
    }
}
