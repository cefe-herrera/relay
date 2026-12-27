use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use relay_domain::{ExecutionError, ExecutionLimits};

/// What makes two requests unable to share a client.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ClientKey {
    verify_tls: bool,
    proxy: String,
    connect_timeout_ms: u64,
    store_cookies: bool,
}

/// Builds clients on demand and keeps them, so connections are pooled across
/// executions.
pub(crate) struct ClientPool {
    clients: Mutex<HashMap<ClientKey, reqwest::Client>>,
    cookies: Arc<reqwest::cookie::Jar>,
}

impl ClientPool {
    pub(crate) fn new() -> Self {
        Self {
            clients: Mutex::new(HashMap::new()),
            cookies: Arc::new(reqwest::cookie::Jar::default()),
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.clients.lock().map(|clients| clients.len()).unwrap_or(0)
    }

    pub(crate) fn get(&self, limits: &ExecutionLimits) -> Result<reqwest::Client, ExecutionError> {
        let key = ClientKey {
            verify_tls: limits.verify_tls,
            proxy: limits.proxy.trim().to_string(),
            connect_timeout_ms: limits.connect_timeout_ms,
            store_cookies: limits.store_cookies,
        };
        let mut clients = match self.clients.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(client) = clients.get(&key) {
            return Ok(client.clone());
        }

        let mut builder = reqwest::Client::builder()
            // Redirects are followed by the executor, which records each hop
            // and applies the per-request limit.
            .redirect(reqwest::redirect::Policy::none())
            .pool_idle_timeout(Duration::from_secs(90))
            .tcp_keepalive(Duration::from_secs(60))
            .danger_accept_invalid_certs(!key.verify_tls);
        if key.connect_timeout_ms > 0 {
            builder = builder.connect_timeout(Duration::from_millis(key.connect_timeout_ms));
        }
        if key.store_cookies {
            builder = builder.cookie_provider(self.cookies.clone());
        }
        if !key.proxy.is_empty() {
            let proxy = reqwest::Proxy::all(&key.proxy).map_err(|error| {
                ExecutionError::invalid(format!("`{}` is not a valid proxy address.", key.proxy))
                    .with_detail(error.to_string())
            })?;
            builder = builder.proxy(proxy);
        }
        let client = builder.build().map_err(|error| {
            ExecutionError::new(
                relay_domain::ExecutionErrorKind::Other,
                "The HTTP client could not be created.",
            )
            .with_detail(format!("{error:?}"))
        })?;
        clients.insert(key, client.clone());
        Ok(client)
    }
}
