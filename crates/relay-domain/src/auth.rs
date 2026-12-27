use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApiKeyPlacement {
    #[default]
    Header,
    Query,
}

/// How a request authenticates. Values are templates: `{{token}}` and
/// `{{secret:name}}` are resolved at send time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Auth {
    /// Use the nearest folder, collection or workspace that sets one.
    #[default]
    Inherit,
    /// Send no credentials, whatever the parents say.
    None,
    Bearer {
        token: String,
    },
    Basic {
        username: String,
        password: String,
    },
    #[serde(rename = "apikey")]
    ApiKey {
        key: String,
        value: String,
        #[serde(default, rename = "in")]
        placement: ApiKeyPlacement,
    },
}

impl Auth {
    pub fn label(&self) -> &'static str {
        match self {
            Auth::Inherit => "Inherit",
            Auth::None => "No Auth",
            Auth::Bearer { .. } => "Bearer Token",
            Auth::Basic { .. } => "Basic Auth",
            Auth::ApiKey { .. } => "API Key",
        }
    }

    /// The first auth in `chain` (nearest first) that is not `Inherit`.
    /// An all-`Inherit` chain means no credentials.
    pub fn effective<'a>(chain: impl IntoIterator<Item = &'a Auth>) -> &'a Auth {
        const NONE: Auth = Auth::None;
        chain.into_iter().find(|auth| !matches!(auth, Auth::Inherit)).unwrap_or(&NONE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_explicit_auth_wins() {
        let request = Auth::Inherit;
        let folder = Auth::Bearer { token: "{{token}}".into() };
        let workspace = Auth::Basic { username: "u".into(), password: "p".into() };
        assert_eq!(Auth::effective([&request, &folder, &workspace]), &folder);
        assert_eq!(Auth::effective([&Auth::None, &folder]), &Auth::None);
        assert_eq!(Auth::effective([&Auth::Inherit, &Auth::Inherit]), &Auth::None);
    }
}
