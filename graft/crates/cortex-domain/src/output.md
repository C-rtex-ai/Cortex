# crates/cortex-domain/src/output.rs

- MAX_BUFFER_BYTES · constant · L12-L12 — const MAX_BUFFER_BYTES: usize = 256 * 1024;
- MAX_LINE_BYTES · constant · L14-L14 — const MAX_LINE_BYTES: usize = 8 * 1024;
- TRUNCATION_MARKER · constant · L15-L15 — pub(crate) const TRUNCATION_MARKER: &str = " [... truncated]";
- OutputLine · struct · L19-L26 — pub struct OutputLine
- OutputSlice · struct · L31-L34 — pub struct OutputSlice
- OutputBuffer · struct · L37-L41 — pub struct OutputBuffer
- push · function · L44-L46 — pub fn push(&mut self, stream: OutputStream, text: &str)
- push_at · function · L49-L51 — pub fn push_at(&mut self, stream: OutputStream, text: &str, at: Timestamp)
- append · function · L53-L69 — fn append(&mut self, stream: OutputStream, text: &str, at: Option<Timestamp>)
- since · function · L72-L84 — pub fn since(&self, after: Option<u64>) -> OutputSlice
- bounded · function · L88-L97 — pub fn bounded(text: &str) -> String
- tests · module · L100-L174 — mod tests
- keeps_streams_apart_and_reads_from_a_cursor · function · L104-L127 — fn keeps_streams_apart_and_reads_from_a_cursor()
- a_line_keeps_the_time_it_arrived_and_a_seeded_one_has_none · function · L130-L141 — fn a_line_keeps_the_time_it_arrived_and_a_seeded_one_has_none()
- a_line_over_the_limit_is_cut_on_a_char_boundary_and_marked · function · L144-L154 — fn a_line_over_the_limit_is_cut_on_a_char_boundary_and_marked()
- the_oldest_lines_are_dropped_past_the_limit_and_a_late_reader_is_told · function · L157-L173 — fn the_oldest_lines_are_dropped_past_the_limit_and_a_late_reader_is_told()
