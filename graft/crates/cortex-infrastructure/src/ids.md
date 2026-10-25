# crates/cortex-infrastructure/src/ids.rs

- UuidV7Ids · struct · L9-L9 — pub struct UuidV7Ids;
- new_id · function · L12-L14 — fn new_id(&self) -> String
- since_epoch · function · L21-L26 — fn since_epoch(now: SystemTime) -> Duration
- uuid_v7_at · function · L31-L38 — fn uuid_v7_at(since_epoch: Duration) -> Uuid
- COUNTER · constant · L32-L32 — static COUNTER: Mutex<ContextV7> = Mutex::new(ContextV7::new());
- tests · module · L41-L86 — mod tests
- generates_unique_uuid_v7_identifiers · function · L47-L54 — fn generates_unique_uuid_v7_identifiers()
- identifiers_made_one_after_the_other_sort_in_that_order · function · L57-L63 — fn identifiers_made_one_after_the_other_sort_in_that_order()
- a_clock_before_1970_still_makes_unique_valid_identifiers · function · L66-L78 — fn a_clock_before_1970_still_makes_unique_valid_identifiers()
- a_clock_after_1970_is_read_as_the_time_since_it · function · L81-L85 — fn a_clock_after_1970_is_read_as_the_time_since_it()
