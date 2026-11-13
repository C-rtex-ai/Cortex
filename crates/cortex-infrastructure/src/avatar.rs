//! Profile pictures (ADR 0038): fetched by Rust from Google's or GitHub's image hosts only, and handed to the window
//! as data, so its content policy allows no remote image host. No redirect is followed, the body is capped and its
//! type is read from its first bytes, never from what the server says.

use std::io::Read;
use std::time::Duration;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::identity::{Avatar, AvatarPort, avatar_url_allowed};
use cortex_domain::ids::CorrelationId;

use crate::supabase_auth::agent;

pub const AVATAR_UNAVAILABLE: &str = "auth.avatar_unavailable";
const TIMEOUT: Duration = Duration::from_secs(10);
/// The largest picture that is read.
const MAX_AVATAR_BYTES: u64 = 512 * 1024;

pub struct HttpAvatars {
    agent: ureq::Agent,
    /// Where the request goes instead of the picture's host; only the tests set it (see `through`).
    base: Option<String>,
}

impl Default for HttpAvatars {
    fn default() -> Self {
        Self {
            agent: agent(TIMEOUT),
            base: None,
        }
    }
}

impl HttpAvatars {
    /// Sends every allowed address to the plain-HTTP server at `base` instead, for the tests' fake server.
    #[cfg(test)]
    fn through(base: String) -> Self {
        Self {
            base: Some(base),
            ..Self::default()
        }
    }

    fn address(&self, url: &str) -> String {
        match &self.base {
            Some(base) => {
                let rest = url.strip_prefix("https://").unwrap_or(url);
                let path = rest.find(['/', '?', '#']).map_or("", |at| &rest[at..]);
                format!("{base}{path}")
            }
            None => url.to_owned(),
        }
    }
}

impl AvatarPort for HttpAvatars {
    fn fetch(&self, url: &str, correlation_id: &CorrelationId) -> Result<Avatar, CortexError> {
        // The messages never name the address: it identifies the person.
        if !avatar_url_allowed(url) {
            return Err(unavailable(
                "is not on an allowed image host",
                correlation_id,
            ));
        }
        let response = self
            .agent
            .get(&self.address(url))
            .call()
            .map_err(|_| unavailable("could not be fetched", correlation_id))?;
        // Redirects are not followed, so a 3xx ends here too.
        if response.status() != 200 {
            return Err(unavailable("could not be fetched", correlation_id));
        }
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take(MAX_AVATAR_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| unavailable("could not be read", correlation_id))?;
        if bytes.len() as u64 > MAX_AVATAR_BYTES {
            return Err(unavailable("is too large", correlation_id));
        }
        let mime = image_mime(&bytes)
            .ok_or_else(|| unavailable("is not a PNG, JPEG, GIF or WebP image", correlation_id))?;
        Ok(Avatar { mime, bytes })
    }
}

/// The type of an image, read from its first bytes: PNG, JPEG, GIF or WebP, and nothing else (no SVG).
fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn unavailable(what: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        AVATAR_UNAVAILABLE,
        ErrorCategory::Integration,
        format!("The profile picture {what}"),
        correlation_id,
    )
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    use super::*;
    use crate::ids::UuidV7Ids;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    const URL: &str = "https://lh3.googleusercontent.com/a/photo=s96-c";

    fn cid() -> CorrelationId {
        CorrelationId::generate(&UuidV7Ids)
    }

    /// A fake image host that answers one request with `head` (status line and headers) and `body`, and reports the
    /// request line it saw.
    fn serve(head: &str, body: Vec<u8>) -> (HttpAvatars, mpsc::Receiver<String>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let head = head.to_owned();
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut request_line = String::new();
            reader.read_line(&mut request_line).unwrap();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim_end().is_empty() {
                    break;
                }
            }
            let mut stream = reader.into_inner();
            // The client may stop reading an oversized body.
            let _ = write!(
                stream,
                "{head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&body);
            let _ = sender.send(request_line.trim_end().to_owned());
        });
        (HttpAvatars::through(base), receiver)
    }

    fn refused(head: &str, body: Vec<u8>) -> CortexError {
        let (avatars, _seen) = serve(head, body);
        let error = avatars.fetch(URL, &cid()).unwrap_err();
        assert_eq!(error.code(), AVATAR_UNAVAILABLE);
        assert_eq!(error.category(), ErrorCategory::Integration);
        assert!(
            !error.message().contains("googleusercontent"),
            "{}",
            error.message()
        );
        assert!(
            !error.message().contains("127.0.0.1"),
            "{}",
            error.message()
        );
        error
    }

    #[test]
    fn a_png_is_fetched_and_its_type_comes_from_its_bytes() {
        let (avatars, seen) = serve("HTTP/1.1 200 OK\r\nContent-Type: text/plain", PNG.to_vec());

        let avatar = avatars.fetch(URL, &cid()).unwrap();

        assert_eq!(
            avatar,
            Avatar {
                mime: "image/png",
                bytes: PNG.to_vec()
            }
        );
        assert_eq!(seen.recv().unwrap(), "GET /a/photo=s96-c HTTP/1.1");
    }

    #[test]
    fn a_redirect_is_not_followed() {
        refused(
            "HTTP/1.1 302 Found\r\nLocation: https://evil.com/x.png",
            Vec::new(),
        );
    }

    #[test]
    fn an_oversized_picture_is_refused() {
        let mut body = PNG.to_vec();
        body.resize(MAX_AVATAR_BYTES as usize + 1, 0);
        refused("HTTP/1.1 200 OK\r\nContent-Type: image/png", body);
    }

    #[test]
    fn a_body_that_is_not_an_image_is_refused_whatever_its_header_says() {
        for body in [
            b"<svg xmlns='http://www.w3.org/2000/svg'><script>x()</script></svg>".to_vec(),
            b"<html></html>".to_vec(),
            Vec::new(),
        ] {
            refused("HTTP/1.1 200 OK\r\nContent-Type: image/png", body);
        }
        refused("HTTP/1.1 404 Not Found", PNG.to_vec());
    }

    #[test]
    fn an_address_off_the_allowed_hosts_is_never_requested() {
        // Nothing listens there: an attempt to connect would also fail, but with the other message.
        let avatars = HttpAvatars::through("http://127.0.0.1:1".to_owned());
        for url in [
            "http://lh3.googleusercontent.com/a",
            "https://lh3.googleusercontent.com.evil.com/a",
            "https://evil.com/?x=lh3.googleusercontent.com",
            "https://lh3.googleusercontent.com@evil.com/a",
        ] {
            let error = avatars.fetch(url, &cid()).unwrap_err();
            assert_eq!(error.code(), AVATAR_UNAVAILABLE);
            assert!(error.message().contains("allowed image host"), "{url}");
            assert!(!error.message().contains("evil"), "{url}");
        }
    }

    #[test]
    fn the_four_image_types_are_known_by_their_first_bytes() {
        assert_eq!(image_mime(PNG), Some("image/png"));
        assert_eq!(image_mime(b"\xff\xd8\xff\xe0rest"), Some("image/jpeg"));
        assert_eq!(image_mime(b"GIF89a.."), Some("image/gif"));
        assert_eq!(image_mime(b"GIF87a.."), Some("image/gif"));
        assert_eq!(image_mime(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(image_mime(b"RIFF\0\0\0\0WAVE"), None);
        assert_eq!(image_mime(b"<?xml"), None);
        assert_eq!(image_mime(b""), None);
    }
}
