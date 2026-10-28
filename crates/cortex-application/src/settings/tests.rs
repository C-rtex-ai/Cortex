//! Settings through the Core (S13.1): defaults, persistence across a restart,
//! an unreadable record, and validation against the registry.

use std::sync::Arc;

use cortex_domain::settings::CoreSettings;
use cortex_domain::testing::{FakeRuntime, FakeRuntimeRegistry, InMemorySettings};

use crate::fixture::{Fixture, RUNTIME, Routing};

const SWITCHING: &str = "switching-runtime";

fn over(settings: Arc<InMemorySettings>) -> Fixture {
    Fixture::with_routing(
        FakeRuntimeRegistry::with([RUNTIME]).with_runtime(FakeRuntime::switching(SWITCHING)),
        Routing {
            settings,
            router: None,
        },
    )
}

fn on(model: &str) -> CoreSettings {
    CoreSettings {
        automatic_decisions: true,
        default_model: model.to_owned(),
    }
}

#[test]
fn with_nothing_saved_the_defaults_apply_and_the_registry_models_are_offered() {
    let store = Arc::new(InMemorySettings::default());
    let fixture = over(store.clone());

    let view = fixture.api.settings().unwrap();

    assert_eq!(view.settings, CoreSettings::default());
    assert_eq!(view.models, ["sonnet", "opus", "haiku"]);
    assert_eq!(view.router.state, "not_configured");
    assert_eq!(view.problem, None);
    assert_eq!(store.saves(), 0, "reading saves nothing");
}

#[test]
fn a_change_is_saved_applied_at_once_published_and_kept_across_a_restart() {
    let store = Arc::new(InMemorySettings::default());
    let fixture = over(store.clone());

    let view = fixture.api.update_settings(on("opus")).unwrap();

    assert_eq!(view.settings, on("opus"));
    assert_eq!(store.saved(), Some(on("opus")));
    assert_eq!(fixture.api.settings().unwrap().settings, on("opus"));
    let published = fixture.bus.published();
    let changed = published
        .iter()
        .find(|event| event.event_type == "settings.changed")
        .expect("the change is published");
    assert_eq!(changed.payload["automatic_decisions"], true);
    assert_eq!(changed.payload["default_model"], "opus");
    drop(fixture);

    let restarted = over(store);
    assert_eq!(restarted.api.settings().unwrap().settings, on("opus"));
}

#[test]
fn an_unreadable_record_keeps_the_defaults_and_says_why_until_saved_again() {
    let store = Arc::new(InMemorySettings::with(on("haiku")));
    store.set_unreadable(true);
    let fixture = over(store.clone());

    let view = fixture.api.settings().unwrap();
    assert_eq!(view.settings, CoreSettings::default());
    assert!(view.problem.is_some());
    assert!(
        fixture
            .log
            .records()
            .iter()
            .any(|record| record.event == "settings.unreadable")
    );

    store.set_unreadable(false);
    let view = fixture.api.update_settings(on("sonnet")).unwrap();
    assert_eq!(view.problem, None);
    assert_eq!(store.saved(), Some(on("sonnet")));
}

#[test]
fn a_default_model_outside_the_registry_is_refused_and_nothing_changes() {
    let store = Arc::new(InMemorySettings::default());
    let fixture = over(store.clone());

    for model in ["gpt-5", "Opus", ""] {
        let error = fixture.api.update_settings(on(model)).unwrap_err();
        assert_eq!(error.code(), "settings.invalid", "{model:?}");
    }
    assert_eq!(store.saves(), 0);
    assert_eq!(
        fixture.api.settings().unwrap().settings,
        CoreSettings::default()
    );
}

#[test]
fn without_a_runtime_that_switches_models_none_is_offered_and_the_toggle_still_works() {
    let fixture = Fixture::new();

    let view = fixture.api.settings().unwrap();
    assert!(view.models.is_empty());

    let view = fixture.api.update_settings(on("sonnet")).unwrap();
    assert!(view.settings.automatic_decisions);
}
