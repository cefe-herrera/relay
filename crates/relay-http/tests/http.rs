//! The executor against a local server: real sockets, no mocks.

mod support;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use relay_domain::ports::RequestExecutor;
use relay_domain::{
    ExecutionContext, ExecutionErrorKind, ExecutionLimits, Method, ResolvedBody, ResolvedPart,
    ResolvedPartValue, ResolvedRequest, ResponseBody,
};
use relay_http::HttpExecutor;

fn executor() -> (HttpExecutor, tempfile::TempDir) {
    let directory = tempfile::tempdir().expect("temp dir");
    (HttpExecutor::new(directory.path().join("spill")), directory)
}

fn request(method: &str, url: String) -> ResolvedRequest {
    ResolvedRequest {
        method: Method::new(method).expect("method"),
        url,
        headers: Vec::new(),
        body: ResolvedBody::None,
        limits: ExecutionLimits { store_cookies: false, ..ExecutionLimits::default() },
        secret_values: Vec::new(),
    }
}

fn json(response: &relay_domain::Response) -> serde_json::Value {
    serde_json::from_slice(response.body.bytes()).expect("json body")
}

#[tokio::test]
async fn get_returns_status_headers_body_and_metrics() {
    let server = support::start().await;
    let (executor, _guard) = executor();
    let response = executor
        .execute(request("GET", server.url("/json")), ExecutionContext::new())
        .await
        .expect("response");
    assert_eq!(response.status, 200);
    assert_eq!(response.status_text, "OK");
    assert_eq!(response.http_version, "HTTP/1.1");
    assert_eq!(response.header("content-type"), Some("application/json"));
    assert!(response.is_json());
    assert_eq!(json(&response)["items"][2], 3);
    assert_eq!(response.metrics.body_bytes, 27);
    assert!(response.metrics.total_ms >= response.metrics.time_to_headers_ms);
    assert!(response.metrics.started_at_ms > 1_700_000_000_000);
    assert!(response.remote_addr.is_some());
    let labels: Vec<&str> = response.timeline.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(labels, vec!["Prepared", "Sent", "Headers received", "Body received"]);
}

#[tokio::test]
async fn headers_and_body_are_sent_as_given() {
    let server = support::start().await;
    let (executor, _guard) = executor();
    let mut post = request("POST", server.url("/echo?tag=a&tag=b&q=hello world"));
    post.headers = vec![
        ("Content-Type".into(), "application/json".into()),
        ("X-Trace".into(), "abc".into()),
        ("Content-Length".into(), "9999".into()),
    ];
    post.body = ResolvedBody::Bytes(bytes::Bytes::from_static(br#"{"name":"Armando"}"#));
    let response = executor.execute(post, ExecutionContext::new()).await.expect("response");
    let echo = json(&response);
    assert_eq!(echo["method"], "POST");
    assert_eq!(echo["target"], "/echo?tag=a&tag=b&q=hello%20world");
    assert_eq!(echo["headers"]["x-trace"], "abc");
    assert_eq!(echo["headers"]["content-type"], "application/json");
    assert_eq!(echo["headers"]["content-length"], "18");
    assert_eq!(echo["body"], r#"{"name":"Armando"}"#);
    assert!(echo["headers"]["user-agent"].as_str().expect("ua").starts_with("Relay/"));
}

#[tokio::test]
async fn form_and_multipart_bodies_are_encoded() {
    let server = support::start().await;
    let (executor, guard) = executor();
    let mut form = request("POST", server.url("/echo"));
    form.body = ResolvedBody::Form(vec![
        ("name".into(), "José Pérez".into()),
        ("a&b".into(), "1=2".into()),
    ]);
    let echo = json(&executor.execute(form, ExecutionContext::new()).await.expect("response"));
    assert_eq!(echo["headers"]["content-type"], "application/x-www-form-urlencoded");
    assert_eq!(echo["body"], "name=Jos%C3%A9+P%C3%A9rez&a%26b=1%3D2");

    let file = guard.path().join("note.txt");
    std::fs::write(&file, "file contents").expect("write");
    let mut multipart = request("POST", server.url("/echo"));
    multipart.headers = vec![("Content-Type".into(), "multipart/form-data; boundary=stale".into())];
    multipart.body = ResolvedBody::Multipart(vec![
        ResolvedPart {
            name: "title".into(),
            value: ResolvedPartValue::Text("hello".into()),
            content_type: None,
        },
        ResolvedPart {
            name: "upload".into(),
            value: ResolvedPartValue::File(file.clone()),
            content_type: Some("text/plain".into()),
        },
    ]);
    let echo = json(&executor.execute(multipart, ExecutionContext::new()).await.expect("response"));
    let content_type = echo["headers"]["content-type"].as_str().expect("content type");
    assert!(
        content_type.starts_with("multipart/form-data; boundary=")
            && !content_type.contains("stale")
    );
    let body = echo["body"].as_str().expect("body");
    assert!(body.contains("name=\"title\"") && body.contains("hello"));
    assert!(body.contains("filename=\"note.txt\"") && body.contains("file contents"));

    let mut binary = request("PUT", server.url("/echo"));
    binary.body = ResolvedBody::File(file);
    let echo = json(&executor.execute(binary, ExecutionContext::new()).await.expect("response"));
    assert_eq!(echo["body"], "file contents");

    let mut missing = request("PUT", server.url("/echo"));
    missing.body = ResolvedBody::File(guard.path().join("nope.bin"));
    let error = executor.execute(missing, ExecutionContext::new()).await.expect_err("missing file");
    assert_eq!(error.kind, ExecutionErrorKind::InvalidRequest);
}

#[tokio::test]
async fn redirects_are_followed_recorded_and_limited() {
    let server = support::start().await;
    let (executor, _guard) = executor();

    let response = executor
        .execute(request("GET", server.url("/redirect?3")), ExecutionContext::new())
        .await
        .expect("response");
    assert_eq!(response.status, 200);
    assert_eq!(response.redirects.len(), 3);
    assert_eq!(response.metrics.redirects, 3);
    assert!(response.final_url.ends_with("/echo"));

    let mut limited = request("GET", server.url("/redirect?5"));
    limited.limits.max_redirects = 2;
    let error = executor.execute(limited, ExecutionContext::new()).await.expect_err("too many");
    assert_eq!(error.kind, ExecutionErrorKind::TooManyRedirects);

    let mut manual = request("GET", server.url("/redirect?2"));
    manual.limits.follow_redirects = false;
    let response = executor.execute(manual, ExecutionContext::new()).await.expect("response");
    assert_eq!(response.status, 302);
    assert_eq!(response.header("location"), Some("/redirect?1"));
    assert!(response.redirects.is_empty());
}

#[tokio::test]
async fn redirect_method_body_and_credentials_follow_the_rules() {
    let server = support::start().await;
    let other = support::start().await;
    let (executor, _guard) = executor();

    let mut post = request("POST", server.url("/redirect?1"));
    post.headers = vec![("Content-Type".into(), "text/plain".into())];
    post.body = ResolvedBody::Bytes(bytes::Bytes::from_static(b"payload"));
    let echo =
        json(&executor.execute(post.clone(), ExecutionContext::new()).await.expect("response"));
    assert_eq!(echo["method"], "GET");
    assert_eq!(echo["body"], "");
    assert!(echo["headers"].get("content-type").is_none());

    post.url = server.url("/redirect307");
    let echo = json(&executor.execute(post, ExecutionContext::new()).await.expect("response"));
    assert_eq!(echo["method"], "POST");
    assert_eq!(echo["body"], "payload");

    let mut authorized =
        request("GET", server.url(&format!("/redirect-away?{}", other.url("/echo"))));
    authorized.headers = vec![("Authorization".into(), "Bearer secret-token".into())];
    authorized.secret_values = vec!["secret-token".into()];
    let echo = json(
        &executor.execute(authorized.clone(), ExecutionContext::new()).await.expect("response"),
    );
    assert!(echo["headers"].get("authorization").is_none(), "credentials crossed origins");

    authorized.url = server.url("/redirect?1");
    let echo =
        json(&executor.execute(authorized, ExecutionContext::new()).await.expect("response"));
    assert_eq!(echo["headers"]["authorization"], "Bearer secret-token");
}

#[tokio::test]
async fn cancellation_stops_a_running_request_promptly() {
    let server = support::start().await;
    let (executor, _guard) = executor();
    let context = ExecutionContext::new();
    let cancel = context.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel.cancel();
    });
    let started = Instant::now();
    let error = executor
        .execute(request("GET", server.url("/slow")), context)
        .await
        .expect_err("cancelled");
    assert_eq!(error.kind, ExecutionErrorKind::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(5));

    // Cancelling while the body downloads works too.
    let context = ExecutionContext::new();
    let cancel = context.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(150)).await;
        cancel.cancel();
    });
    let error = executor
        .execute(request("GET", server.url("/slow-body")), context)
        .await
        .expect_err("cancelled");
    assert_eq!(error.kind, ExecutionErrorKind::Cancelled);

    // A token cancelled before the start never sends.
    let context = ExecutionContext::new();
    context.cancel.cancel();
    let before = server.connections.load(Ordering::SeqCst);
    let error = executor
        .execute(request("GET", server.url("/json")), context)
        .await
        .expect_err("cancelled");
    assert_eq!(error.kind, ExecutionErrorKind::Cancelled);
    assert_eq!(server.connections.load(Ordering::SeqCst), before);
}

#[tokio::test]
async fn timeouts_cover_headers_and_body() {
    let server = support::start().await;
    let (executor, _guard) = executor();
    for path in ["/slow", "/slow-body"] {
        let mut slow = request("GET", server.url(path));
        slow.limits.timeout_ms = 200;
        let started = Instant::now();
        let error = executor.execute(slow, ExecutionContext::new()).await.expect_err("timeout");
        assert_eq!(error.kind, ExecutionErrorKind::Timeout, "{path}");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(error.message.contains("200 ms"), "{}", error.message);
    }
}

#[tokio::test]
async fn large_responses_spill_to_disk_and_keep_a_preview() {
    let server = support::start().await;
    let (executor, _guard) = executor();
    let size = 3 * 1024 * 1024;
    let mut big = request("GET", server.url(&format!("/big?{size}")));
    big.limits.max_body_in_memory = 512 * 1024;
    let progress = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let seen = progress.clone();
    let mut context = ExecutionContext::new();
    context.progress = Some(std::sync::Arc::new(move |received, total| {
        assert_eq!(total, Some(size as u64));
        seen.store(received, Ordering::SeqCst);
    }));
    let response = executor.execute(big, context).await.expect("response");
    match &response.body {
        ResponseBody::Spilled { path, size: spilled, preview } => {
            assert_eq!(*spilled, size as u64);
            assert_eq!(std::fs::metadata(path).expect("file").len(), size as u64);
            assert!(!preview.is_empty() && preview.len() <= relay_http::SPILL_PREVIEW_BYTES);
            assert!(preview.iter().all(|b| *b == b'a'));
        }
        other => panic!("expected a spilled body, got {} bytes in memory", other.size()),
    }
    assert!(response.body.is_partial());
    assert_eq!(progress.load(Ordering::SeqCst), size as u64);
    assert_eq!(response.metrics.body_bytes, size as u64);

    // Within the limit the same body stays in memory.
    let small = request("GET", server.url("/big?1000"));
    let response = executor.execute(small, ExecutionContext::new()).await.expect("response");
    assert!(matches!(response.body, ResponseBody::InMemory(ref b) if b.len() == 1000));

    // Beyond the hard cap the download stops.
    let mut capped = request("GET", server.url(&format!("/big?{size}")));
    capped.limits.max_body_total = 100_000;
    let error = executor.execute(capped, ExecutionContext::new()).await.expect_err("capped");
    assert_eq!(error.kind, ExecutionErrorKind::Body);
}

#[tokio::test]
async fn compressed_responses_are_decoded() {
    let server = support::start().await;
    let (executor, _guard) = executor();
    let response = executor
        .execute(request("GET", server.url("/gzip")), ExecutionContext::new())
        .await
        .expect("response");
    assert_eq!(json(&response)["compressed"], true);
}

#[tokio::test]
async fn cookies_are_reported_and_optionally_stored() {
    let server = support::start().await;
    let (executor, _guard) = executor();
    let mut set = request("GET", server.url("/cookies/set"));
    set.limits.store_cookies = true;
    let response = executor.execute(set, ExecutionContext::new()).await.expect("response");
    assert_eq!(response.cookies.len(), 1);
    assert_eq!(response.cookies[0].name, "session");
    assert!(response.cookies[0].http_only);

    let mut with_jar = request("GET", server.url("/echo"));
    with_jar.limits.store_cookies = true;
    let echo = json(&executor.execute(with_jar, ExecutionContext::new()).await.expect("response"));
    assert_eq!(echo["headers"]["cookie"], "session=abc123");

    let echo = json(
        &executor
            .execute(request("GET", server.url("/echo")), ExecutionContext::new())
            .await
            .expect("response"),
    );
    assert!(echo["headers"].get("cookie").is_none());
}

#[tokio::test]
async fn connections_and_clients_are_reused() {
    let server = support::start().await;
    let (executor, _guard) = executor();
    for _ in 0..5 {
        executor
            .execute(request("GET", server.url("/json")), ExecutionContext::new())
            .await
            .expect("response");
    }
    assert_eq!(server.connections.load(Ordering::SeqCst), 1, "the connection was not pooled");
    assert_eq!(executor.client_count(), 1);

    let mut insecure = request("GET", server.url("/json"));
    insecure.limits.verify_tls = false;
    executor.execute(insecure, ExecutionContext::new()).await.expect("response");
    assert_eq!(executor.client_count(), 2);
}

#[tokio::test]
async fn failures_are_classified() {
    let server = support::start().await;
    let (executor, _guard) = executor();

    let error = executor
        .execute(request("GET", "http://127.0.0.1:1/".into()), ExecutionContext::new())
        .await
        .expect_err("refused");
    assert_eq!(error.kind, ExecutionErrorKind::Connect);
    assert!(error.detail.is_some());

    let error = executor
        .execute(
            request("GET", "http://relay-does-not-exist.invalid/".into()),
            ExecutionContext::new(),
        )
        .await
        .expect_err("dns");
    assert!(
        matches!(error.kind, ExecutionErrorKind::Dns | ExecutionErrorKind::Connect),
        "{error:?}"
    );

    for url in ["not a url ::", "", "ftp://a.test/x"] {
        let error = executor
            .execute(request("GET", url.to_string()), ExecutionContext::new())
            .await
            .expect_err("invalid");
        assert_eq!(error.kind, ExecutionErrorKind::InvalidRequest, "{url}");
    }

    let mut bad_header = request("GET", server.url("/json"));
    bad_header.headers = vec![("Bad Name".into(), "x".into())];
    let error = executor.execute(bad_header, ExecutionContext::new()).await.expect_err("header");
    assert_eq!(error.kind, ExecutionErrorKind::InvalidRequest);
    assert!(error.message.contains("Bad Name"));

    let error = executor
        .execute(request("GET", server.url("/drop")), ExecutionContext::new())
        .await
        .expect_err("dropped");
    assert!(!matches!(error.kind, ExecutionErrorKind::Cancelled | ExecutionErrorKind::Timeout));

    let response = executor
        .execute(request("GET", server.url("/status?503")), ExecutionContext::new())
        .await
        .expect("an error status is still a response");
    assert_eq!(response.status, 503);
    assert_eq!(response.body, ResponseBody::Empty);
}

#[tokio::test]
async fn the_interface_thread_is_never_needed() {
    // Twenty requests run concurrently on the runtime while this task stays free.
    let server = support::start().await;
    let (executor, _guard) = executor();
    let executor = std::sync::Arc::new(executor);
    let mut tasks = Vec::new();
    for _ in 0..20 {
        let executor = executor.clone();
        let url = server.url("/json");
        tasks.push(tokio::spawn(async move {
            executor.execute(request("GET", url), ExecutionContext::new()).await.map(|r| r.status)
        }));
    }
    for task in tasks {
        assert_eq!(task.await.expect("join").expect("response"), 200);
    }
}
