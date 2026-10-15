use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{CortexError, ErrorCategory};
use crate::ids::CorrelationId;

const MAX_CHARS: usize = 64;

/// Human-readable name of a Project or an Agent: trimmed, 1 to 64 characters,
/// at least one of them visible, no control characters and no bidirectional
/// text controls (which could reorder the label around it). It is a label, not
/// an identity: renaming never changes the id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct DisplayName(String);

impl DisplayName {
    /// `field` is the name of the input being validated, used in the error.
    pub fn parse(
        raw: &str,
        field: &'static str,
        correlation_id: &CorrelationId,
    ) -> Result<Self, CortexError> {
        Self::try_from(raw.to_owned()).map_err(|problem| {
            CortexError::new(
                "validation.invalid_name",
                ErrorCategory::User,
                format!("{field} {problem}"),
                correlation_id,
            )
            .with_remediation(format!(
                "Provide a {field} with 1 to {MAX_CHARS} characters, at least one of them visible, \
                 and no control or text-direction characters."
            ))
        })
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for DisplayName {
    type Error = String;

    fn try_from(raw: String) -> Result<Self, String> {
        let name = raw.trim();
        if name.is_empty() {
            Err("must not be empty".to_owned())
        } else if name.chars().count() > MAX_CHARS {
            Err(format!("must have at most {MAX_CHARS} characters"))
        } else if name.chars().any(char::is_control) {
            Err("must not contain control characters".to_owned())
        } else if name.chars().any(is_bidirectional_control) {
            Err("must not contain text-direction control characters".to_owned())
        } else if name.chars().all(renders_as_blank) {
            Err("must contain at least one visible character".to_owned())
        } else {
            Ok(Self(name.to_owned()))
        }
    }
}

/// Whitespace and zero-width or filler characters, which a reader sees as
/// nothing. The joiners U+200C and U+200D are legitimate between visible
/// characters (emoji sequences, Persian), so they only count as blank when
/// nothing visible surrounds them.
fn renders_as_blank(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '\u{200B}'..='\u{200D}'
                | '\u{2060}'..='\u{2064}'
                | '\u{FEFF}'
                | '\u{3164}'
                | '\u{115F}'
                | '\u{1160}'
                | '\u{FFA0}'
        )
}

pub(crate) fn is_bidirectional_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

impl fmt::Display for DisplayName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::IdPort;

    struct FixedId;

    impl IdPort for FixedId {
        fn new_id(&self) -> String {
            "corr-1".to_owned()
        }
    }

    fn parse(raw: &str) -> Result<DisplayName, CortexError> {
        DisplayName::parse(raw, "name", &CorrelationId::generate(&FixedId))
    }

    #[test]
    fn trims_and_accepts_unicode_up_to_the_limit() {
        assert_eq!(
            parse("  Revisor de código \t").unwrap().as_str(),
            "Revisor de código"
        );
        assert_eq!(parse(&"é".repeat(64)).unwrap().as_str(), "é".repeat(64));
    }

    #[test]
    fn rejects_empty_too_long_and_control_characters() {
        let too_long = "é".repeat(65);
        for (raw, problem) in [
            ("", "must not be empty"),
            (" \t ", "must not be empty"),
            (too_long.as_str(), "at most 64 characters"),
            ("two\nlines", "control characters"),
            ("nul\0", "control characters"),
        ] {
            let error = parse(raw).expect_err(problem);
            assert_eq!(error.code(), "validation.invalid_name", "{raw:?}");
            assert_eq!(error.category(), ErrorCategory::User);
            assert!(error.message().starts_with("name "), "{}", error.message());
            assert!(error.message().contains(problem), "{}", error.message());
            assert!(error.remediation().is_some());
            assert_eq!(error.correlation_id().as_str(), "corr-1");
        }
    }

    #[test]
    fn rejects_names_that_render_as_nothing_and_text_direction_controls() {
        for (raw, problem) in [
            ("\u{200B}", "visible character"),
            ("\u{200B}\u{200B}", "visible character"),
            ("\u{200B} \u{2060}", "visible character"),
            ("\u{FEFF}", "visible character"),
            ("\u{3164}", "visible character"),
            ("\u{115F}\u{1160}\u{FFA0}", "visible character"),
            ("\u{200D}", "visible character"),
            ("\u{202E}evil", "text-direction"),
            ("exe\u{202E}gpj", "text-direction"),
            ("a\u{200F}b", "text-direction"),
            ("\u{2067}", "text-direction"),
            ("\u{061C}x", "text-direction"),
        ] {
            let error = parse(raw).expect_err(problem);
            assert_eq!(error.code(), "validation.invalid_name", "{raw:?}");
            assert_eq!(error.category(), ErrorCategory::User);
            assert!(error.message().contains(problem), "{}", error.message());
            assert!(error.remediation().is_some());
        }
    }

    #[test]
    fn accepts_joiners_next_to_visible_characters() {
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let persian = "\u{645}\u{6CC}\u{200C}\u{62E}\u{648}\u{627}\u{647}\u{645}";

        assert_eq!(parse(family).unwrap().as_str(), family);
        assert_eq!(parse(persian).unwrap().as_str(), persian);
    }

    #[test]
    fn the_error_names_the_field() {
        let error =
            DisplayName::parse("", "display_name", &CorrelationId::generate(&FixedId)).unwrap_err();

        assert!(error.message().starts_with("display_name "));
    }

    #[test]
    fn is_validated_when_deserialized() {
        let name: DisplayName = serde_json::from_str(r#""Revisor""#).unwrap();
        assert_eq!(serde_json::to_string(&name).unwrap(), r#""Revisor""#);

        let error = serde_json::from_str::<DisplayName>(r#""   ""#).unwrap_err();
        assert!(error.to_string().contains("must not be empty"), "{error}");
    }
}
