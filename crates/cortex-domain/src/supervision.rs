//! What the Supervisor measures of a running Execution (S12, ADR 0028): the
//! deadline its Task declares and, for a runtime that declares `heartbeat`,
//! the beats of its turn. The verdict is a pure function of the Execution's
//! start, the declared timeout, the latest beat and the clock, so a test moves
//! the clock and reads it.
//!
//! A runtime that does not declare `heartbeat` cannot be measured: its
//! liveness is [`Liveness::Unknown`], which is not a failure, and only the
//! timeout its Task declares ends it. An Execution with neither is not
//! supervised at all.

use crate::time::Timestamp;

/// A runtime that declares `heartbeat` reports a beat at least this often
/// while a turn runs.
pub const HEARTBEAT_INTERVAL_SECS: u64 = 30;
/// How many beats in a row may be missing before the Execution is `stalled`.
pub const HEARTBEAT_MISSES: u64 = 3;
/// The silence after which an Execution is `stalled`.
pub const HEARTBEAT_WINDOW_SECS: u64 = HEARTBEAT_INTERVAL_SECS * HEARTBEAT_MISSES;
/// The bounds of a Task's `timeout_secs`, both included.
pub const TIMEOUT_SECS_RANGE: (u32, u32) = (10, 86_400);

/// The cause codes of an attempt the Supervisor ended start with this.
pub const CAUSE_PREFIX: &str = "supervisor.";
pub const DEADLINE_EXCEEDED: &str = "supervisor.deadline_exceeded";
pub const HEARTBEAT_LOST: &str = "supervisor.heartbeat_lost";

/// Whether a running Execution is known to be alive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Liveness {
    /// Its runtime beat within the window.
    Alive,
    /// Its runtime declares `heartbeat` and was silent past the window.
    Stalled,
    /// Its runtime does not declare `heartbeat`: not measurable, and not a
    /// failure.
    Unknown,
}

impl Liveness {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Alive => "alive",
            Self::Stalled => "stalled",
            Self::Unknown => "unknown",
        }
    }
}

/// Why the Supervisor ends an Execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Breach {
    /// The Task's declared `timeout_secs` passed.
    Deadline,
    /// The runtime's beats stopped for the whole window.
    HeartbeatLost,
}

impl Breach {
    pub fn cause_code(self) -> &'static str {
        match self {
            Self::Deadline => DEADLINE_EXCEEDED,
            Self::HeartbeatLost => HEARTBEAT_LOST,
        }
    }

    /// The breach a cause code says, if the Supervisor gave it.
    pub fn from_cause_code(code: &str) -> Option<Self> {
        [Self::Deadline, Self::HeartbeatLost]
            .into_iter()
            .find(|breach| breach.cause_code() == code)
    }

    /// Why the Agent of the Execution is stopped, for people.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Deadline => "the attempt ran past the deadline its task declares",
            Self::HeartbeatLost => "the attempt's runtime stopped sending its heartbeat",
        }
    }
}

/// What the Core knows of the heartbeat of an Execution's runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Beat {
    /// The runtime does not declare `heartbeat`.
    Unsupported,
    /// It does; `last` is the latest beat of this Execution, if it sent one.
    Declared { last: Option<Timestamp> },
}

/// A running Execution, as far as supervising it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Watch {
    pub started_at: Timestamp,
    /// The Task's declared timeout; `None` declares none.
    pub timeout_secs: Option<u32>,
    pub beat: Beat,
}

/// The verdict on a [`Watch`] at one instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Assessment {
    pub liveness: Liveness,
    /// Set when a limit has passed: the first one passed is the cause.
    pub breach: Option<Breach>,
    /// Milliseconds until the first limit that has not passed yet; `None`
    /// without one (nothing is timed, or a limit already passed).
    pub next_in_ms: Option<u64>,
}

impl Watch {
    pub fn assess(&self, now: Timestamp) -> Assessment {
        let now = now.as_unix_millis();
        let started = self.started_at.as_unix_millis();
        let deadline = self.timeout_secs.map(|secs| {
            (
                Breach::Deadline,
                started.saturating_add(i64::from(secs) * 1_000),
            )
        });
        let silence = match self.beat {
            Beat::Unsupported => None,
            Beat::Declared { last } => Some((
                Breach::HeartbeatLost,
                last.map_or(started, Timestamp::as_unix_millis)
                    .saturating_add(i64::try_from(HEARTBEAT_WINDOW_SECS * 1_000).unwrap_or(0)),
            )),
        };
        let limits = || [deadline, silence].into_iter().flatten();
        let breach = limits()
            .filter(|(_, at)| *at <= now)
            .min_by_key(|(_, at)| *at)
            .map(|(breach, _)| breach);
        let liveness = match silence {
            None => Liveness::Unknown,
            Some((_, at)) if at <= now => Liveness::Stalled,
            Some(_) => Liveness::Alive,
        };
        let next_in_ms = match breach {
            Some(_) => None,
            None => limits()
                .map(|(_, at)| u64::try_from(at.saturating_sub(now)).unwrap_or(0))
                .min(),
        };
        Assessment {
            liveness,
            breach,
            next_in_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: i64 = 1_000_000;

    fn at(offset_secs: i64) -> Timestamp {
        Timestamp::from_unix_millis(START + offset_secs * 1_000)
    }

    fn watch(timeout_secs: Option<u32>, beat: Beat) -> Watch {
        Watch {
            started_at: at(0),
            timeout_secs,
            beat,
        }
    }

    #[test]
    fn a_runtime_without_heartbeat_and_a_task_without_timeout_is_unknown_and_never_breaks() {
        let watch = watch(None, Beat::Unsupported);

        for offset in [0, 600, 86_400 * 30] {
            assert_eq!(
                watch.assess(at(offset)),
                Assessment {
                    liveness: Liveness::Unknown,
                    breach: None,
                    next_in_ms: None,
                }
            );
        }
    }

    #[test]
    fn the_declared_timeout_ends_an_unmeasurable_execution_exactly_at_its_deadline() {
        let watch = watch(Some(60), Beat::Unsupported);

        let before = watch.assess(at(59));
        assert_eq!(before.liveness, Liveness::Unknown, "not measurable");
        assert_eq!(before.breach, None);
        assert_eq!(before.next_in_ms, Some(1_000));

        let due = watch.assess(at(60));
        assert_eq!(due.breach, Some(Breach::Deadline));
        assert_eq!(
            due.liveness,
            Liveness::Unknown,
            "a deadline is no verdict on liveness"
        );
        assert_eq!(due.next_in_ms, None);
        assert_eq!(watch.assess(at(3_600)).breach, Some(Breach::Deadline));
    }

    #[test]
    fn a_declared_heartbeat_is_alive_until_the_window_passes_and_a_beat_rearms_it() {
        let window = i64::try_from(HEARTBEAT_WINDOW_SECS).unwrap();
        let silent = watch(None, Beat::Declared { last: None });

        let alive = silent.assess(at(window - 1));
        assert_eq!(alive.liveness, Liveness::Alive);
        assert_eq!(alive.breach, None);
        assert_eq!(alive.next_in_ms, Some(1_000));
        let stalled = silent.assess(at(window));
        assert_eq!(stalled.liveness, Liveness::Stalled);
        assert_eq!(stalled.breach, Some(Breach::HeartbeatLost));

        let beat = Beat::Declared {
            last: Some(at(window - 1)),
        };
        let rearmed = Watch { beat, ..silent }.assess(at(window));
        assert_eq!(rearmed.liveness, Liveness::Alive);
        assert_eq!(rearmed.breach, None);
        assert_eq!(
            rearmed.next_in_ms,
            Some((HEARTBEAT_WINDOW_SECS - 1) * 1_000)
        );
    }

    #[test]
    fn the_first_limit_passed_is_the_cause_and_the_next_check_is_the_nearest_limit() {
        let window = i64::try_from(HEARTBEAT_WINDOW_SECS).unwrap();
        let silent = Beat::Declared { last: None };

        let short_timeout = watch(Some(30), silent);
        assert_eq!(short_timeout.assess(at(10)).next_in_ms, Some(20_000));
        assert_eq!(
            short_timeout.assess(at(window + 100)).breach,
            Some(Breach::Deadline),
            "the deadline passed first, though the silence did too"
        );

        let long_timeout = watch(Some(3_600), silent);
        assert_eq!(
            long_timeout.assess(at(window + 100)).breach,
            Some(Breach::HeartbeatLost)
        );
        assert_eq!(
            long_timeout.assess(at(window - 5)).next_in_ms,
            Some(5_000),
            "the silence is nearer than the deadline"
        );
    }

    #[test]
    fn a_clock_before_the_start_neither_breaks_nor_overflows() {
        let watch = Watch {
            started_at: Timestamp::from_unix_millis(i64::MAX - 10),
            timeout_secs: Some(u32::MAX),
            beat: Beat::Declared { last: None },
        };

        let early = watch.assess(Timestamp::from_unix_millis(0));

        assert_eq!(early.breach, None);
        assert_eq!(early.liveness, Liveness::Alive);
        assert!(early.next_in_ms.is_some());
    }

    #[test]
    fn the_causes_are_stable_codes_under_the_supervisor_prefix() {
        for breach in [Breach::Deadline, Breach::HeartbeatLost] {
            assert!(breach.cause_code().starts_with(CAUSE_PREFIX));
            assert_eq!(Breach::from_cause_code(breach.cause_code()), Some(breach));
            assert!(!breach.reason().is_empty());
        }
        assert_eq!(Breach::from_cause_code("supervisor.other"), None);
        assert_eq!(Breach::from_cause_code("runtime.turn_failed"), None);
        assert_eq!(Liveness::Unknown.as_str(), "unknown");
        assert_eq!(Liveness::Alive.as_str(), "alive");
        assert_eq!(Liveness::Stalled.as_str(), "stalled");
    }
}
