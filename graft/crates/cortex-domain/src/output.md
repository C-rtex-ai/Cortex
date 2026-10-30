# crates/cortex-domain/src/output.rs

- MAX_BUFFER_BYTES · constant · L11-L11 — const MAX_BUFFER_BYTES: usize = 256 * 1024;
- MAX_LINE_BYTES · constant · L13-L13 — const MAX_LINE_BYTES: usize = 8 * 1024;
- TRUNCATION_MARKER · constant · L14-L14 — const TRUNCATION_MARKER: &str = " [... truncated]";
- OutputLine · struct · L18-L22 — pub struct OutputLine
- OutputSlice · struct · L27-L30 — pub struct OutputSlice
- OutputBuffer · struct · L33-L37 — pub struct OutputBuffer
- push · function · L40-L55 — pub fn push(&mut self, stream: OutputStream, text: &str)
- since · function · L58-L70 — pub fn since(&self, after: Option<u64>) -> OutputSlice
- bounded · function · L74-L83 — pub fn bounded(text: &str) -> String
- tests · module · L86-L146 — mod tests
- keeps_streams_apart_and_reads_from_a_cursor · function · L90-L113 — fn keeps_streams_apart_and_reads_from_a_cursor()
- a_line_over_the_limit_is_cut_on_a_char_boundary_and_marked · function · L116-L126 — fn a_line_over_the_limit_is_cut_on_a_char_boundary_and_marked()
- the_oldest_lines_are_dropped_past_the_limit_and_a_late_reader_is_told · function · L129-L145 — fn the_oldest_lines_are_dropped_past_the_limit_and_a_late_reader_is_told()
