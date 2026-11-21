//! The Usage Monitor over scripted sources and the fake clock: what is cached,
//! what is read when, and that one CLI's trouble stays its own.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};

use cortex_domain::testing::{FakeClock, SequentialIds};
use cortex_domain::usage::{UsageWindow, timestamp_from_epoch_seconds};

use super::*;
use crate::fixture::RecordingLog;
use crate::threads::refused_thread;

const PATIENCE: Duration = Duration::from_secs(5);
const START_MS: i64 = 1_800_000_000_000;
const EVERY: Duration = Duration::from_secs(300);
const FRESH: Duration = Duration::from_secs(900);

fn at(millis: i64) -> Timestamp {
    Timestamp::from_unix_millis(millis)
}

fn reading(observed_at: i64, used: f64, resets_at: Option<Timestamp>) -> UsageReading {
    UsageReading {
        windows: vec![UsageWindow::new(used, Some(300), resets_at).unwrap()],
        amounts: Vec::new(),
        plan: None,
        consumption: None,
        balance_usd: None,
        policy: None,
        observed_at: at(observed_at),
    }
}

/// A source that answers from a script, counts its reads and can be held.
struct Scripted {
    id: &'static str,
    answers: Mutex<VecDeque<Result<UsageReading, UsageUnavailable>>>,
    reads: AtomicUsize,
    gate: Mutex<bool>,
    opened: Condvar,
    panics: bool,
}

impl Scripted {
    fn new(id: &'static str, answers: Vec<Result<UsageReading, UsageUnavailable>>) -> Arc<Self> {
        Arc::new(Self {
            id,
            answers: Mutex::new(answers.into()),
            reads: AtomicUsize::new(0),
            gate: Mutex::new(true),
            opened: Condvar::new(),
            panics: false,
        })
    }

    fn panicking(id: &'static str) -> Arc<Self> {
        let source = Self::new(id, Vec::new());
        Arc::new(Self {
            panics: true,
            ..Arc::try_unwrap(source).ok().unwrap()
        })
    }

    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }

    fn hold(&self) {
        *self.gate.lock().unwrap() = false;
    }

    fn release(&self) {
        *self.gate.lock().unwrap() = true;
        self.opened.notify_all();
    }

    fn then(&self, answer: Result<UsageReading, UsageUnavailable>) {
        self.answers.lock().unwrap().push_back(answer);
    }
}

impl UsageSource for Scripted {
    fn runtime_id(&self) -> &str {
        self.id
    }

    fn display_name(&self) -> &str {
        self.id
    }

    fn refresh_every(&self) -> Duration {
        EVERY
    }

    fn fresh_for(&self) -> Duration {
        FRESH
    }

    fn read(
        &self,
        _now: Timestamp,
        _correlation_id: &CorrelationId,
    ) -> Result<UsageReading, UsageUnavailable> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let gate = self.gate.lock().unwrap();
        drop(self.opened.wait_while(gate, |open| !*open).unwrap());
        assert!(!self.panics, "the reader broke");
        self.answers.lock().unwrap().pop_front().unwrap_or_else(|| {
            Err(UsageUnavailable::new(
                "usage.script_ended",
                "no answer left",
            ))
        })
    }
}

struct Rig {
    monitor: Arc<UsageMonitor>,
    clock: Arc<FakeClock>,
    log: Arc<RecordingLog>,
}

fn rig(sources: Vec<Arc<Scripted>>) -> Rig {
    rig_with(sources, os_thread)
}

fn rig_with(sources: Vec<Arc<Scripted>>, spawn: Spawn) -> Rig {
    let clock = Arc::new(FakeClock::new(START_MS));
    let log = Arc::new(RecordingLog::default());
    let monitor = UsageMonitor::with_spawn(
        sources
            .into_iter()
            .map(|source| source as Arc<dyn UsageSource>)
            .collect(),
        clock.clone(),
        Arc::new(SequentialIds::new("usage")),
        log.clone(),
        spawn,
    );
    Rig {
        monitor,
        clock,
        log,
    }
}

impl Rig {
    /// The snapshot once every read has ended.
    fn settled(&self) -> UsageSnapshot {
        assert!(self.monitor.wait_until_idle(PATIENCE), "a read never ended");
        self.monitor.snapshot()
    }
}

fn available(runtime: &RuntimeUsage) -> (&UsageReading, bool, Option<&str>) {
    match &runtime.state {
        UsageState::Available {
            reading,
            stale,
            note,
        } => (reading, *stale, note.as_deref()),
        other => panic!("{} is not available: {other:?}", runtime.runtime_id),
    }
}

fn unavailable(runtime: &RuntimeUsage) -> &UsageUnavailable {
    match &runtime.state {
        UsageState::Unavailable(problem) => problem,
        other => panic!("{} is available or checking: {other:?}", runtime.runtime_id),
    }
}

#[test]
fn the_first_ask_does_not_wait_for_the_cli_and_the_next_has_its_reading() {
    let source = Scripted::new("codex", vec![Ok(reading(START_MS, 20.0, None))]);
    source.hold();
    let rig = rig(vec![source.clone()]);

    let first = rig.monitor.snapshot();

    assert_eq!(first.runtimes[0].state, UsageState::Checking);
    assert!(first.runtimes[0].refreshing);
    source.release();
    let settled = rig.settled();
    let (reading, stale, note) = available(&settled.runtimes[0]);
    assert_eq!(reading.windows[0].used_percent(), 20.0);
    assert!(!stale);
    assert_eq!(note, None);
    assert!(!settled.runtimes[0].refreshing);
}

#[test]
fn a_fresh_cache_is_not_read_again_until_the_source_says_so() {
    let source = Scripted::new(
        "codex",
        vec![
            Ok(reading(START_MS, 20.0, None)),
            Ok(reading(START_MS + 301_000, 35.0, None)),
        ],
    );
    let rig = rig(vec![source.clone()]);
    rig.monitor.snapshot();
    rig.settled();

    rig.clock.advance(299_000);
    rig.settled();
    assert_eq!(source.reads(), 1, "still inside the cache");

    rig.clock.advance(2_000);
    rig.monitor.snapshot();
    let settled = rig.settled();
    assert_eq!(source.reads(), 2);
    assert_eq!(
        available(&settled.runtimes[0]).0.windows[0].used_percent(),
        35.0
    );
}

#[test]
fn a_read_in_flight_is_not_started_twice_even_when_forced() {
    let source = Scripted::new("codex", vec![Ok(reading(START_MS, 20.0, None))]);
    source.hold();
    let rig = rig(vec![source.clone()]);

    rig.monitor.snapshot();
    rig.monitor.refresh();
    rig.monitor.refresh();
    source.release();
    rig.settled();

    assert_eq!(source.reads(), 1);
}

#[test]
fn a_refresh_reads_even_when_the_cache_is_fresh() {
    let source = Scripted::new(
        "codex",
        vec![
            Ok(reading(START_MS, 20.0, None)),
            Ok(reading(START_MS, 22.0, None)),
        ],
    );
    let rig = rig(vec![source.clone()]);
    rig.monitor.snapshot();
    rig.settled();

    rig.monitor.refresh();
    let settled = rig.settled();

    assert_eq!(source.reads(), 2);
    assert_eq!(
        available(&settled.runtimes[0]).0.windows[0].used_percent(),
        22.0
    );
}

#[test]
fn a_source_with_nothing_to_report_is_unavailable_with_its_reason() {
    let problem = UsageUnavailable::new("usage.not_signed_in", "Codex is not signed in")
        .with_hint("Run codex login")
        .with_command("codex login");
    let source = Scripted::new("codex", vec![Err(problem.clone())]);
    let rig = rig(vec![source]);
    rig.monitor.snapshot();

    let settled = rig.settled();

    assert_eq!(unavailable(&settled.runtimes[0]), &problem);
}

#[test]
fn a_failed_read_keeps_the_earlier_reading_with_the_reason_beside_it() {
    let source = Scripted::new(
        "codex",
        vec![
            Ok(reading(START_MS, 20.0, None)),
            Err(UsageUnavailable::new("usage.offline", "No network")),
        ],
    );
    let rig = rig(vec![source]);
    rig.monitor.snapshot();
    rig.settled();
    rig.clock.advance(301_000);
    rig.monitor.snapshot();

    let settled = rig.settled();

    let (reading, stale, note) = available(&settled.runtimes[0]);
    assert_eq!(
        reading.windows[0].used_percent(),
        20.0,
        "the number of the earlier read"
    );
    assert!(!stale, "five minutes old, fresh for fifteen");
    assert_eq!(note, Some("No network"));
}

#[test]
fn a_reading_older_than_the_source_keeps_it_fresh_is_marked_stale() {
    let source = Scripted::new(
        "claude-code",
        vec![Ok(reading(START_MS - 901_000, 50.0, None))],
    );
    let rig = rig(vec![source]);
    rig.monitor.snapshot();

    let settled = rig.settled();

    assert!(available(&settled.runtimes[0]).1);
}

#[test]
fn a_window_that_started_over_is_dropped_not_shown_as_it_was() {
    let resets = timestamp_from_epoch_seconds(START_MS / 1000 + 600).unwrap();
    let source = Scripted::new("codex", vec![Ok(reading(START_MS, 90.0, Some(resets)))]);
    let rig = rig(vec![source.clone()]);
    rig.monitor.snapshot();
    rig.settled();

    rig.clock.advance(601_000);
    // The reset passed: the 90% is no longer true, and the new read has no answer.
    let after = rig.monitor.snapshot();
    assert!(
        !matches!(after.runtimes[0].state, UsageState::Available { .. }),
        "{:?}",
        after.runtimes[0].state
    );
    let settled = rig.settled();

    assert_eq!(source.reads(), 2, "the reset made a new read due");
    assert_eq!(unavailable(&settled.runtimes[0]).code, "usage.script_ended");
}

#[test]
fn a_source_that_keeps_failing_is_not_started_at_every_ask() {
    let resets = timestamp_from_epoch_seconds(START_MS / 1000 + 100).unwrap();
    let source = Scripted::new("codex", vec![Ok(reading(START_MS, 90.0, Some(resets)))]);
    let rig = rig(vec![source.clone()]);
    rig.monitor.snapshot();
    rig.settled();
    rig.clock.advance(101_000);
    rig.monitor.snapshot();
    rig.settled();
    assert_eq!(source.reads(), 2);

    // Failed 1 s ago, with a window over: not due before the retry gap.
    for _ in 0..5 {
        rig.clock.advance(5_000);
        rig.monitor.snapshot();
        rig.settled();
    }
    assert_eq!(source.reads(), 2);

    rig.clock.advance(60_000);
    rig.monitor.snapshot();
    rig.settled();
    assert_eq!(source.reads(), 3);
}

#[test]
fn one_cli_failing_or_breaking_leaves_the_others_alone() {
    let healthy = Scripted::new("codex", vec![Ok(reading(START_MS, 10.0, None))]);
    let failing = Scripted::new(
        "opencode",
        vec![Err(UsageUnavailable::new("usage.none", "No limits"))],
    );
    let breaking = Scripted::panicking("claude-code");
    let rig = rig(vec![healthy, failing, breaking]);
    rig.monitor.snapshot();

    let settled = rig.settled();

    let ids: Vec<_> = settled
        .runtimes
        .iter()
        .map(|runtime| runtime.runtime_id.as_str())
        .collect();
    assert_eq!(
        ids,
        ["codex", "opencode", "claude-code"],
        "in registration order"
    );
    assert_eq!(
        available(&settled.runtimes[0]).0.windows[0].used_percent(),
        10.0
    );
    assert_eq!(unavailable(&settled.runtimes[1]).code, "usage.none");
    assert_eq!(
        unavailable(&settled.runtimes[2]).code,
        "usage.read_panicked"
    );
    assert!(settled.runtimes.iter().all(|runtime| !runtime.refreshing));
}

#[test]
fn a_thread_the_os_refuses_is_unavailable_and_not_stuck_reading() {
    let source = Scripted::new("codex", vec![Ok(reading(START_MS, 10.0, None))]);
    let rig = rig_with(vec![source.clone()], refused_thread);

    let snapshot = rig.monitor.snapshot();

    assert_eq!(unavailable(&snapshot.runtimes[0]).code, "usage.not_started");
    assert!(!snapshot.runtimes[0].refreshing);
    assert_eq!(source.reads(), 0);
    assert!(rig.monitor.wait_until_idle(PATIENCE));
}

#[test]
fn a_cause_is_logged_once_not_at_every_failed_read() {
    let down = || Err(UsageUnavailable::new("usage.offline", "No network"));
    let source = Scripted::new("codex", vec![down(), down()]);
    let rig = rig(vec![source.clone()]);
    rig.monitor.snapshot();
    rig.settled();
    rig.clock.advance(301_000);
    rig.monitor.snapshot();
    rig.settled();
    assert_eq!(source.reads(), 2);
    source.then(Err(UsageUnavailable::new("usage.other", "Other")));
    rig.clock.advance(301_000);
    rig.monitor.snapshot();
    rig.settled();

    let failures: Vec<_> = rig
        .log
        .records()
        .into_iter()
        .filter(|record| record.event == "usage.read_failed")
        .collect();
    assert_eq!(failures.len(), 2, "offline once, then the other cause");
}

#[test]
fn a_clock_that_went_back_reads_again() {
    let source = Scripted::new(
        "codex",
        vec![
            Ok(reading(START_MS, 10.0, None)),
            Ok(reading(START_MS - 3_600_000, 12.0, None)),
        ],
    );
    let rig = rig(vec![source.clone()]);
    rig.monitor.snapshot();
    rig.settled();

    rig.clock.set(START_MS - 3_600_000);
    rig.monitor.snapshot();
    rig.settled();

    assert_eq!(source.reads(), 2);
}

fn turn(input_tokens: u64, output_tokens: u64, cost_usd: Option<f64>) -> TurnUsage {
    TurnUsage {
        input_tokens,
        output_tokens,
        cost_usd,
    }
}

#[test]
fn the_turns_of_cortex_agents_add_up_per_runtime_since_the_monitor_started() {
    let claude = Scripted::new("claude-code", Vec::new());
    let codex = Scripted::new("codex", Vec::new());
    let rig = rig(vec![claude, codex]);
    rig.clock.advance(60_000);

    rig.monitor
        .record_turn("claude-code", &turn(58_216, 4, Some(0.011_645)));
    rig.monitor
        .record_turn("claude-code", &turn(58_419, 4, Some(0.003_826)));
    rig.monitor.record_turn("opencode", &turn(1, 1, None));

    let snapshot = rig.settled();
    assert_eq!(
        snapshot.runtimes.len(),
        2,
        "a runtime without a source is not listed"
    );
    let agents = snapshot.runtimes[0]
        .agents
        .as_ref()
        .expect("claude-code's turns");
    assert_eq!(
        (
            agents.since,
            agents.turns,
            agents.input_tokens,
            agents.output_tokens
        ),
        (at(START_MS), 2, 116_635, 8),
        "since the monitor started, not since the first turn"
    );
    assert!(
        (agents.cost_usd.unwrap() - 0.015_471).abs() < 1e-9,
        "{agents:?}"
    );
    assert_eq!(snapshot.runtimes[1].agents, None, "no turn on codex yet");
    assert_eq!(
        rig.monitor.agents_usage("opencode").map(|sum| sum.turns),
        Some(1)
    );
}

#[test]
fn a_turn_without_its_cost_leaves_the_sum_of_the_cost_unknown_and_counts_its_tokens() {
    let rig = rig(Vec::new());

    rig.monitor.record_turn("cursor", &turn(10, 2, Some(0.5)));
    rig.monitor.record_turn("cursor", &turn(5, 1, None));
    rig.monitor.record_turn("cursor", &turn(5, 1, Some(0.5)));

    let sum = rig.monitor.agents_usage("cursor").unwrap();
    assert_eq!(
        (sum.turns, sum.input_tokens, sum.output_tokens, sum.cost_usd),
        (3, 20, 4, None)
    );
}
