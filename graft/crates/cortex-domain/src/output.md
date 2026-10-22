# crates/cortex-domain/src/output.rs

- MAX_BUFFER_BYTES · constant · L10-L10 — const MAX_BUFFER_BYTES: usize = 256 * 1024;
- MAX_LINE_BYTES · constant · L12-L12 — const MAX_LINE_BYTES: usize = 8 * 1024;
- TRUNCATION_MARKER · constant · L13-L13 — const TRUNCATION_MARKER: &str = " [... truncated]";
- OutputLine · struct · L17-L21 — pub struct OutputLine
- OutputSlice · struct · L26-L29 — pub struct OutputSlice
- OutputBuffer · struct · L32-L36 — pub struct OutputBuffer
- push · function · L39-L54 — pub fn push(&mut self, stream: OutputStream, text: &str)
- since · function · L57-L69 — pub fn since(&self, after: Option<u64>) -> OutputSlice
- bounded · function · L72-L81 — fn bounded(text: &str) -> String
- tests · module · L84-L144 — mod tests
- keeps_streams_apart_and_reads_from_a_cursor · function · L88-L111 — fn keeps_streams_apart_and_reads_from_a_cursor()
- a_line_over_the_limit_is_cut_on_a_char_boundary_and_marked · function · L114-L124 — fn a_line_over_the_limit_is_cut_on_a_char_boundary_and_marked()
- the_oldest_lines_are_dropped_past_the_limit_and_a_late_reader_is_told · function · L127-L143 — fn the_oldest_lines_are_dropped_past_the_limit_and_a_late_reader_is_told()
