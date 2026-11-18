//! Usage Monitor (ADR 0042): what is left of each runtime CLI's plan limits.
//!
//! Every value here was read from the CLI itself, through an interface the
//! vendor ships (Codex's app-server, Claude Code's status line, OpenCode's
//! `stats`). A CLI that reports nothing is [`UsageUnavailable`]: Cortex never
//! estimates, extrapolates or fills in a number. A value that does not make
//! sense (a percentage outside 0..=100, a reset time that is not a date) is
//! dropped, never clamped into one that does.
//!
//! The monitor knows nothing of Agents, Sessions or the Core's lifecycle: a
//! [`UsageSource`] reads a CLI's own account, with the sign-in the CLI already
//! has, and Cortex never sees that credential.

use std::time::Duration;

use crate::ids::CorrelationId;
use crate::time::Timestamp;

/// The latest epoch second Cortex accepts as a reset time (2100-01-01). A
/// larger number is a unit mistake (milliseconds), not a date.
const MAX_EPOCH_SECONDS: i64 = 4_102_444_800;

/// One limit of a plan: a share of it used so far, and when it starts over.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageWindow {
    used_percent: f64,
    duration_minutes: Option<u32>,
    resets_at: Option<Timestamp>,
}

impl UsageWindow {
    /// `None` when `used_percent` is not a finite number from 0 to 100: the
    /// window is then not reported at all.
    pub fn new(
        used_percent: f64,
        duration_minutes: Option<u32>,
        resets_at: Option<Timestamp>,
    ) -> Option<Self> {
        (used_percent.is_finite() && (0.0..=100.0).contains(&used_percent)).then_some(Self {
            used_percent,
            duration_minutes: duration_minutes.filter(|minutes| *minutes > 0),
            resets_at,
        })
    }

    pub fn used_percent(&self) -> f64 {
        self.used_percent
    }

    /// What is left, exactly `100 - used`.
    pub fn remaining_percent(&self) -> f64 {
        100.0 - self.used_percent
    }

    pub fn duration_minutes(&self) -> Option<u32> {
        self.duration_minutes
    }

    pub fn resets_at(&self) -> Option<Timestamp> {
        self.resets_at
    }

    /// The window's name, from its length: `5h`, `Weekly`, `Monthly`, `3d`.
    pub fn label(&self) -> String {
        match self.duration_minutes {
            None => "Limit".to_owned(),
            Some(10_080) => "Weekly".to_owned(),
            Some(minutes) if (40_320..=44_640).contains(&minutes) => "Monthly".to_owned(),
            Some(minutes) if minutes % 1_440 == 0 => format!("{}d", minutes / 1_440),
            Some(minutes) if minutes % 60 == 0 => format!("{}h", minutes / 60),
            Some(minutes) => format!("{minutes}m"),
        }
    }

    /// Whether the window started over by `now`: what it reported is then no
    /// longer true, and nothing says what it is now.
    pub fn is_over_at(&self, now: Timestamp) -> bool {
        self.resets_at.is_some_and(|at| at <= now)
    }
}

/// What a CLI used in a period, as it counts it locally.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageConsumption {
    pub period_days: u32,
    pub input_tokens: u64,
    /// Output and reasoning tokens.
    pub output_tokens: u64,
    pub cost_usd: Option<f64>,
}

/// Everything a CLI reported at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageReading {
    pub windows: Vec<UsageWindow>,
    /// The plan the CLI names (`free`, `plus`, ...), when it says.
    pub plan: Option<String>,
    pub consumption: Option<UsageConsumption>,
    /// When what is reported was true: the moment of the read, or of the
    /// snapshot the CLI left behind.
    pub observed_at: Timestamp,
}

impl UsageReading {
    /// The reading without the windows that started over by `now`; `None`
    /// when nothing real is left of it.
    pub fn current_at(&self, now: Timestamp) -> Option<Self> {
        let windows: Vec<_> = self
            .windows
            .iter()
            .filter(|window| !window.is_over_at(now))
            .cloned()
            .collect();
        (!windows.is_empty() || self.consumption.is_some()).then(|| Self {
            windows,
            ..self.clone()
        })
    }

    /// Whether a window started over by `now`, so a new read is due.
    pub fn has_window_over_at(&self, now: Timestamp) -> bool {
        self.windows.iter().any(|window| window.is_over_at(now))
    }
}

/// Why a CLI's usage cannot be shown. The reason is for people: it never
/// holds a credential, and an adapter that quotes the CLI clips it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageUnavailable {
    /// A stable name of the cause (`usage.not_installed`).
    pub code: &'static str,
    pub reason: String,
    /// What a person can do about it.
    pub hint: Option<String>,
    /// A command to copy, when the hint has one.
    pub command: Option<String>,
}

impl UsageUnavailable {
    pub fn new(code: &'static str, reason: impl Into<String>) -> Self {
        Self {
            code,
            reason: reason.into(),
            hint: None,
            command: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn with_command(mut self, command: impl Into<String>) -> Self {
        self.command = Some(command.into());
        self
    }
}

/// One CLI's usage, read through the interface its vendor ships (port).
pub trait UsageSource: Send + Sync {
    /// The runtime this reads, as the runtime registry names it.
    fn runtime_id(&self) -> &str;

    fn display_name(&self) -> &str;

    /// How long a read is kept before the next one.
    fn refresh_every(&self) -> Duration;

    /// How old a reading may be before it is shown as stale.
    fn fresh_for(&self) -> Duration;

    /// Reads the CLI's usage now, in bounded time. `Err` when the CLI reports
    /// none; a read never changes anything in the CLI.
    fn read(
        &self,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<UsageReading, UsageUnavailable>;
}

/// The date of an epoch second a CLI reported, `None` when it is not a
/// plausible date (see `MAX_EPOCH_SECONDS`).
pub fn timestamp_from_epoch_seconds(seconds: i64) -> Option<Timestamp> {
    (0 < seconds && seconds < MAX_EPOCH_SECONDS)
        .then(|| Timestamp::from_unix_millis(seconds * 1000))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> Timestamp {
        timestamp_from_epoch_seconds(seconds).unwrap()
    }

    #[test]
    fn a_percentage_outside_the_range_is_dropped_not_clamped() {
        for bad in [-0.1, 100.1, f64::NAN, f64::INFINITY, 250.0] {
            assert!(UsageWindow::new(bad, Some(300), None).is_none(), "{bad}");
        }
        for good in [0.0, 23.5, 100.0] {
            let window = UsageWindow::new(good, Some(300), None).unwrap();
            assert_eq!(window.used_percent(), good);
            assert_eq!(window.remaining_percent(), 100.0 - good);
        }
    }

    #[test]
    fn windows_are_named_after_their_length() {
        let label = |minutes| UsageWindow::new(1.0, minutes, None).unwrap().label();
        assert_eq!(label(Some(300)), "5h");
        assert_eq!(label(Some(10_080)), "Weekly");
        assert_eq!(label(Some(43_200)), "Monthly");
        assert_eq!(label(Some(4_320)), "3d");
        assert_eq!(label(Some(45)), "45m");
        assert_eq!(label(None), "Limit");
        assert_eq!(label(Some(0)), "Limit", "a zero length says nothing");
    }

    #[test]
    fn a_window_is_over_from_its_reset_on() {
        let window = UsageWindow::new(40.0, Some(300), Some(at(1_000))).unwrap();
        assert!(!window.is_over_at(at(999)));
        assert!(window.is_over_at(at(1_000)));
        let open = UsageWindow::new(40.0, Some(300), None).unwrap();
        assert!(
            !open.is_over_at(at(4_000_000_000)),
            "no reset time, never over"
        );
    }

    #[test]
    fn a_reading_loses_the_windows_that_started_over_and_nothing_else() {
        let reading = UsageReading {
            windows: vec![
                UsageWindow::new(90.0, Some(300), Some(at(1_000))).unwrap(),
                UsageWindow::new(10.0, Some(10_080), Some(at(9_000))).unwrap(),
            ],
            plan: Some("plus".to_owned()),
            consumption: None,
            observed_at: at(500),
        };
        let now = at(2_000);

        assert!(reading.has_window_over_at(now));
        let current = reading.current_at(now).unwrap();
        assert_eq!(current.windows.len(), 1);
        assert_eq!(current.windows[0].label(), "Weekly");
        assert_eq!(current.plan.as_deref(), Some("plus"));
        assert_eq!(current.observed_at, at(500));

        assert!(
            reading.current_at(at(9_000)).is_none(),
            "every window is over"
        );
    }

    #[test]
    fn a_reading_of_only_consumption_never_expires() {
        let reading = UsageReading {
            windows: Vec::new(),
            plan: None,
            consumption: Some(UsageConsumption {
                period_days: 7,
                input_tokens: 1,
                output_tokens: 2,
                cost_usd: None,
            }),
            observed_at: at(500),
        };
        assert!(reading.current_at(at(4_000_000_000)).is_some());
        assert!(!reading.has_window_over_at(at(4_000_000_000)));
    }

    #[test]
    fn an_epoch_that_is_not_a_date_is_refused() {
        assert_eq!(
            timestamp_from_epoch_seconds(1_797_526_142),
            Some(Timestamp::from_unix_millis(1_797_526_142_000))
        );
        for bad in [0, -5, 1_797_526_142_000, i64::MAX] {
            assert!(timestamp_from_epoch_seconds(bad).is_none(), "{bad}");
        }
    }
}
