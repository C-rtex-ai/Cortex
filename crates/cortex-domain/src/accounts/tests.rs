//! Cases ported from ccswap's `tests/test_autoswitch.py` and
//! `tests/test_oauth.py` (MIT, see `third_party/ccswap/LICENSE`), on
//! simulated readings.

use super::*;

const NOW_MS: i64 = 1_800_000_000_000;
const HOUR: i64 = 3_600;

fn now() -> Timestamp {
    Timestamp::from_unix_millis(NOW_MS)
}

fn after(seconds_ahead: i64) -> Timestamp {
    Timestamp::from_unix_millis(NOW_MS + seconds_ahead * 1000)
}

/// A reading with a 5-hour and a weekly window: (used %, seconds to reset).
fn reading(five: (f64, i64), week: (f64, i64)) -> UsageReading {
    UsageReading {
        windows: vec![
            UsageWindow::new(five.0, Some(300), Some(after(five.1))).unwrap(),
            UsageWindow::new(week.0, Some(10_080), Some(after(week.1))).unwrap(),
        ],
        amounts: Vec::new(),
        plan: None,
        consumption: None,
        balance_usd: None,
        policy: None,
        observed_at: now(),
    }
}

fn used(pct: f64) -> UsageReading {
    reading((pct, 2 * HOUR), (pct / 2.0, 90 * HOUR))
}

fn standing<'a>(id: &'a str, reading: Option<&'a UsageReading>) -> Standing<'a> {
    Standing {
        account_id: id,
        usable: true,
        reading,
        live_sessions: 0,
    }
}

fn switch(to: &str, trigger: Trigger) -> Decision {
    Decision::Switch {
        to: to.to_owned(),
        trigger,
    }
}

#[test]
fn headroom_is_that_of_the_most_used_window_still_running() {
    let weekly_binds = reading((20.0, HOUR), (70.0, 90 * HOUR));
    assert_eq!(headroom(Some(&weekly_binds), now()), Some(30.0));
    // The 5-hour window reset: only the weekly one still says something.
    let rolled_over = reading((99.0, -1), (40.0, 90 * HOUR));
    assert_eq!(headroom(Some(&rolled_over), now()), Some(60.0));
    assert_eq!(headroom(None, now()), None);
}

#[test]
fn a_scoped_window_does_not_gate_but_a_refusal_does() {
    let mut with_model = used(10.0);
    with_model
        .windows
        .push(UsageWindow::named("Fable", 100.0, None, None).unwrap());
    assert_eq!(headroom(Some(&with_model), now()), Some(90.0));
    with_model.windows.push(rejected_window(after(60)).unwrap());
    assert_eq!(headroom(Some(&with_model), now()), Some(0.0));
    assert_eq!(limiting_reset(Some(&with_model), now()), Some(after(60)));
}

#[test]
fn a_new_session_goes_to_the_account_with_the_most_left() {
    let (half, light) = (used(50.0), used(10.0));
    let accounts = [standing("a", Some(&half)), standing("b", Some(&light))];
    let settings = AccountSettings::default();
    assert_eq!(pick_for_session(&accounts, &settings, now()), Some("b"));
}

#[test]
fn parallel_sessions_spread_over_accounts() {
    let (half, light) = (used(50.0), used(10.0));
    let mut accounts = [standing("a", Some(&half)), standing("b", Some(&light))];
    accounts[1].live_sessions = 1;
    let settings = AccountSettings::default();
    assert_eq!(pick_for_session(&accounts, &settings, now()), Some("a"));
}

#[test]
fn a_new_session_skips_spent_and_unusable_accounts_and_reports_none_left() {
    let (full, near, light) = (used(100.0), used(95.0), used(10.0));
    let mut refused = standing("refused", Some(&light));
    refused.usable = false;
    let settings = AccountSettings::default();
    let accounts = [
        standing("full", Some(&full)),
        refused.clone(),
        standing("near", Some(&near)),
    ];
    // Nothing under the threshold: the one with something left.
    assert_eq!(pick_for_session(&accounts, &settings, now()), Some("near"));
    assert_eq!(
        pick_for_session(&[standing("full", Some(&full)), refused], &settings, now()),
        None
    );
}

#[test]
fn it_stays_under_the_threshold_and_leaves_at_it_for_the_best() {
    let (calm, hot, half, light) = (used(60.0), used(92.0), used(50.0), used(5.0));
    let others = [
        standing("half", Some(&half)),
        standing("light", Some(&light)),
    ];
    let settings = AccountSettings::default();
    assert_eq!(
        decide(
            &standing("a", Some(&calm)),
            &others,
            &settings,
            false,
            now()
        ),
        Decision::Stay
    );
    assert_eq!(
        decide(&standing("a", Some(&hot)), &others, &settings, false, now()),
        switch("light", Trigger::Proactive)
    );
}

#[test]
fn a_target_must_beat_the_current_account_by_the_hysteresis() {
    let (hot, barely) = (used(91.0), used(89.0));
    let others = [standing("barely", Some(&barely))];
    let settings = AccountSettings::default();
    assert_eq!(
        decide(&standing("a", Some(&hot)), &others, &settings, false, now()),
        Decision::Stay
    );
}

#[test]
fn the_cooldown_holds_a_proactive_switch_but_not_an_escape() {
    let (hot, full, light) = (used(95.0), used(100.0), used(5.0));
    let others = [standing("light", Some(&light))];
    let settings = AccountSettings::default();
    assert_eq!(
        decide(&standing("a", Some(&hot)), &others, &settings, true, now()),
        Decision::Stay
    );
    assert_eq!(
        decide(&standing("a", Some(&full)), &others, &settings, true, now()),
        switch("light", Trigger::AtLimit)
    );
}

#[test]
fn a_refused_account_fails_over_even_onto_an_unmeasured_one() {
    let mut current = standing("a", None);
    current.usable = false;
    let others = [standing("new", None)];
    assert_eq!(
        decide(&current, &others, &AccountSettings::default(), false, now()),
        switch("new", Trigger::Failover)
    );
}

#[test]
fn an_unknown_current_account_is_left_alone() {
    let light = used(5.0);
    let others = [standing("light", Some(&light))];
    assert_eq!(
        decide(
            &standing("a", None),
            &others,
            &AccountSettings::default(),
            false,
            now()
        ),
        Decision::Stay
    );
}

#[test]
fn every_account_spent_reports_the_first_reset() {
    let sooner = reading((100.0, HOUR), (10.0, 90 * HOUR));
    let later = reading((100.0, 3 * HOUR), (10.0, 90 * HOUR));
    let others = [standing("b", Some(&sooner))];
    assert_eq!(
        decide(
            &standing("a", Some(&later)),
            &others,
            &AccountSettings::default(),
            false,
            now()
        ),
        Decision::Exhausted {
            next_reset: Some(after(HOUR))
        }
    );
}

#[test]
fn with_every_account_over_the_threshold_it_goes_where_quota_returns_first() {
    // ccswap #202: weekly-bound days out, a peer's 5-hour window back soon.
    let weekly_bound = reading((50.0, HOUR), (94.0, 100 * HOUR));
    let back_soon = reading((95.0, 480), (20.0, 100 * HOUR));
    let others = [standing("soon", Some(&back_soon))];
    let settings = AccountSettings::default();
    assert_eq!(
        decide(
            &standing("a", Some(&weekly_bound)),
            &others,
            &settings,
            false,
            now()
        ),
        switch("soon", Trigger::Proactive)
    );
    // The return leg is refused: the account left is now the distant one.
    let others = [standing("a", Some(&weekly_bound))];
    assert_eq!(
        decide(
            &standing("soon", Some(&back_soon)),
            &others,
            &settings,
            false,
            now()
        ),
        Decision::Stay
    );
}

#[test]
fn two_accounts_far_from_reset_do_not_ping_pong() {
    // ccswap: 8 points back in 109 h against 3 points back in 3.5 h.
    let far = reading((10.0, HOUR), (92.0, 109 * HOUR));
    let near = reading((97.0, 7 * HOUR / 2), (10.0, 109 * HOUR));
    let settings = AccountSettings::default();
    let first = decide(
        &standing("far", Some(&far)),
        &[standing("near", Some(&near))],
        &settings,
        false,
        now(),
    );
    assert_eq!(first, switch("near", Trigger::Proactive));
    assert_eq!(
        decide(
            &standing("near", Some(&near)),
            &[standing("far", Some(&far))],
            &settings,
            false,
            now()
        ),
        Decision::Stay
    );
}

#[test]
fn consume_first_spends_the_weekly_window_that_resets_soonest() {
    let current = reading((10.0, HOUR), (20.0, 100 * HOUR));
    let sooner = reading((10.0, HOUR), (60.0, 20 * HOUR));
    let settings = AccountSettings {
        strategy: Strategy::ConsumeFirst,
        ..AccountSettings::default()
    };
    assert_eq!(
        decide(
            &standing("a", Some(&current)),
            &[standing("sooner", Some(&sooner))],
            &settings,
            false,
            now()
        ),
        switch("sooner", Trigger::ConsumeFirst)
    );
}
