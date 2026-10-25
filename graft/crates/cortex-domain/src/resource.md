# crates/cortex-domain/src/resource.rs

- ProcessSlots · struct · L17-L20 — pub struct ProcessSlots
- new · function · L23-L28 — pub fn new(limit: usize) -> Arc<Self>
- request · function · L34-L57 — pub fn request(
- limit · function · L59-L61 — pub fn limit(&self) -> usize
- in_use · function · L63-L65 — pub fn in_use(&self) -> usize
- ProcessReservation · struct · L71-L73 — pub struct ProcessReservation
- drop · function · L76-L83 — fn drop(&mut self)
- tests · module · L87-L165 — mod tests
- cid · function · L96-L98 — fn cid() -> CorrelationId
- a_request_over_the_limit_is_refused_with_the_usage_and_the_way_out · function · L101-L125 — fn a_request_over_the_limit_is_refused_with_the_usage_and_the_way_out()
- concurrent_requests_never_exceed_the_limit_and_every_slot_is_released_once · function · L130-L164 — fn concurrent_requests_never_exceed_the_limit_and_every_slot_is_released_once()
- LIMIT · constant · L131-L131 — const LIMIT: usize = 3;
- THREADS · constant · L132-L132 — const THREADS: usize = 16;
