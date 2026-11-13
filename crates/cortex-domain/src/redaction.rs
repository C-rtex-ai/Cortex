//! Redaction of free text before it is stored, shown or handed to an agent
//! (I19, ADR 0020 Decisão 4). Best effort: it replaces the values Cortex
//! knows to be secret and a fixed list of well-known token shapes. The real
//! guarantee is elsewhere, in the environment allow-list: no secret of Cortex
//! reaches the command whose output this cleans.
//!
//! The standard library is enough for the fixed list (ADR 0020, resposta 10):
//! each shape is a prefix or a marker followed by a run of token characters.

/// What a redacted value becomes. It never matches a pattern again, so
/// redacting twice gives the same text.
pub const REDACTED: &str = "[REDACTED]";

/// The shortest exact value redacted: shorter ones would hit ordinary words.
pub const MIN_EXACT_SECRET_CHARS: usize = 8;

/// Prefixes of well-known tokens and the least number of token characters
/// that must follow them.
const TOKEN_PREFIXES: [(&str, usize); 15] = [
    ("sk-ant-", 20),
    ("sk-", 20),
    ("ghp_", 20),
    ("gho_", 20),
    ("ghu_", 20),
    ("ghs_", 20),
    ("ghr_", 20),
    ("github_pat_", 20),
    ("xoxb-", 10),
    ("xoxa-", 10),
    ("xoxp-", 10),
    ("xoxr-", 10),
    ("sb_secret_", 20),
    ("ya29.", 20),
    ("GOCSPX-", 20),
];

/// Parts of a name whose value is redacted in `name=value` or `name: value`.
const SECRET_KEY_MARKERS: [&str; 6] =
    ["token", "secret", "password", "passwd", "api_key", "apikey"];

/// Cleans lines of output: terminal sequences and control characters out,
/// then every known secret value and every token shape redacted.
#[derive(Debug, Clone, Default)]
pub struct Redactor {
    /// Longest first, so a value that contains another is redacted whole.
    exact: Vec<String>,
}

impl Redactor {
    /// A redactor for `secrets` (the values Cortex knows); values shorter
    /// than [`MIN_EXACT_SECRET_CHARS`] are ignored.
    pub fn new(secrets: impl IntoIterator<Item = String>) -> Self {
        let mut exact: Vec<String> = secrets
            .into_iter()
            .filter(|secret| secret.chars().count() >= MIN_EXACT_SECRET_CHARS)
            .collect();
        exact.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        exact.dedup();
        Self { exact }
    }

    /// One line as it may be kept: no terminal sequence, no control character
    /// but tabs, and nothing secret.
    pub fn clean_line(&self, line: &str) -> String {
        self.redact(&strip_terminal(line))
    }

    /// `text` with the known values first, then the token shapes, redacted.
    pub fn redact(&self, text: &str) -> String {
        let mut redacted = text.to_owned();
        for secret in &self.exact {
            if redacted.contains(secret.as_str()) {
                redacted = redacted.replace(secret.as_str(), REDACTED);
            }
        }
        redact_patterns(&redacted)
    }
}

/// Whether `text` holds something shaped like a secret.
pub fn looks_secret(text: &str) -> bool {
    redact_patterns(text) != text
}

/// Removes CSI and OSC sequences, any other escape and its next character,
/// and every control character except the tab.
pub fn strip_terminal(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\u{1b}' {
            match chars.next() {
                // CSI: parameters and intermediates, then one final byte.
                Some('[') => {
                    for next in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&next) {
                            break;
                        }
                    }
                }
                // OSC: up to BEL or ESC \.
                Some(']') => {
                    while let Some(next) = chars.next() {
                        if next == '\u{7}' {
                            break;
                        }
                        if next == '\u{1b}' {
                            if chars.peek() == Some(&'\\') {
                                chars.next();
                            }
                            break;
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        if character.is_control() && character != '\t' {
            continue;
        }
        out.push(character);
    }
    out
}

fn is_token_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
}

fn is_base64url_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
}

fn is_bearer_char(character: char) -> bool {
    character.is_ascii_alphanumeric()
        || matches!(character, '.' | '_' | '~' | '+' | '/' | '=' | '-')
}

fn is_key_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
}

/// The length in bytes of the run of characters at the start of `text` that
/// satisfy `accept`.
fn run(text: &str, accept: impl Fn(char) -> bool) -> usize {
    text.char_indices()
        .find(|(_, character)| !accept(*character))
        .map_or(text.len(), |(index, _)| index)
}

fn redact_patterns(text: &str) -> String {
    if text.contains("-----BEGIN") && text.contains("PRIVATE KEY-----") {
        return REDACTED.to_owned();
    }
    let text = redact_key_values(text);
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < text.len() {
        let rest = &text[index..];
        let at_boundary = index == 0
            || text[..index]
                .chars()
                .next_back()
                .is_some_and(|previous| !is_token_char(previous));
        if at_boundary && let Some(length) = token_at(rest) {
            out.push_str(REDACTED);
            index += length;
            continue;
        }
        if at_boundary && let Some((keep, length)) = bearer_at(rest) {
            out.push_str(&rest[..keep]);
            out.push_str(REDACTED);
            index += length;
            continue;
        }
        let width = rest.chars().next().map_or(1, char::len_utf8);
        out.push_str(&text[index..index + width]);
        index += width;
    }
    out
}

/// The length of a token of a known shape at the start of `text`.
fn token_at(text: &str) -> Option<usize> {
    for (prefix, least) in TOKEN_PREFIXES {
        if let Some(after) = text.strip_prefix(prefix) {
            let length = run(after, is_token_char);
            if length >= least {
                return Some(prefix.len() + length);
            }
        }
    }
    if let Some(after) = text.strip_prefix("AKIA") {
        let length = run(after, |c| c.is_ascii_uppercase() || c.is_ascii_digit());
        if length >= 16 {
            return Some(4 + length);
        }
    }
    if text.starts_with("eyJ") {
        let first = run(text, is_base64url_char);
        if first >= 10 && text[first..].starts_with('.') {
            let second = run(&text[first + 1..], is_base64url_char);
            let after_second = first + 1 + second;
            if second >= 10 && text[after_second..].starts_with('.') {
                let third = run(&text[after_second + 1..], is_base64url_char);
                if third >= 10 {
                    return Some(after_second + 1 + third);
                }
            }
        }
    }
    None
}

/// `Bearer <token>` at the start of `text`: the length of what is kept
/// (`Bearer `) and of the whole match.
fn bearer_at(text: &str) -> Option<(usize, usize)> {
    let head = text.get(..7)?;
    if !head.eq_ignore_ascii_case("bearer ") {
        return None;
    }
    let length = run(&text[7..], is_bearer_char);
    (length >= 20).then_some((7, 7 + length))
}

/// `name=value` and `name: value` where `name` contains a secret marker:
/// the value (up to the next blank, or inside its quotes) becomes
/// [`REDACTED`]; the name, the separator and the quotes stay.
fn redact_key_values(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < text.len() {
        let rest = &text[index..];
        let starts_word = index == 0
            || text[..index]
                .chars()
                .next_back()
                .is_some_and(|previous| !is_key_char(previous));
        if starts_word && let Some((name_and_separator, value)) = key_value_at(rest) {
            out.push_str(&rest[..name_and_separator]);
            out.push_str(REDACTED);
            index += name_and_separator + value;
            continue;
        }
        let width = rest.chars().next().map_or(1, char::len_utf8);
        out.push_str(&rest[..width]);
        index += width;
    }
    out
}

/// At the start of `text`: the length of `name`, its separator and an opening
/// quote, and the length of the value (its closing quote excluded).
fn key_value_at(text: &str) -> Option<(usize, usize)> {
    let name = run(text, is_key_char);
    if name == 0 {
        return None;
    }
    let lowered = text[..name].to_ascii_lowercase();
    if !SECRET_KEY_MARKERS
        .iter()
        .any(|marker| lowered.contains(marker))
    {
        return None;
    }
    let mut position = name;
    position += run(&text[position..], |c| c == ' ');
    let separator = text[position..].chars().next()?;
    if separator != '=' && separator != ':' {
        return None;
    }
    position += 1;
    position += run(&text[position..], |c| c == ' ');
    let quote = text[position..]
        .chars()
        .next()
        .filter(|c| matches!(c, '"' | '\''));
    if quote.is_some() {
        position += 1;
    }
    let value = match quote {
        Some(quote) => run(&text[position..], |c| c != quote),
        None => run(&text[position..], |c| {
            !c.is_whitespace() && c != ',' && c != ';'
        }),
    };
    if value == 0 || text[position..].starts_with(REDACTED) {
        return None;
    }
    Some((position, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn redact(text: &str) -> String {
        Redactor::default().redact(text)
    }

    #[test]
    fn known_values_are_redacted_longest_first_and_short_ones_are_ignored() {
        let redactor = Redactor::new([
            "abcdefgh".to_owned(),
            "abcdefgh-longer".to_owned(),
            "short".to_owned(),
        ]);
        assert_eq!(
            redactor.redact("x abcdefgh-longer y abcdefgh z short"),
            "x [REDACTED] y [REDACTED] z short"
        );
    }

    #[test]
    fn every_token_shape_is_redacted() {
        let cases = [
            "sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWx",
            "sk-AbCdEfGhIjKlMnOpQrStUvWxYz01",
            "ghp_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789",
            "github_pat_11ABCDEFG0123456789_abcdefghijklmnop",
            "AKIAABCDEFGHIJKLMNOP",
            "xoxb-123456789012-abcdefghij",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fwpM",
        ];
        for token in cases {
            assert_eq!(
                redact(&format!("before {token} after")),
                "before [REDACTED] after",
                "{token}"
            );
            assert!(looks_secret(token), "{token}");
        }
        assert_eq!(
            redact("Authorization: Bearer abcdefghijklmnopqrstuvwxyz.0123"),
            "Authorization: Bearer [REDACTED]"
        );
        assert_eq!(redact("-----BEGIN RSA PRIVATE KEY-----"), "[REDACTED]");
    }

    #[test]
    fn values_of_secret_names_are_redacted_and_the_name_kept() {
        assert_eq!(redact("password=hunter22"), "password=[REDACTED]");
        assert_eq!(
            redact("DB_PASSWORD: \"s3 cret\" ok"),
            "DB_PASSWORD: \"[REDACTED]\" ok"
        );
        assert_eq!(
            redact("api_key = abc123, next"),
            "api_key = [REDACTED], next"
        );
        assert_eq!(
            redact("npm_token='xyz' rest"),
            "npm_token='[REDACTED]' rest"
        );
    }

    #[test]
    fn ordinary_text_is_left_alone() {
        for text in [
            "test result: ok. 12 passed; 0 failed",
            "AssertionError: 'ação-rápida' == 'acao-rapida'",
            "the token count is high",
            "sk-short",
            "bearer of bad news",
            "C:\\Users\\me\\project\\src\\slug.js:3:7",
        ] {
            assert_eq!(redact(text), text, "{text}");
            assert!(!looks_secret(text), "{text}");
        }
    }

    #[test]
    fn account_service_and_google_tokens_are_redacted() {
        for token in [
            "sb_secret_AbCdEfGhIjKlMnOpQrStUvWx",
            "ya29.a0AbCdEfGhIjKlMnOpQrStUvWx",
            "GOCSPX-AbCdEfGhIjKlMnOpQrStUvWx",
        ] {
            assert_eq!(
                redact(&format!("before {token} after")),
                "before [REDACTED] after",
                "{token}"
            );
            assert!(looks_secret(token), "{token}");
        }
        assert_eq!(redact("ya29.short"), "ya29.short");
    }

    #[test]
    fn redaction_is_idempotent() {
        let redactor = Redactor::new(["supersecretvalue".to_owned()]);
        for text in [
            "x supersecretvalue y",
            "password=hunter22 and ghp_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789",
            "Bearer abcdefghijklmnopqrstuvwxyz",
        ] {
            let once = redactor.redact(text);
            assert_eq!(redactor.redact(&once), once, "{text}");
        }
    }

    #[test]
    fn terminal_sequences_and_control_characters_are_removed() {
        assert_eq!(strip_terminal("\u{1b}[31mred\u{1b}[0m"), "red");
        assert_eq!(strip_terminal("\u{1b}]0;title\u{7}text"), "text");
        assert_eq!(strip_terminal("\u{1b}]8;;http://x\u{1b}\\link"), "link");
        assert_eq!(strip_terminal("a\tb\rc\u{0}d"), "a\tbcd");
        let redactor = Redactor::new(["supersecretvalue".to_owned()]);
        assert_eq!(
            redactor.clean_line("\u{1b}[1msupersecretvalue\u{1b}[0m"),
            "[REDACTED]"
        );
    }
}
