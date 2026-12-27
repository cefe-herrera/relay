use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use relay_domain::ports::{BoxFuture, ProtocolHandler, RequestExecutor};
use relay_domain::{
    ExecutionContext, ExecutionError, ExecutionErrorKind, ExecutionMetrics, RedirectHop,
    ResolvedBody, ResolvedRequest, Response, TimelineEvent,
};

use crate::client::ClientPool;
use crate::{USER_AGENT, body, cookies, error, redirect};

/// Sends HTTP and HTTPS requests.
pub struct HttpExecutor {
    pool: ClientPool,
    spill_dir: PathBuf,
}

impl HttpExecutor {
    /// `spill_dir` receives response bodies that exceed the memory limit.
    pub fn new(spill_dir: impl Into<PathBuf>) -> Self {
        Self { pool: ClientPool::new(), spill_dir: spill_dir.into() }
    }

    /// Number of distinct clients (connection pools) created so far.
    pub fn client_count(&self) -> usize {
        self.pool.len()
    }

    /// Deletes spilled bodies left by earlier runs.
    pub fn clear_spilled(&self) {
        let _ = std::fs::remove_dir_all(&self.spill_dir);
    }

    async fn run(
        &self,
        request: ResolvedRequest,
        context: ExecutionContext,
    ) -> Result<Response, ExecutionError> {
        let cancel = context.cancel.clone();
        let timeout_ms = request.limits.timeout_ms;
        let host = host_of(&request.url);
        let work = self.send(request, &context);
        tokio::pin!(work);

        let deadline = async {
            if timeout_ms == 0 {
                std::future::pending::<()>().await;
            } else {
                tokio::time::sleep(Duration::from_millis(timeout_ms)).await;
            }
        };
        tokio::select! {
            biased;
            () = cancel.cancelled() => Err(ExecutionError::cancelled()),
            result = &mut work => result,
            () = deadline => Err(ExecutionError::new(
                ExecutionErrorKind::Timeout,
                format!("{host} did not finish answering within {}.", human_ms(timeout_ms)),
            )),
        }
    }

    async fn send(
        &self,
        request: ResolvedRequest,
        context: &ExecutionContext,
    ) -> Result<Response, ExecutionError> {
        let started = Instant::now();
        let started_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or_default();
        let elapsed = |since: Instant| since.elapsed().as_secs_f64() * 1000.0;
        let mut timeline = Vec::new();
        let mut mark = |label: &str, detail: String| {
            timeline.push(TimelineEvent { at_ms: elapsed(started), label: label.into(), detail });
        };

        let client = self.pool.get(&request.limits)?;
        let mut url = parse_url(&request.url)?;
        let mut method = request.method.clone();
        let mut send_body = true;
        let mut keep_credentials = true;
        let mut redirects: Vec<RedirectHop> = Vec::new();
        mark("Prepared", format!("{method} {}", request.redact(url.as_str())));

        let response = loop {
            let reqwest_method =
                reqwest::Method::from_bytes(method.as_str().as_bytes()).map_err(|_| {
                    ExecutionError::invalid(format!("`{method}` is not a valid HTTP method."))
                })?;
            let mut builder = client.request(reqwest_method, url.clone());

            let is_multipart = matches!(request.body, ResolvedBody::Multipart(_)) && send_body;
            let mut has_content_type = false;
            let mut has_user_agent = false;
            let mut has_accept = false;
            for (name, value) in &request.headers {
                let lower = name.to_ascii_lowercase();
                // Computed by the transport; a stale value would corrupt the request.
                if lower == "content-length" || lower == "host" {
                    continue;
                }
                // The transport writes the multipart boundary.
                if lower == "content-type" && (is_multipart || !send_body) {
                    continue;
                }
                if !keep_credentials
                    && matches!(lower.as_str(), "authorization" | "cookie" | "proxy-authorization")
                {
                    continue;
                }
                let header_name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
                    .map_err(|_| {
                        ExecutionError::invalid(format!("`{name}` is not a valid header name."))
                    })?;
                let header_value = reqwest::header::HeaderValue::from_str(value).map_err(|_| {
                    ExecutionError::invalid(format!(
                        "The value of the header `{name}` contains characters that cannot be sent."
                    ))
                })?;
                has_content_type |= lower == "content-type";
                has_user_agent |= lower == "user-agent";
                has_accept |= lower == "accept";
                builder = builder.header(header_name, header_value);
            }
            if !has_user_agent {
                builder = builder.header("User-Agent", USER_AGENT);
            }
            if !has_accept {
                builder = builder.header("Accept", "*/*");
            }
            if send_body {
                builder = body::attach(builder, &request.body, has_content_type).await?;
            }

            mark("Sent", format!("{method} {}", request.redact(url.as_str())));
            let host = url.host_str().unwrap_or("the server").to_string();
            let response = builder.send().await.map_err(|e| error::map(e, &host))?;
            let status = response.status().as_u16();
            mark("Headers received", format!("{status} {:?}", response.version()));

            let follow = request.limits.follow_redirects && redirect::is_redirect(status);
            if !follow {
                break response;
            }
            let Some(location) = response
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
            else {
                break response;
            };
            if redirects.len() as u32 >= request.limits.max_redirects {
                return Err(ExecutionError::new(
                    ExecutionErrorKind::TooManyRedirects,
                    format!(
                        "Stopped after {} redirects; the last one pointed to {location}.",
                        request.limits.max_redirects
                    ),
                ));
            }
            let Some(next) = redirect::next(status, &url, &method, &location) else {
                break response;
            };
            redirects.push(RedirectHop {
                status,
                from: request.redact(url.as_str()),
                to: request.redact(next.url.as_str()),
            });
            mark("Redirect", format!("{status} to {}", request.redact(next.url.as_str())));
            send_body = send_body && next.keep_body;
            keep_credentials = keep_credentials && next.keep_credentials;
            method = next.method;
            url = next.url;
        };

        let time_to_headers_ms = elapsed(started);
        let headers_at = Instant::now();
        let status = response.status();
        let http_version = match response.version() {
            reqwest::Version::HTTP_09 => "HTTP/0.9",
            reqwest::Version::HTTP_10 => "HTTP/1.0",
            reqwest::Version::HTTP_11 => "HTTP/1.1",
            reqwest::Version::HTTP_2 => "HTTP/2",
            reqwest::Version::HTTP_3 => "HTTP/3",
            _ => "HTTP",
        }
        .to_string();
        let remote_addr = response.remote_addr().map(|a| a.to_string());
        let final_url = request.redact(response.url().as_str());
        let host = response.url().host_str().unwrap_or("the server").to_string();

        let mut headers = Vec::with_capacity(response.headers().len());
        let mut header_bytes = 0u64;
        let mut response_cookies = Vec::new();
        for (name, value) in response.headers() {
            let text = String::from_utf8_lossy(value.as_bytes()).into_owned();
            header_bytes += (name.as_str().len() + text.len() + 4) as u64;
            if name == reqwest::header::SET_COOKIE
                && let Some(cookie) = cookies::parse_set_cookie(&text, &host)
            {
                response_cookies.push(cookie);
            }
            headers.push((canonical_header_name(name.as_str()), text));
        }

        let body = body::read(
            response,
            &request.limits,
            &self.spill_dir,
            context.progress.as_ref(),
            &host,
        )
        .await?;
        let download_ms = elapsed(headers_at);
        let total_ms = elapsed(started);
        timeline.push(TimelineEvent {
            at_ms: total_ms,
            label: "Body received".into(),
            detail: format!("{} bytes", body.size()),
        });

        Ok(Response {
            status: status.as_u16(),
            status_text: status.canonical_reason().unwrap_or("").to_string(),
            http_version,
            headers,
            metrics: ExecutionMetrics {
                started_at_ms,
                time_to_headers_ms,
                download_ms,
                total_ms,
                body_bytes: body.size(),
                header_bytes,
                redirects: redirects.len() as u32,
            },
            body,
            cookies: response_cookies,
            final_url,
            remote_addr,
            redirects,
            timeline,
        })
    }
}

impl RequestExecutor for HttpExecutor {
    fn execute<'a>(
        &'a self,
        request: ResolvedRequest,
        context: ExecutionContext,
    ) -> BoxFuture<'a, Result<Response, ExecutionError>> {
        Box::pin(self.run(request, context))
    }
}

impl ProtocolHandler for HttpExecutor {
    fn schemes(&self) -> &'static [&'static str] {
        &["http", "https"]
    }
}

/// Parses the URL to send. A URL without a scheme gets `http://`, the way a
/// browser's address bar treats `localhost:8080/x`.
fn parse_url(text: &str) -> Result<reqwest::Url, ExecutionError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(ExecutionError::invalid("Enter a URL to send the request."));
    }
    let has_scheme = text.split_once("://").is_some_and(|(scheme, _)| {
        !scheme.is_empty()
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    });
    let candidate = if has_scheme { text.to_string() } else { format!("http://{text}") };
    let url = reqwest::Url::parse(&candidate).map_err(|error| {
        ExecutionError::invalid(format!("`{text}` is not a valid URL."))
            .with_detail(error.to_string())
    })?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ExecutionError::invalid(format!(
            "`{}://` is not supported; use http or https.",
            url.scheme()
        )));
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(ExecutionError::invalid(format!("`{text}` has no host.")));
    }
    Ok(url)
}

fn host_of(url: &str) -> String {
    parse_url(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_else(|| "The server".into())
}

fn human_ms(ms: u64) -> String {
    if ms >= 1000 && ms.is_multiple_of(1000) {
        format!("{} s", ms / 1000)
    } else {
        format!("{ms} ms")
    }
}

/// `content-type` as `Content-Type`: HTTP/2 lowercases names, people read the
/// canonical form.
fn canonical_header_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut upper = true;
    for c in name.chars() {
        if upper {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        upper = c == '-';
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_without_a_scheme_default_to_http() {
        assert_eq!(parse_url("localhost:8080/x").expect("url").as_str(), "http://localhost:8080/x");
        assert_eq!(parse_url(" https://a.test ").expect("url").as_str(), "https://a.test/");
        assert_eq!(
            parse_url("https://a.test/s?q=hello world&e=%20").expect("url").as_str(),
            "https://a.test/s?q=hello%20world&e=%20"
        );
        assert!(parse_url("").is_err());
        assert!(parse_url("ftp://a.test").is_err());
        assert!(parse_url("http://").is_err());
    }

    #[test]
    fn header_names_are_shown_canonically() {
        assert_eq!(canonical_header_name("content-type"), "Content-Type");
        assert_eq!(canonical_header_name("x-request-id"), "X-Request-Id");
    }
}
