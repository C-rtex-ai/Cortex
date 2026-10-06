//! Reservation of runtime process slots (Plan §12.7, §13.4): the minimal V1.0
//! admission control. A slot is one runtime process tree (the main process and
//! its descendants). There is no queue: a request over the limit is refused.

use std::sync::{Arc, Mutex, PoisonError};

use crate::error::{CortexError, ErrorCategory};
use crate::ids::CorrelationId;

/// `max_active_processes` slots. The only owner of the count; a slot is taken
/// with [`ProcessSlots::request`] and given back when its
/// [`ProcessReservation`] is dropped, so no code path can forget to release it.
///
/// Lock order: `AgentManager.mutation` → `SessionRegistry.state` →
/// `ProcessSlots`. `request` and the release never call anything else.
#[derive(Debug)]
pub struct ProcessSlots {
    limit: usize,
    in_use: Mutex<usize>,
}

impl ProcessSlots {
    pub fn new(limit: usize) -> Arc<Self> {
        Arc::new(Self {
            limit,
            in_use: Mutex::new(0),
        })
    }

    /// Takes one slot, or is refused with `resource.limit_reached`. Atomic:
    /// concurrent requests never hold more than `limit` slots together. The
    /// Session registry keeps the reservation in the entry of the Session it
    /// was requested for, which binds the slot to that Session.
    pub fn request(
        self: &Arc<Self>,
        correlation_id: &CorrelationId,
    ) -> Result<ProcessReservation, CortexError> {
        let mut in_use = self.in_use.lock().unwrap_or_else(PoisonError::into_inner);
        if *in_use >= self.limit {
            return Err(CortexError::new(
                "resource.limit_reached",
                ErrorCategory::User,
                format!(
                    "{} of {} runtime processes are already active",
                    *in_use, self.limit
                ),
                correlation_id,
            )
            .with_remediation(
                "Stop another agent, or raise resources.max_active_processes in config.json.",
            ));
        }
        *in_use += 1;
        Ok(ProcessReservation {
            slots: Arc::clone(self),
        })
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    pub fn in_use(&self) -> usize {
        *self.in_use.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One slot, held by the Session it was requested for and released exactly
/// once, when dropped.
#[derive(Debug)]
pub struct ProcessReservation {
    slots: Arc<ProcessSlots>,
}

impl Drop for ProcessReservation {
    fn drop(&mut self) {
        let mut in_use = self
            .slots
            .in_use
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *in_use -= 1;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Barrier, Mutex};
    use std::thread;
    use std::time::Duration;

    use super::*;
    use crate::testing::SequentialIds;

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    #[test]
    fn a_request_over_the_limit_is_refused_with_the_usage_and_the_way_out() {
        let slots = ProcessSlots::new(2);
        let first = slots.request(&cid()).unwrap();
        let _second = slots.request(&cid()).unwrap();

        let error = slots.request(&cid()).unwrap_err();

        assert_eq!(error.code(), "resource.limit_reached");
        assert_eq!(error.category(), ErrorCategory::User);
        assert_eq!(
            error.message(),
            "2 of 2 runtime processes are already active"
        );
        assert!(
            error
                .remediation()
                .unwrap()
                .contains("resources.max_active_processes")
        );
        assert_eq!((slots.in_use(), slots.limit()), (2, 2));

        drop(first);
        assert_eq!(slots.in_use(), 1);
        slots.request(&cid()).unwrap();
    }

    /// Many threads taking and giving back slots never hold more than the
    /// limit together, and every slot taken is given back exactly once.
    #[test]
    fn concurrent_requests_never_exceed_the_limit_and_every_slot_is_released_once() {
        const LIMIT: usize = 3;
        const THREADS: usize = 16;
        let slots = ProcessSlots::new(LIMIT);
        let barrier = Barrier::new(THREADS);
        let holding = AtomicUsize::new(0);
        let peak = Mutex::new(0);
        let granted = AtomicUsize::new(0);

        thread::scope(|scope| {
            for _ in 0..THREADS {
                let (slots, barrier, holding, peak, granted) =
                    (&slots, &barrier, &holding, &peak, &granted);
                scope.spawn(move || {
                    barrier.wait();
                    for _ in 0..100 {
                        if let Ok(reservation) = slots.request(&cid()) {
                            granted.fetch_add(1, Ordering::SeqCst);
                            let now = holding.fetch_add(1, Ordering::SeqCst) + 1;
                            let mut peak = peak.lock().unwrap();
                            *peak = (*peak).max(now);
                            drop(peak);
                            thread::sleep(Duration::from_micros(50));
                            holding.fetch_sub(1, Ordering::SeqCst);
                            drop(reservation);
                        }
                    }
                });
            }
        });

        assert!(*peak.lock().unwrap() <= LIMIT);
        assert!(granted.load(Ordering::SeqCst) > 0);
        assert_eq!(slots.in_use(), 0, "every reservation was released once");
    }
}
