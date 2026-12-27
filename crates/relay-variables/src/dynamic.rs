/// Supplies `{{$name}}` values. Abstracted so tests are deterministic.
pub trait DynamicSource {
    fn value(&self, name: &str) -> Option<String>;
}

/// Dynamic variables and what they produce, for completion.
pub const DYNAMIC_VARIABLES: [(&str, &str); 6] = [
    ("timestamp", "Seconds since the Unix epoch"),
    ("isoTimestamp", "Current time, ISO 8601 UTC"),
    ("uuid", "A random UUID v4"),
    ("guid", "A random UUID v4"),
    ("randomInt", "A random integer from 0 to 1000"),
    ("randomUUID", "A random UUID v4"),
];

/// Real clock and randomness. Every occurrence gets a fresh value.
pub struct SystemDynamic;

impl DynamicSource for SystemDynamic {
    fn value(&self, name: &str) -> Option<String> {
        match name {
            "timestamp" => Some(jiff::Timestamp::now().as_second().to_string()),
            "isoTimestamp" => {
                Some(jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
            }
            "uuid" | "guid" | "randomUUID" => Some(uuid::Uuid::new_v4().to_string()),
            "randomInt" => Some(fastrand::u32(0..=1000).to_string()),
            _ => None,
        }
    }
}
