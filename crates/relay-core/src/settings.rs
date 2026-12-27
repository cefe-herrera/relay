use std::path::PathBuf;

use relay_domain::{ExecutionLimits, Variable};
use serde::{Deserialize, Serialize};

/// Application preferences, stored in the local database.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: String,
    pub timeout_ms: u64,
    pub follow_redirects: bool,
    pub max_redirects: u32,
    pub verify_tls: bool,
    pub proxy: String,
    pub store_cookies: bool,
    /// Megabytes of a response kept in memory before it spills to disk.
    pub max_body_in_memory_mb: u64,
    pub word_wrap: bool,
    pub save_history: bool,
    /// Variables available in every workspace (the Global scope).
    pub globals: Vec<Variable>,
}

impl Default for Settings {
    fn default() -> Self {
        let limits = ExecutionLimits::default();
        Self {
            theme: "relay-dark".into(),
            timeout_ms: limits.timeout_ms,
            follow_redirects: limits.follow_redirects,
            max_redirects: limits.max_redirects,
            verify_tls: limits.verify_tls,
            proxy: String::new(),
            store_cookies: limits.store_cookies,
            max_body_in_memory_mb: limits.max_body_in_memory / (1024 * 1024),
            word_wrap: true,
            save_history: true,
            globals: Vec::new(),
        }
    }
}

impl Settings {
    pub fn limits(&self) -> ExecutionLimits {
        ExecutionLimits {
            timeout_ms: self.timeout_ms,
            follow_redirects: self.follow_redirects,
            max_redirects: self.max_redirects,
            verify_tls: self.verify_tls,
            proxy: self.proxy.trim().to_string(),
            store_cookies: self.store_cookies,
            max_body_in_memory: self.max_body_in_memory_mb.max(1) * 1024 * 1024,
            ..ExecutionLimits::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentWorkspace {
    pub name: String,
    pub root: PathBuf,
}
