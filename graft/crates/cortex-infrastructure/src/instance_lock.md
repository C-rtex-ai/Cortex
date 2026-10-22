# crates/cortex-infrastructure/src/instance_lock.rs

- LOCK_FILE_NAME · constant · L7-L7 — const LOCK_FILE_NAME: &str = "cortex.lock";
- InstanceLock · struct · L12-L14 — pub struct InstanceLock
- acquire · function · L17-L52 — pub fn acquire(data_dir: &Path, correlation_id: &CorrelationId) -> Result<Self, CortexError>
- FILE_SHARE_READ · constant · L26-L26 — const FILE_SHARE_READ: u32 = 0x1;
- FILE_SHARE_WRITE · constant · L27-L27 — const FILE_SHARE_WRITE: u32 = 0x2;
- drop · function · L56-L61 — fn drop(&mut self)
- lock_failed · function · L64-L72 — fn lock_failed(path: &Path, correlation_id: &CorrelationId) -> CortexError
- tests · module · L75-L123 — mod tests
- FixedId · struct · L80-L80 — struct FixedId;
- new_id · function · L83-L85 — fn new_id(&self) -> String
- refuses_a_second_owner_until_the_first_releases · function · L89-L108 — fn refuses_a_second_owner_until_the_first_releases()
- the_held_lock_file_cannot_be_deleted_to_steal_ownership · function · L112-L122 — fn the_held_lock_file_cannot_be_deleted_to_steal_ownership()
