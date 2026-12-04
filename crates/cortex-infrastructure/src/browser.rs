//! The person's default browser, where a sign-in happens (RFC 8252: the system browser, never a WebView). The address
//! opened is never logged: it carries the attempt's state.

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::identity::BrowserPort;
use cortex_domain::ids::CorrelationId;

pub const BROWSER_FAILED: &str = "auth.browser_failed";

/// Opens `https` addresses in the default browser of this Windows user.
pub struct SystemBrowser;

impl BrowserPort for SystemBrowser {
    fn open(&self, url: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if !url.starts_with("https://") {
            return Err(failed(
                "Only an https address is opened in the browser",
                correlation_id,
            ));
        }
        open_default(url, correlation_id)
    }
}

/// Hands `url` to the URL protocol handler directly, with no shell between, so nothing in it is interpreted.
#[cfg(windows)]
fn open_default(url: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
    std::process::Command::new("rundll32.exe")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn()
        .map(drop)
        .map_err(|error| {
            failed("The default browser could not be opened", correlation_id).with_cause(error)
        })
}

#[cfg(not(windows))]
fn open_default(_url: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
    Err(failed(
        "Opening the browser to sign in is not supported on this system",
        correlation_id,
    ))
}

fn failed(message: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        BROWSER_FAILED,
        ErrorCategory::Integration,
        message,
        correlation_id,
    )
    .with_remediation("Check that a default web browser is set, then try again.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::UuidV7Ids;

    #[test]
    fn only_https_addresses_are_opened() {
        let correlation_id = CorrelationId::generate(&UuidV7Ids);
        for url in [
            "http://example.com/",
            "file:///C:/Windows/System32/calc.exe",
            "javascript:alert(1)",
            "",
        ] {
            let error = SystemBrowser.open(url, &correlation_id).unwrap_err();
            assert_eq!(error.code(), BROWSER_FAILED, "{url}");
            assert!(!error.message().contains(url) || url.is_empty());
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn other_systems_cannot_open_the_browser_yet() {
        let correlation_id = CorrelationId::generate(&UuidV7Ids);
        let error = SystemBrowser
            .open("https://example.com/", &correlation_id)
            .unwrap_err();
        assert_eq!(error.code(), BROWSER_FAILED);
    }
}
