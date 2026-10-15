//! The two pages of the OAuth routes (ADR 0010): the one that waits for the
//! user to approve in the Cortex window and the one that says why a request
//! cannot go on. They show text the clients chose (a name, a host), so every
//! dynamic value is escaped; they have no script, and the server sends them
//! with a policy that would not run one.

use cortex_application::WaitingAuthorization;

/// Seconds between two asks of the wait page.
const REFRESH_SECONDS: u32 = 2;

/// The text safe to put in element content or in a quoted attribute.
pub(crate) fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// The page of a request that waits for the user: the code to compare with
/// the one in the Cortex window, and a refresh that asks again.
pub(crate) fn wait_page(waiting: &WaitingAuthorization) -> String {
    let body = format!(
        "<h1>Approve in Cortex</h1>\n\
         <p><strong>{client}</strong> asks to use your Cortex.</p>\n\
         <p>Open the Cortex window on your computer. If it shows this code, approve the request there.</p>\n\
         <p class=\"code\" aria-label=\"Code\">{code}</p>\n\
         <p class=\"note\">This page continues by itself once you decide. Afterwards you go back to {host}.</p>\n\
         <p class=\"note\">If the code is different, or you did not start this, do not approve it.</p>",
        client = escape(&waiting.client_name),
        code = escape(&waiting.user_code),
        host = escape(&waiting.redirect_host),
    );
    page(
        "Approve in Cortex",
        &format!("<meta http-equiv=\"refresh\" content=\"{REFRESH_SECONDS}\">"),
        &body,
    )
}

/// A page that ends the flow: what went wrong, and what to do.
pub(crate) fn error_page(heading: &str, message: &str) -> String {
    let body = format!(
        "<h1>{heading}</h1>\n<p>{message}</p>",
        heading = escape(heading),
        message = escape(message),
    );
    page(heading, "", &body)
}

fn page(title: &str, head_extra: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n\
         <html lang=\"en\">\n\
         <head>\n\
         <meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta name=\"color-scheme\" content=\"light dark\">\n\
         {head_extra}\n\
         <title>{title}</title>\n\
         <style>{STYLE}</style>\n\
         </head>\n\
         <body>\n\
         <main>\n\
         {body}\n\
         </main>\n\
         </body>\n\
         </html>\n",
        title = escape(title),
    )
}

const STYLE: &str = "\
:root{color-scheme:light dark;--bg:#f6f6f4;--fg:#1c1c1a;--muted:#5f5f5a;--card:#ffffff;--line:#d9d9d4}\
@media (prefers-color-scheme:dark){:root{--bg:#161615;--fg:#ececea;--muted:#a3a39d;--card:#1f1f1d;--line:#34342f}}\
body{margin:0;min-height:100vh;display:grid;place-items:center;background:var(--bg);color:var(--fg);\
font:15px/1.5 system-ui,-apple-system,'Segoe UI',sans-serif}\
main{box-sizing:border-box;width:min(30rem,calc(100% - 2rem));padding:1.5rem;background:var(--card);\
border:1px solid var(--line);border-radius:8px}\
h1{margin:0 0 1rem;font-size:1.15rem}\
p{margin:0 0 .85rem;overflow-wrap:anywhere}\
.code{font:600 1.9rem/1.2 ui-monospace,'Cascadia Mono',Consolas,monospace;letter-spacing:.12em;\
text-align:center;padding:.8rem;border:1px solid var(--line);border-radius:6px}\
.note{color:var(--muted);font-size:.9rem}";

#[cfg(test)]
mod tests {
    use super::*;

    fn waiting(name: &str, code: &str, host: &str) -> WaitingAuthorization {
        WaitingAuthorization {
            user_code: code.to_owned(),
            client_name: name.to_owned(),
            redirect_host: host.to_owned(),
            expires_at: cortex_application::Timestamp::from_unix_millis(0),
        }
    }

    #[test]
    fn escaping_covers_the_characters_that_open_markup_or_close_an_attribute() {
        assert_eq!(
            escape("<script>alert('x' & \"y\")</script>"),
            "&lt;script&gt;alert(&#39;x&#39; &amp; &quot;y&quot;)&lt;/script&gt;"
        );
        assert_eq!(escape("plain text é"), "plain text é");
        assert_eq!(escape(""), "");
        // Already escaped text is escaped again, not trusted.
        assert_eq!(escape("&lt;"), "&amp;lt;");
    }

    #[test]
    fn the_wait_page_shows_the_code_and_asks_again() {
        let page = wait_page(&waiting("ChatGPT", "ABCD-EFGH", "chatgpt.com"));

        assert!(page.starts_with("<!doctype html>"));
        assert!(page.contains("<meta http-equiv=\"refresh\" content=\"2\">"));
        assert!(page.contains(">ABCD-EFGH</p>"));
        assert!(page.contains("<strong>ChatGPT</strong>"));
        assert!(page.contains("chatgpt.com"));
        assert!(page.contains("<title>Approve in Cortex</title>"));
        assert!(!page.contains("<script"), "no script");
        assert!(
            !page.contains("<form"),
            "nothing to submit: only the window approves"
        );
        assert!(!page.contains("<a "), "nothing to follow");
    }

    #[test]
    fn text_the_client_chose_cannot_add_markup_to_the_wait_page() {
        let page = wait_page(&waiting(
            "<img src=x onerror=alert(1)>\"'",
            "<b>CODE</b>",
            "evil.example\"><script>1</script>",
        ));

        assert!(!page.contains("<img"));
        assert!(!page.contains("<b>"));
        assert!(!page.contains("<script"));
        assert!(page.contains("&lt;img src=x onerror=alert(1)&gt;&quot;&#39;"));
        assert!(page.contains("&lt;b&gt;CODE&lt;/b&gt;"));
        assert!(page.contains("evil.example&quot;&gt;&lt;script&gt;1&lt;/script&gt;"));
    }

    #[test]
    fn the_error_page_escapes_what_it_shows_and_does_not_refresh() {
        let page = error_page("Request <expired>", "Start again & retry \"now\".");

        assert!(page.contains("<h1>Request &lt;expired&gt;</h1>"));
        assert!(page.contains("<p>Start again &amp; retry &quot;now&quot;.</p>"));
        assert!(page.contains("<title>Request &lt;expired&gt;</title>"));
        assert!(!page.contains("http-equiv"));
        assert!(!page.contains("<script"));
    }
}
