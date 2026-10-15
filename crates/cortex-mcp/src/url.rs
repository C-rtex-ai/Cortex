//! The little of URL handling the OAuth routes need (ADR 0010), with no
//! dependency: percent-encoding and decoding, `application/x-www-form-urlencoded`
//! strings (the query of a GET and the body of `/token`), the credentials of
//! `Authorization: Basic` and the URL a browser is sent back to a client with.

use cortex_application::{ClientRedirect, RedirectOutcome};

/// Parameters of a form or a query. OAuth requests are small: a request with
/// more than this many is not one.
const MAX_PARAMS: usize = 64;

/// A form or a query, decoded. No name repeats: OAuth forbids it, and a
/// request that does is refused rather than read in an order the client may
/// not have meant.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Params(Vec<(String, String)>);

impl Params {
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, value)| value.as_str())
    }

    pub(crate) fn text(&self, name: &str) -> Option<String> {
        self.get(name).map(str::to_owned)
    }
}

/// Why a form or a query is not read.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ParamsError {
    /// A bad percent-escape, text that is not UTF-8, or too many parameters.
    Malformed,
    /// A name appears twice.
    Repeated,
}

/// `name=value` pairs separated by `&`. A pair without `=` has an empty value
/// and an empty pair is skipped. `+` is a space and `%XX` a byte.
pub(crate) fn parse_params(text: &str) -> Result<Params, ParamsError> {
    let mut params: Vec<(String, String)> = Vec::new();
    for pair in text.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let name = percent_decode(name, true).ok_or(ParamsError::Malformed)?;
        let value = percent_decode(value, true).ok_or(ParamsError::Malformed)?;
        if params.len() == MAX_PARAMS {
            return Err(ParamsError::Malformed);
        }
        if params.iter().any(|(candidate, _)| *candidate == name) {
            return Err(ParamsError::Repeated);
        }
        params.push((name, value));
    }
    Ok(Params(params))
}

/// Decodes `%XX` (and `+` as a space when `plus_is_space`); `None` for an
/// escape that is not two hexadecimal digits or bytes that are not UTF-8.
pub(crate) fn percent_decode(text: &str, plus_is_space: bool) -> Option<String> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                let high = hex_value(*bytes.get(index + 1)?)?;
                let low = hex_value(*bytes.get(index + 2)?)?;
                decoded.push(high << 4 | low);
                index += 3;
            }
            b'+' if plus_is_space => {
                decoded.push(b' ');
                index += 1;
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(decoded).ok()
}

fn hex_value(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

/// Everything but the unreserved characters of RFC 3986 as `%XX`.
pub(crate) fn percent_encode(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    encoded
}

/// Where the user's browser goes back to the client: the `redirect_uri` the
/// client registered (which may have a query of its own) with `code` or
/// `error`, then `state`, each value encoded.
pub(crate) fn client_redirect_url(redirect: &ClientRedirect) -> String {
    let mut url = redirect.redirect_uri.clone();
    url.push(if url.contains('?') { '&' } else { '?' });
    match &redirect.outcome {
        RedirectOutcome::Granted { code } => {
            url.push_str("code=");
            url.push_str(&percent_encode(code.expose()));
        }
        RedirectOutcome::Failed { error } => {
            url.push_str("error=");
            url.push_str(&percent_encode(error));
        }
    }
    if let Some(state) = &redirect.state {
        url.push_str("&state=");
        url.push_str(&percent_encode(state));
    }
    url
}

/// The credentials of an `Authorization` header (RFC 6749 section 2.3.1):
/// `Ok(None)` if it is not `Basic` or there is none, `Err(())` if it is
/// `Basic` and cannot be read. The user and the password were
/// form-urlencoded before the Base64.
pub(crate) fn basic_credentials(header: Option<&str>) -> Result<Option<(String, String)>, ()> {
    let Some(header) = header else {
        return Ok(None);
    };
    let Some((scheme, encoded)) = header.split_once([' ', '\t']) else {
        return Ok(None);
    };
    if !scheme.eq_ignore_ascii_case("basic") {
        return Ok(None);
    }
    let decoded = base64_decode(encoded.trim_matches([' ', '\t'])).ok_or(())?;
    let text = String::from_utf8(decoded).map_err(|_| ())?;
    let (user, password) = text.split_once(':').ok_or(())?;
    Ok(Some((
        percent_decode(user, true).ok_or(())?,
        percent_decode(password, true).ok_or(())?,
    )))
}

/// Base64 with the standard alphabet; the padding is optional.
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let unpadded = text.trim_end_matches('=');
    let padding = text.len() - unpadded.len();
    if padding > 2 || (padding > 0 && !text.len().is_multiple_of(4)) || unpadded.len() % 4 == 1 {
        return None;
    }
    let mut decoded = Vec::with_capacity(unpadded.len() * 3 / 4);
    let mut buffer = 0_u32;
    let mut bits = 0_u32;
    for byte in unpadded.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buffer = buffer << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            decoded.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(decoded)
}

#[cfg(test)]
mod tests {
    use cortex_application::Secret;

    use super::*;

    fn params(text: &str) -> Params {
        parse_params(text).unwrap()
    }

    #[test]
    fn a_form_is_split_and_decoded() {
        let parsed = params(
            "grant_type=authorization_code&code=ab%2Fc%3D&redirect_uri=https%3A%2F%2Fx.example%2Fcb%3Fa%3D1&note=hello+world%21",
        );

        assert_eq!(parsed.get("grant_type"), Some("authorization_code"));
        assert_eq!(parsed.get("code"), Some("ab/c="));
        assert_eq!(parsed.get("redirect_uri"), Some("https://x.example/cb?a=1"));
        assert_eq!(parsed.get("note"), Some("hello world!"));
        assert_eq!(parsed.get("missing"), None);
        assert_eq!(parsed.text("code").as_deref(), Some("ab/c="));
    }

    #[test]
    fn empty_values_and_pairs_are_read_as_they_are() {
        let parsed = params("a=&b&&c=1&");

        assert_eq!(parsed.get("a"), Some(""));
        assert_eq!(parsed.get("b"), Some(""));
        assert_eq!(parsed.get("c"), Some("1"));
        assert_eq!(params(""), Params::default());
        assert_eq!(params("&&"), Params::default());
        // Only the first `=` splits.
        assert_eq!(params("a=b=c").get("a"), Some("b=c"));
        // Names are decoded too.
        assert_eq!(params("a%20b=1").get("a b"), Some("1"));
        // A `+` is a space in a form, and `%2B` is a plus.
        assert_eq!(params("a=1%2B1+2").get("a"), Some("1+1 2"));
    }

    #[test]
    fn a_repeated_name_or_a_bad_escape_is_refused() {
        assert_eq!(parse_params("a=1&a=2"), Err(ParamsError::Repeated));
        assert_eq!(parse_params("a=1&a=1"), Err(ParamsError::Repeated));
        for malformed in [
            "a=%", "a=%4", "a=%zz", "a=%4g", "%=1", "a=%ff", "a=%C3", "a=%C3%28",
        ] {
            assert_eq!(
                parse_params(malformed),
                Err(ParamsError::Malformed),
                "{malformed}"
            );
        }
        let many = (0..65)
            .map(|index| format!("p{index}=1"))
            .collect::<Vec<_>>()
            .join("&");
        assert_eq!(parse_params(&many), Err(ParamsError::Malformed));
        let enough = (0..64)
            .map(|index| format!("p{index}=1"))
            .collect::<Vec<_>>()
            .join("&");
        assert!(parse_params(&enough).is_ok());
    }

    #[test]
    fn multibyte_text_survives_decoding() {
        assert_eq!(params("name=%C3%A9%E2%82%AC").get("name"), Some("é€"));
        assert_eq!(params("name=é").get("name"), Some("é"));
    }

    #[test]
    fn encoding_keeps_only_the_unreserved_characters() {
        assert_eq!(percent_encode("AZaz09-._~"), "AZaz09-._~");
        assert_eq!(percent_encode(" /?&=#%+"), "%20%2F%3F%26%3D%23%25%2B");
        assert_eq!(percent_encode("é€"), "%C3%A9%E2%82%AC");
        assert_eq!(percent_encode("a\r\nb"), "a%0D%0Ab");
        assert_eq!(percent_encode(""), "");
    }

    #[test]
    fn what_is_encoded_decodes_to_the_same_text() {
        for text in [
            "",
            "plain",
            "a b&c=d?e#f%g+h",
            "é€😀",
            "line\r\nbreak",
            "\u{0}\u{7f}",
        ] {
            assert_eq!(
                percent_decode(&percent_encode(text), false).as_deref(),
                Some(text)
            );
            assert_eq!(
                params(&format!("k={}", percent_encode(text))).get("k"),
                Some(text)
            );
        }
        assert_eq!(percent_decode("a+b", false).as_deref(), Some("a+b"));
        assert_eq!(percent_decode("a+b", true).as_deref(), Some("a b"));
    }

    fn redirect(uri: &str, state: Option<&str>, outcome: RedirectOutcome) -> ClientRedirect {
        ClientRedirect {
            redirect_uri: uri.to_owned(),
            state: state.map(str::to_owned),
            outcome,
        }
    }

    fn granted(code: &str) -> RedirectOutcome {
        RedirectOutcome::Granted {
            code: Secret::new(code),
        }
    }

    #[test]
    fn the_redirect_carries_the_code_and_the_state_encoded() {
        let url = client_redirect_url(&redirect(
            "https://chatgpt.com/connector/oauth/callback",
            Some("a b&c=d/é"),
            granted("0123abc"),
        ));

        assert_eq!(
            url,
            "https://chatgpt.com/connector/oauth/callback?code=0123abc&state=a%20b%26c%3Dd%2F%C3%A9"
        );
    }

    #[test]
    fn the_redirect_adds_to_a_query_the_client_registered_and_to_nothing_else() {
        assert_eq!(
            client_redirect_url(&redirect(
                "https://x.example/cb?tenant=1",
                Some("s"),
                granted("c")
            )),
            "https://x.example/cb?tenant=1&code=c&state=s"
        );
        assert_eq!(
            client_redirect_url(&redirect("https://x.example", None, granted("c"))),
            "https://x.example?code=c"
        );
        assert_eq!(
            client_redirect_url(&redirect("http://127.0.0.1:5000/cb", None, granted("c"))),
            "http://127.0.0.1:5000/cb?code=c"
        );
    }

    #[test]
    fn a_failure_redirects_with_the_error_and_the_state() {
        let denied = redirect(
            "https://chatgpt.com/cb",
            Some("xyz"),
            RedirectOutcome::Failed {
                error: "access_denied",
            },
        );
        let stateless = redirect(
            "https://chatgpt.com/cb?x=1",
            None,
            RedirectOutcome::Failed {
                error: "invalid_scope",
            },
        );

        assert_eq!(
            client_redirect_url(&denied),
            "https://chatgpt.com/cb?error=access_denied&state=xyz"
        );
        assert_eq!(
            client_redirect_url(&stateless),
            "https://chatgpt.com/cb?x=1&error=invalid_scope"
        );
    }

    #[test]
    fn a_value_cannot_break_out_of_the_redirect() {
        let url = client_redirect_url(&redirect(
            "https://x.example/cb",
            Some("a\r\nLocation: https://evil.example&code=stolen#frag"),
            granted("c"),
        ));

        assert!(!url.contains(['\r', '\n', ' ', '#']), "{url}");
        assert_eq!(url.matches("code=").count(), 1);
        assert!(url.starts_with("https://x.example/cb?code=c&state=a%0D%0A"));
    }

    #[test]
    fn basic_credentials_are_decoded_from_base64_and_then_from_the_form_encoding() {
        // `client:secret`
        assert_eq!(
            basic_credentials(Some("Basic Y2xpZW50OnNlY3JldA==")),
            Ok(Some(("client".to_owned(), "secret".to_owned())))
        );
        // The scheme is case-insensitive and the padding optional.
        assert_eq!(
            basic_credentials(Some("basic Y2xpZW50OnNlY3JldA")),
            Ok(Some(("client".to_owned(), "secret".to_owned())))
        );
        // `a%3Ab:p%2Bq+r` is user `a:b` and password `p+q r`.
        assert_eq!(
            basic_credentials(Some("Basic YSUzQWI6cCUyQnErcg==")),
            Ok(Some(("a:b".to_owned(), "p+q r".to_owned())))
        );
        // An empty password.
        assert_eq!(
            basic_credentials(Some("Basic Y2xpZW50Og==")),
            Ok(Some(("client".to_owned(), String::new())))
        );
    }

    #[test]
    fn a_header_that_is_not_basic_is_not_credentials_and_a_broken_one_is_refused() {
        assert_eq!(basic_credentials(None), Ok(None));
        assert_eq!(basic_credentials(Some("Bearer abc")), Ok(None));
        assert_eq!(basic_credentials(Some("Basic")), Ok(None));
        for broken in [
            "Basic ",
            "Basic !!!!",
            "Basic Y2xpZW50", // `client`: no colon
            "Basic Y2xpZW50OnNlY3JldA===",
            "Basic Y2xpZW50OnNlY3JldA=",
            "Basic Y",
            "Basic /w==",     // 0xff: not UTF-8
            "Basic JTpwYXNz", // `%:pass`: bad escape
        ] {
            assert_eq!(basic_credentials(Some(broken)), Err(()), "{broken}");
        }
    }

    #[test]
    fn base64_decoding_matches_rfc_4648() {
        for (encoded, decoded) in [
            ("", ""),
            ("Zg==", "f"),
            ("Zm8=", "fo"),
            ("Zm9v", "foo"),
            ("Zm9vYg==", "foob"),
            ("Zm9vYmE=", "fooba"),
            ("Zm9vYmFy", "foobar"),
            ("Zg", "f"),
            ("Zm8", "fo"),
        ] {
            assert_eq!(
                base64_decode(encoded).as_deref(),
                Some(decoded.as_bytes()),
                "{encoded}"
            );
        }
        assert_eq!(base64_decode("+/8=").as_deref(), Some(&[0xfb, 0xff][..]));
        for refused in ["Z", "Zg=", "Zg===", "Zm9v====", "Zm 9v", "Zm9v\n", "Zm-v"] {
            assert_eq!(base64_decode(refused), None, "{refused:?}");
        }
    }
}
