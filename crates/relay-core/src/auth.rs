use base64::Engine as _;
use relay_domain::ports::AuthenticationProvider;
use relay_domain::{ApiKeyPlacement, Auth, ExecutionError, ResolvedRequest};

struct Bearer;
struct Basic;
struct ApiKey;

fn set_header(request: &mut ResolvedRequest, name: &str, value: String) {
    // A header the user wrote by hand wins over the auth tab.
    if request.header(name).is_none() {
        request.headers.push((name.to_string(), value));
    }
}

impl AuthenticationProvider for Bearer {
    fn supports(&self, auth: &Auth) -> bool {
        matches!(auth, Auth::Bearer { .. })
    }

    fn apply(&self, auth: &Auth, request: &mut ResolvedRequest) -> Result<(), ExecutionError> {
        let Auth::Bearer { token } = auth else { return Ok(()) };
        if token.trim().is_empty() {
            return Err(ExecutionError::invalid(
                "Bearer authentication is selected but the token is empty.",
            ));
        }
        set_header(request, "Authorization", format!("Bearer {}", token.trim()));
        Ok(())
    }
}

impl AuthenticationProvider for Basic {
    fn supports(&self, auth: &Auth) -> bool {
        matches!(auth, Auth::Basic { .. })
    }

    fn apply(&self, auth: &Auth, request: &mut ResolvedRequest) -> Result<(), ExecutionError> {
        let Auth::Basic { username, password } = auth else { return Ok(()) };
        let encoded =
            base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"));
        // The encoded pair reveals the password as surely as the password does.
        request.secret_values.push(encoded.clone());
        set_header(request, "Authorization", format!("Basic {encoded}"));
        Ok(())
    }
}

impl AuthenticationProvider for ApiKey {
    fn supports(&self, auth: &Auth) -> bool {
        matches!(auth, Auth::ApiKey { .. })
    }

    fn apply(&self, auth: &Auth, request: &mut ResolvedRequest) -> Result<(), ExecutionError> {
        let Auth::ApiKey { key, value, placement } = auth else { return Ok(()) };
        if key.trim().is_empty() {
            return Err(ExecutionError::invalid(
                "API key authentication is selected but the key name is empty.",
            ));
        }
        match placement {
            ApiKeyPlacement::Header => set_header(request, key.trim(), value.clone()),
            ApiKeyPlacement::Query => {
                let encode = |text: &str| {
                    url::form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>()
                };
                let (base, query, fragment) = relay_domain::query::split_url(&request.url);
                let separator = if query.is_empty() { "" } else { "&" };
                request.url = format!(
                    "{base}?{query}{separator}{}={}{fragment}",
                    encode(key.trim()),
                    encode(value)
                );
            }
        }
        Ok(())
    }
}

/// The built-in authentication providers.
pub fn providers() -> Vec<Box<dyn AuthenticationProvider>> {
    vec![Box::new(Bearer), Box::new(Basic), Box::new(ApiKey)]
}

/// Applies `auth` with the provider that supports it. `None` and `Inherit`
/// (already flattened by the caller) add nothing.
pub(crate) fn apply(auth: &Auth, request: &mut ResolvedRequest) -> Result<(), ExecutionError> {
    for provider in providers() {
        if provider.supports(auth) {
            return provider.apply(auth, request);
        }
    }
    Ok(())
}
