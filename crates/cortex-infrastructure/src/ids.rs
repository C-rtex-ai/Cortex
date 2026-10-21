use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cortex_domain::ports::IdPort;
use uuid::{ContextV7, Timestamp, Uuid};

/// Unique identifiers as UUID v7 (RFC 9562): random, time-ordered and
/// independent of names, positions or PIDs.
pub struct UuidV7Ids;

impl IdPort for UuidV7Ids {
    fn new_id(&self) -> String {
        uuid_v7_at(since_epoch(SystemTime::now())).to_string()
    }
}

/// How far `now` is past 1970-01-01. `Uuid::now_v7` panics on a clock before
/// it, and an id generator has no way to fail; so such a clock reads as the
/// epoch itself. The ids stay unique (random bits and a counter), and only
/// their order by time is lost, which is why this is not an error.
fn since_epoch(now: SystemTime) -> Duration {
    match now.duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed,
        Err(_before_the_epoch) => Duration::ZERO,
    }
}

/// A UUID v7 stamped `since_epoch`. The counter is shared by the process, as
/// the one `Uuid::now_v7` uses, so ids made in the same millisecond still come
/// out in the order they were made.
fn uuid_v7_at(since_epoch: Duration) -> Uuid {
    static COUNTER: Mutex<ContextV7> = Mutex::new(ContextV7::new());
    Uuid::new_v7(Timestamp::from_unix(
        &COUNTER,
        since_epoch.as_secs(),
        since_epoch.subsec_nanos(),
    ))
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

    #[test]
    fn identifiers_made_one_after_the_other_sort_in_that_order() {
        let ids: Vec<String> = (0..1000).map(|_| UuidV7Ids.new_id()).collect();

        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(sorted, ids);
    }

    #[test]
    fn a_clock_before_1970_still_makes_unique_valid_identifiers() {
        let before_the_epoch = UNIX_EPOCH - Duration::from_secs(86_400);
        assert_eq!(since_epoch(before_the_epoch), Duration::ZERO);

        let ids: HashSet<Uuid> = (0..1000)
            .map(|_| uuid_v7_at(since_epoch(before_the_epoch)))
            .collect();

        assert_eq!(ids.len(), 1000);
        for id in &ids {
            assert_eq!(id.get_version_num(), 7);
        }
    }

    #[test]
    fn a_clock_after_1970_is_read_as_the_time_since_it() {
        let later = UNIX_EPOCH + Duration::from_millis(1_500);

        assert_eq!(since_epoch(later), Duration::from_millis(1_500));
    }
}
