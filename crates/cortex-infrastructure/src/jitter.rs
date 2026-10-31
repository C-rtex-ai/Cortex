//! The jitter behind the `JitterPort` (S12, ADR 0028): what spreads the
//! backoff of retries that failed together.

use cortex_domain::ports::JitterPort;
use uuid::Uuid;

/// Jitter from the operating system's random source (the one `uuid` fills a
/// v4 with), a fresh value for every retry. It protects nothing: only that
/// two retries rarely wait the same time.
pub struct SystemJitter;

impl JitterPort for SystemJitter {
    fn permille(&self) -> u32 {
        u32::try_from(Uuid::new_v4().as_u128() % 1_001).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn the_jitter_stays_on_its_scale_and_varies() {
        let values: HashSet<u32> = (0..1_000).map(|_| SystemJitter.permille()).collect();

        assert!(values.iter().all(|permille| *permille <= 1_000));
        assert!(values.len() > 100, "{} different values", values.len());
    }
}
