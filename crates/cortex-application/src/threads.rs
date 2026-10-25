//! Starting a thread is something the OS can refuse (no memory, no handles
//! left), and `thread::spawn` answers a refusal with a panic. A use case or a
//! shutdown cannot panic over it, so every thread of the Core starts through
//! `Builder::spawn` and its failure is handled where it happens. `Spawn` is the
//! seam: a board keeps one, so a test can make the OS refuse.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

/// Starts a detached thread named `name` that runs `work`.
pub(crate) type Spawn = fn(&str, Box<dyn FnOnce() + Send>) -> io::Result<()>;

/// The OS's own threads.
pub(crate) fn os_thread(name: &str, work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(work)
        .map(drop)
}

/// A thread the OS refuses.
#[cfg(test)]
pub(crate) fn refused_thread(_name: &str, _work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
    Err(io::Error::other("the OS refused to create a thread"))
}

/// Runs `work` on a thread of its own; if `spawn` cannot start one, runs it on
/// the calling thread and returns why. The work is never lost. A panic in the
/// work run here does not unwind into the caller, as the death of its own
/// thread would not have.
pub(crate) fn on_a_thread_or_here(
    spawn: Spawn,
    name: &str,
    work: impl FnOnce() + Send + 'static,
) -> Option<io::Error> {
    let slot = Arc::new(Mutex::new(Some(work)));
    let handed = Arc::clone(&slot);
    let started = spawn(
        name,
        Box::new(move || {
            if let Some(work) = take(&handed) {
                work();
            }
        }),
    );
    let error = started.err()?;
    // The thread never ran, so the work is still in the slot.
    if let Some(work) = take(&slot) {
        let _ = catch_unwind(AssertUnwindSafe(work));
    }
    Some(error)
}

fn take<F>(slot: &Mutex<Option<F>>) -> Option<F> {
    slot.lock().unwrap_or_else(PoisonError::into_inner).take()
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    #[test]
    fn work_goes_to_a_thread_of_its_own_when_the_os_gives_one() {
        let (done, finished) = mpsc::channel();
        let caller = thread::current().id();

        let refused = on_a_thread_or_here(os_thread, "test-thread", move || {
            done.send(thread::current().id()).unwrap();
        });

        assert!(refused.is_none());
        let ran_on = finished.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_ne!(ran_on, caller);
    }

    #[test]
    fn work_that_panics_when_run_here_does_not_unwind_into_the_caller() {
        let refused = on_a_thread_or_here(refused_thread, "test-thread", || {
            panic!("the work panics on purpose");
        });

        assert!(refused.is_some());
    }

    #[test]
    fn work_runs_here_once_when_the_os_refuses_a_thread() {
        let (done, finished) = mpsc::channel();
        let caller = thread::current().id();

        let refused = on_a_thread_or_here(refused_thread, "test-thread", move || {
            done.send(thread::current().id()).unwrap();
        });

        assert_eq!(
            refused.map(|error| error.to_string()).as_deref(),
            Some("the OS refused to create a thread")
        );
        assert_eq!(finished.try_recv().unwrap(), caller);
        assert!(finished.try_recv().is_err(), "the work ran once, not twice");
    }
}
