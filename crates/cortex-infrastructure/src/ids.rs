use cortex_domain::ports::IdPort;
use uuid::Uuid;

/// Unique identifiers as UUID v7 (RFC 9562): random, time-ordered and
/// independent of names, positions or PIDs.
pub struct UuidV7Ids;

impl IdPort for UuidV7Ids {
    fn new_id(&self) -> String {
        Uuid::now_v7().to_string()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn generates_unique_uuid_v7_identifiers() {
        let ids: HashSet<String> = (0..1000).map(|_| UuidV7Ids.new_id()).collect();

        assert_eq!(ids.len(), 1000);
        for id in &ids {
            assert_eq!(Uuid::parse_str(id).unwrap().get_version_num(), 7);
        }
    }
}
