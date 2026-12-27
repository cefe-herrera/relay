use relay_domain::Cookie;

/// Parses one `Set-Cookie` header value. `default_domain` is the host that
/// sent it.
pub(crate) fn parse_set_cookie(value: &str, default_domain: &str) -> Option<Cookie> {
    let mut parts = value.split(';');
    let (name, cookie_value) = parts.next()?.split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let mut cookie = Cookie {
        name: name.to_string(),
        value: cookie_value.trim().to_string(),
        domain: default_domain.to_string(),
        path: "/".to_string(),
        expires: "Session".to_string(),
        secure: false,
        http_only: false,
        same_site: String::new(),
    };
    for attribute in parts {
        let (key, attribute_value) = match attribute.split_once('=') {
            Some((key, value)) => (key.trim(), value.trim()),
            None => (attribute.trim(), ""),
        };
        match key.to_ascii_lowercase().as_str() {
            "domain" => cookie.domain = attribute_value.trim_start_matches('.').to_string(),
            "path" => cookie.path = attribute_value.to_string(),
            "expires" => cookie.expires = attribute_value.to_string(),
            "max-age" => cookie.expires = format!("Max-Age {attribute_value}s"),
            "secure" => cookie.secure = true,
            "httponly" => cookie.http_only = true,
            "samesite" => cookie.same_site = attribute_value.to_string(),
            _ => {}
        }
    }
    Some(cookie)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_attributes() {
        let cookie = parse_set_cookie(
            "sid=abc=123; Path=/app; Domain=.example.test; Max-Age=3600; Secure; HttpOnly; SameSite=Lax",
            "api.example.test",
        )
        .expect("cookie");
        assert_eq!(cookie.name, "sid");
        assert_eq!(cookie.value, "abc=123");
        assert_eq!(cookie.domain, "example.test");
        assert_eq!(cookie.path, "/app");
        assert_eq!(cookie.expires, "Max-Age 3600s");
        assert!(cookie.secure && cookie.http_only);
        assert_eq!(cookie.same_site, "Lax");
        assert!(parse_set_cookie("novalue", "h").is_none());
    }
}
