use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl $name {
            /// A new time-ordered identifier.
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }

            pub fn parse(text: &str) -> Option<Self> {
                Uuid::parse_str(text.trim()).ok().map(Self)
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

id_type!(
    /// Identifies a workspace across renames and moves.
    WorkspaceId
);
id_type!(CollectionId);
id_type!(
    /// Stable identity of a request, written to its file as `# @id`.
    RequestId
);
id_type!(
    /// One run of a request.
    ExecutionId
);
id_type!(HistoryId);

impl RequestId {
    /// A deterministic id for a request whose file carries none yet: the same
    /// file and position always give the same id, so tabs and history survive
    /// until the first save writes a real one.
    pub fn derived(relative_path: &str, index: usize) -> Self {
        // FNV-1a over the path, widened to 128 bits with two different seeds.
        fn fnv(seed: u64, data: &[u8]) -> u64 {
            let mut hash = seed;
            for byte in data {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
            }
            hash
        }
        let key = format!("{}#{index}", relative_path.replace('\\', "/"));
        let high = fnv(0xcbf2_9ce4_8422_2325, key.as_bytes());
        let low = fnv(0x8422_2325_cbf2_9ce4, key.as_bytes());
        let mut bytes = [0u8; 16];
        bytes[..8].copy_from_slice(&high.to_be_bytes());
        bytes[8..].copy_from_slice(&low.to_be_bytes());
        Self(uuid::Builder::from_custom_bytes(bytes).into_uuid())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_ids_are_stable_and_distinct() {
        let a = RequestId::derived("collections/auth/login.http", 0);
        assert_eq!(a, RequestId::derived("collections\\auth\\login.http", 0));
        assert_ne!(a, RequestId::derived("collections/auth/login.http", 1));
        assert_ne!(a, RequestId::derived("collections/auth/logout.http", 0));
    }
}
