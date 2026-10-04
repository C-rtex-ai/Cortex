use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cortex_domain::event::{Event, EventSubscriber, Subscription};
use cortex_domain::ports::{EventBusPort, LogLevel, LogPort, LogRecord};

const MODULE: &str = "infrastructure.event_bus";

type Entries = Vec<(u64, Arc<dyn EventSubscriber>)>;

/// Delivers each event synchronously, on the publisher's thread, to the
/// subscribers present when it was published, in subscription order (Plan
/// §18.6; backpressure and coalescing arrive with V2). A subscriber that
/// returns an error or panics is logged, without the payload, and skipped: it
/// never reaches the publisher or the other subscribers. No lock is held while
/// subscribers run, so they may publish, subscribe and unsubscribe.
pub struct InMemoryEventBus {
    log: Arc<dyn LogPort>,
    subscribers: Arc<Mutex<Entries>>,
    next_id: AtomicU64,
}

impl InMemoryEventBus {
    pub fn new(log: Arc<dyn LogPort>) -> Self {
        Self {
            log,
            subscribers: Arc::default(),
            next_id: AtomicU64::new(0),
        }
    }
}

impl EventBusPort for InMemoryEventBus {
    fn publish(&self, event: Event) {
        let snapshot: Vec<_> = lock(&self.subscribers)
            .iter()
            .map(|(_, subscriber)| Arc::clone(subscriber))
            .collect();
        for subscriber in snapshot {
            let reason = match catch_unwind(AssertUnwindSafe(|| subscriber.on_event(&event))) {
                Ok(Ok(())) => continue,
                Ok(Err(error)) => error.code().to_owned(),
                Err(panic) => panic_message(panic.as_ref()),
            };
            self.log.log(
                LogRecord::new(
                    LogLevel::Warn,
                    MODULE,
                    "event_bus.subscriber_failed",
                    &event.correlation_id,
                )
                .field("event_type", event.event_type)
                .field("event_id", event.event_id.as_str())
                .field("reason", reason),
            );
        }
    }

    fn subscribe(&self, subscriber: Arc<dyn EventSubscriber>) -> Subscription {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        lock(&self.subscribers).push((id, subscriber));
        let subscribers = Arc::downgrade(&self.subscribers);
        Subscription::new(move || {
            let Some(subscribers) = subscribers.upgrade() else {
                return;
            };
            let removed = {
                let mut entries = lock(&subscribers);
                let index = entries.iter().position(|(entry_id, _)| *entry_id == id);
                index.map(|index| entries.remove(index))
            };
            // The subscriber may own another Subscription, whose cancellation
            // locks the list again: it must be dropped after the lock is released.
            drop(removed);
        })
    }
}

fn lock(subscribers: &Mutex<Entries>) -> MutexGuard<'_, Entries> {
    subscribers.lock().unwrap_or_else(PoisonError::into_inner)
}

fn panic_message(panic: &(dyn Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "subscriber panicked".to_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use cortex_domain::error::{CortexError, ErrorCategory};
    use cortex_domain::ids::{CorrelationId, EventId};
    use cortex_domain::ports::LogValue;
    use cortex_domain::testing::SequentialIds;
    use cortex_domain::time::Timestamp;
    use serde_json::json;

    use super::*;

    #[derive(Default)]
    struct RecordingLog(Mutex<Vec<LogRecord>>);

    impl LogPort for RecordingLog {
        fn log(&self, record: LogRecord) {
            self.0.lock().unwrap().push(record);
        }
    }

    type Seen = Arc<Mutex<Vec<String>>>;

    fn event(event_type: &'static str) -> Event {
        Event {
            event_id: EventId::from_string("evt-1"),
            event_type,
            timestamp: Timestamp::from_unix_millis(0),
            source: "test",
            correlation_id: CorrelationId::generate(&SequentialIds::new("corr")),
            payload: json!({ "private": "do-not-log-this" }),
        }
    }

    /// Subscriber that notes `"<name>:<event type>"` for every event it gets.
    fn recorder(name: &'static str, seen: &Seen) -> Arc<dyn EventSubscriber> {
        let seen = Arc::clone(seen);
        Arc::new(move |event: &Event| {
            seen.lock()
                .unwrap()
                .push(format!("{name}:{}", event.event_type));
            Ok(())
        })
    }

    fn seen_by(seen: &Seen) -> Vec<String> {
        seen.lock().unwrap().clone()
    }

    fn bus() -> (Arc<InMemoryEventBus>, Arc<RecordingLog>) {
        let log = Arc::new(RecordingLog::default());
        (Arc::new(InMemoryEventBus::new(log.clone())), log)
    }

    /// Runs `action` on another thread so a deadlock fails the test instead
    /// of hanging it.
    fn finishes<T: Send + 'static>(action: impl FnOnce() -> T + Send + 'static) -> T {
        let (done, finished) = mpsc::channel();
        thread::spawn(move || done.send(action()));
        finished
            .recv_timeout(Duration::from_secs(10))
            .expect("the action deadlocked or panicked")
    }

    #[test]
    fn delivers_each_event_to_every_subscriber_in_subscription_and_publication_order() {
        let (bus, _log) = bus();
        let seen = Seen::default();
        let _first = bus.subscribe(recorder("first", &seen));
        let _second = bus.subscribe(recorder("second", &seen));

        bus.publish(event("one"));
        bus.publish(event("two"));

        assert_eq!(
            seen_by(&seen),
            ["first:one", "second:one", "first:two", "second:two"]
        );
    }

    #[test]
    fn a_failing_or_panicking_subscriber_does_not_affect_the_others_or_the_publisher() {
        let (bus, log) = bus();
        let seen = Seen::default();
        let _before = bus.subscribe(recorder("before", &seen));
        let _failing = bus.subscribe(Arc::new(|event: &Event| -> Result<(), CortexError> {
            Err(CortexError::new(
                "test.subscriber_error",
                ErrorCategory::Internal,
                "subscriber failed",
                &event.correlation_id,
            ))
        }));
        let _panicking = bus.subscribe(Arc::new(|_: &Event| -> Result<(), CortexError> {
            panic!("subscriber exploded")
        }));
        let _after = bus.subscribe(recorder("after", &seen));
        let published = event("agent.ready");

        bus.publish(published.clone());
        bus.publish(event("agent.stopped"));

        assert_eq!(
            seen_by(&seen),
            [
                "before:agent.ready",
                "after:agent.ready",
                "before:agent.stopped",
                "after:agent.stopped"
            ],
            "the bus keeps delivering after a subscriber failed"
        );
        let records = log.0.lock().unwrap();
        assert_eq!(records.len(), 4);
        for record in records.iter() {
            assert_eq!(record.level, LogLevel::Warn);
            assert_eq!(record.module, "infrastructure.event_bus");
            assert_eq!(record.event, "event_bus.subscriber_failed");
            assert_eq!(record.correlation_id, published.correlation_id);
        }
        assert_eq!(
            records[0].fields,
            [
                ("event_type", LogValue::Text("agent.ready".to_owned())),
                ("event_id", LogValue::Text("evt-1".to_owned())),
                ("reason", LogValue::Text("test.subscriber_error".to_owned())),
            ]
        );
        assert_eq!(
            records[1].fields[2],
            ("reason", LogValue::Text("subscriber exploded".to_owned()))
        );
        assert!(
            !format!("{records:?}").contains("do-not-log-this"),
            "the payload must never be logged"
        );
    }

    #[test]
    fn dropping_the_subscription_stops_delivery_to_that_subscriber_only() {
        let (bus, _log) = bus();
        let seen = Seen::default();
        let dropped = bus.subscribe(recorder("dropped", &seen));
        let _kept = bus.subscribe(recorder("kept", &seen));
        bus.publish(event("one"));

        drop(dropped);
        bus.publish(event("two"));

        assert_eq!(seen_by(&seen), ["dropped:one", "kept:one", "kept:two"]);
    }

    #[test]
    fn a_subscriber_can_publish_subscribe_and_unsubscribe_while_handling_an_event() {
        let (bus, _log) = bus();
        let seen = Seen::default();
        let own_subscription = Arc::new(Mutex::new(None::<Subscription>));
        let late_subscription = Arc::new(Mutex::new(None::<Subscription>));
        let reentrant = {
            let (bus, seen) = (Arc::downgrade(&bus), Arc::clone(&seen));
            let (own, late) = (
                Arc::clone(&own_subscription),
                Arc::clone(&late_subscription),
            );
            move |received: &Event| {
                seen.lock()
                    .unwrap()
                    .push(format!("reentrant:{}", received.event_type));
                if received.event_type == "first" {
                    let bus = bus.upgrade().expect("the bus outlives the publish call");
                    *late.lock().unwrap() = Some(bus.subscribe(recorder("late", &seen)));
                    bus.publish(event("second"));
                    own.lock().unwrap().take();
                }
                Ok(())
            }
        };
        *own_subscription.lock().unwrap() = Some(bus.subscribe(Arc::new(reentrant)));

        let publisher = Arc::clone(&bus);
        finishes(move || publisher.publish(event("first")));
        bus.publish(event("third"));

        assert_eq!(
            seen_by(&seen),
            [
                "reentrant:first",
                "reentrant:second",
                "late:second",
                "late:third"
            ],
            "a subscriber added during delivery only sees later events, and one that \
             unsubscribed itself sees nothing more"
        );
    }

    struct OwnsSubscription {
        _inner: Subscription,
    }

    impl EventSubscriber for OwnsSubscription {
        fn on_event(&self, _event: &Event) -> Result<(), CortexError> {
            Ok(())
        }
    }

    #[test]
    fn cancelling_a_subscription_whose_subscriber_owns_another_one_does_not_deadlock() {
        let (bus, _log) = bus();
        let seen = Seen::default();
        let inner = bus.subscribe(recorder("inner", &seen));
        let outer = bus.subscribe(Arc::new(OwnsSubscription { _inner: inner }));

        finishes(move || drop(outer));
        bus.publish(event("one"));

        assert!(seen_by(&seen).is_empty());
    }
}
