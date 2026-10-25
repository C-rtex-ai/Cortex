# crates/cortex-domain/src/time.rs

- Timestamp · struct · L7-L7 — pub struct Timestamp(i64);
- from_unix_millis · function · L10-L12 — pub fn from_unix_millis(millis: i64) -> Self
- as_unix_millis · function · L14-L16 — pub fn as_unix_millis(self) -> i64
- to_rfc3339 · function · L19-L31 — pub fn to_rfc3339(self) -> String
- civil_from_days · function · L36-L52 — fn civil_from_days(days: i64) -> (i64, i64, i64)
- tests · module · L55-L88 — mod tests
- formats_rfc3339_in_utc · function · L59-L76 — fn formats_rfc3339_in_utc()
- serializes_as_unix_millis · function · L79-L87 — fn serializes_as_unix_millis()
