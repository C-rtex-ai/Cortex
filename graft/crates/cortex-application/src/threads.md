# crates/cortex-application/src/threads.rs

- Spawn · type · L13-L13 — pub(crate) type Spawn = fn(&str, Box<dyn FnOnce() + Send>) -> io::Result<()>;
- os_thread · function · L16-L21 — pub(crate) fn os_thread(name: &str, work: Box<dyn FnOnce() + Send>) -> io::Result<()>
- refused_thread · function · L25-L27 — pub(crate) fn refused_thread(_name: &str, _work: Box<dyn FnOnce() + Send>) -> io::Result<()>
- on_a_thread_or_here · function · L33-L54 — pub(crate) fn on_a_thread_or_here(
- take · function · L56-L58 — fn take<F>(slot: &Mutex<Option<F>>) -> Option<F>
- tests · module · L61-L106 — mod tests
- work_goes_to_a_thread_of_its_own_when_the_os_gives_one · function · L68-L79 — fn work_goes_to_a_thread_of_its_own_when_the_os_gives_one()
- work_that_panics_when_run_here_does_not_unwind_into_the_caller · function · L82-L88 — fn work_that_panics_when_run_here_does_not_unwind_into_the_caller()
- work_runs_here_once_when_the_os_refuses_a_thread · function · L91-L105 — fn work_runs_here_once_when_the_os_refuses_a_thread()
