use std::time::{SystemTime, UNIX_EPOCH};

use cortex_domain::ports::ClockPort;
use cortex_domain::time::Timestamp;

/// Wall clock of the operating system.
pub struct SystemClock;

impl ClockPort for SystemClock {
    fn now(&self) -> Timestamp {
        let millis = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(elapsed) => i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX),
            Err(before_epoch) => {
                -i64::try_from(before_epoch.duration().as_millis()).unwrap_or(i64::MAX)
            }
        };
        Timestamp::from_unix_millis(millis)
    }
}
