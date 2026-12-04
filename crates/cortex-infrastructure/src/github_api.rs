//! The GitHub device flow and the read-only REST calls of ADR 0041, over `ureq` (no GitHub SDK).
//!
//! The desktop holds the App's public `client_id` and no secret: the device flow and the refresh of a device-flow
//! token do not need one. Tokens travel only in the `Authorization` header of a request to `api.github.com`, never
//! in a URL, an argument, an environment variable or a log; an error carries the kind of a transport failure and a
//! fixed message, never an address or a body. A request never follows a redirect and has a time limit. Nothing here
//! retries by itself: a limit or a failure is returned and the person retries.

use std::io::Read;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cortex_domain::error::CortexError;
use cortex_domain::github::{
    AUTHORIZATION_EXPIRED, ApiFailure, BRANCH_NOT_FOUND, DeviceCode, GitHubGrant, GitHubPort,
    Installation, MIN_POLL_INTERVAL, NOT_CONFIGURED, PAGE_SIZE, PERMISSION_MISSING, Page,
    PollJudgement, PollOutcome, RATE_LIMITED, REPOSITORY_MOVED, REPOSITORY_NOT_ACCESSIBLE,
    RemoteBranch, RemoteRepository, SERVICE_FAILED, UNREACHABLE, classify_response, error,
    is_branch_name, is_full_name, judge_poll,
};
use cortex_domain::ids::CorrelationId;
use cortex_domain::percent::percent_encode;
use cortex_domain::secret::Secret;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::supabase_auth::agent;

const WEB_BASE: &str = "https://github.com";
const API_BASE: &str = "https://api.github.com";
const OVERALL_TIMEOUT: Duration = Duration::from_secs(20);
/// A page of 100 repositories is some hundreds of KiB.
const MAX_BODY_BYTES: u64 = 4 * 1024 * 1024;
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// What a REST call asks for, to say what a `404` means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Login,
    Installations,
    InstallationRepositories,
    Branches,
    Branch,
}

pub struct GitHubHttp {
    /// The public client id of the Cortex GitHub App; empty when this build has none.
    client_id: String,
    web_base: String,
    api_base: String,
    agent: ureq::Agent,
}

impl GitHubHttp {
    pub fn new(client_id: &str) -> Self {
        Self::with_bases(client_id, WEB_BASE, API_BASE)
    }

    /// For tests and a proxy: other base URLs, without a trailing slash.
    pub fn with_bases(client_id: &str, web_base: &str, api_base: &str) -> Self {
        Self {
            client_id: client_id.trim().to_owned(),
            web_base: web_base.trim_end_matches('/').to_owned(),
            api_base: api_base.trim_end_matches('/').to_owned(),
            agent: agent(OVERALL_TIMEOUT),
        }
    }

    fn configured(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if self.client_id.is_empty() {
            Err(error(NOT_CONFIGURED, correlation_id))
        } else {
            Ok(())
        }
    }

    /// A form `POST` to the web side (device flow, token), answered as JSON.
    fn form<T: DeserializeOwned>(
        &self,
        path: &str,
        fields: &[(&str, &str)],
        correlation_id: &CorrelationId,
    ) -> Result<T, CortexError> {
        let request = self
            .agent
            .post(&format!("{}{path}", self.web_base))
            .set("Accept", "application/json")
            .set("User-Agent", "Cortex-Desktop");
        match request.send_form(fields) {
            Ok(response) => read_json(response, correlation_id),
            // GitHub answers an unknown client id with 404 and a malformed request with 400.
            Err(ureq::Error::Status(400 | 404, _)) => Err(error(NOT_CONFIGURED, correlation_id)),
            // A limit or a server error of GitHub passes: the poll that met it is tried again.
            Err(ureq::Error::Status(429 | 500..=599, _)) => Err(error(UNREACHABLE, correlation_id)
                .with_cause(std::io::Error::other(
                    "GitHub answered with a limit or a server error",
                ))),
            Err(ureq::Error::Status(..)) => Err(error(SERVICE_FAILED, correlation_id)),
            Err(ureq::Error::Transport(transport)) => {
                Err(transport_failure(&transport, correlation_id))
            }
        }
    }

    /// A `GET` of the REST API with the token in its header.
    fn get<T: DeserializeOwned>(
        &self,
        path_and_query: &str,
        token: &Secret,
        asked: Asked,
        correlation_id: &CorrelationId,
    ) -> Result<(T, bool), CortexError> {
        let request = self
            .agent
            .get(&format!("{}{path_and_query}", self.api_base))
            .set("Accept", "application/vnd.github+json")
            .set("X-GitHub-Api-Version", "2022-11-28")
            .set("User-Agent", "Cortex-Desktop")
            .set("Authorization", &format!("Bearer {}", token.expose()));
        match request.call() {
            Ok(response) => {
                // Nothing follows a redirect: a renamed or transferred repository answers 301.
                match response.status() {
                    301 | 302 | 307 | 308 => return Err(error(REPOSITORY_MOVED, correlation_id)),
                    300..=399 => return Err(error(SERVICE_FAILED, correlation_id)),
                    _ => {}
                }
                let has_next = response
                    .header("link")
                    .is_some_and(|link| link.contains("rel=\"next\""));
                Ok((read_json(response, correlation_id)?, has_next))
            }
            Err(ureq::Error::Status(status, response)) => {
                let header = |name: &str| response.header(name).map(str::to_owned);
                let (retry_after, remaining, reset) = (
                    header("retry-after"),
                    header("x-ratelimit-remaining"),
                    header("x-ratelimit-reset"),
                );
                let message = read_body(response)
                    .and_then(|body| serde_json::from_str::<Message>(&body).ok())
                    .and_then(|body| body.message)
                    .unwrap_or_default();
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_secs());
                Err(failure(
                    classify_response(
                        status,
                        retry_after.as_deref(),
                        remaining.as_deref(),
                        reset.as_deref(),
                        &message,
                        now,
                    ),
                    asked,
                    &message,
                    correlation_id,
                ))
            }
            Err(ureq::Error::Transport(transport)) => {
                Err(transport_failure(&transport, correlation_id))
            }
        }
    }
}

/// The error of a failed REST call. `message` only picks between a missing branch and a missing repository.
fn failure(
    failure: ApiFailure,
    asked: Asked,
    message: &str,
    correlation_id: &CorrelationId,
) -> CortexError {
    match failure {
        ApiFailure::RateLimited { retry_in_secs } => {
            let limited = error(RATE_LIMITED, correlation_id);
            match retry_in_secs {
                Some(secs) => limited.with_remediation(format!("Wait about {secs} s and retry.")),
                None => limited,
            }
        }
        ApiFailure::Unauthorized => error(AUTHORIZATION_EXPIRED, correlation_id),
        ApiFailure::PermissionMissing => error(PERMISSION_MISSING, correlation_id),
        ApiFailure::NotFound => match asked {
            // The installation is gone or not the person's: nothing to read there.
            Asked::Login | Asked::Installations | Asked::InstallationRepositories => {
                error(PERMISSION_MISSING, correlation_id)
            }
            Asked::Branches => error(REPOSITORY_NOT_ACCESSIBLE, correlation_id),
            Asked::Branch if message.to_ascii_lowercase().contains("branch not found") => {
                error(BRANCH_NOT_FOUND, correlation_id)
            }
            Asked::Branch => error(REPOSITORY_NOT_ACCESSIBLE, correlation_id),
        },
        ApiFailure::Other => error(SERVICE_FAILED, correlation_id),
    }
}

fn transport_failure(transport: &ureq::Transport, correlation_id: &CorrelationId) -> CortexError {
    // The kind of failure only: a transport message can name the address.
    error(UNREACHABLE, correlation_id)
        .with_cause(std::io::Error::other(transport.kind().to_string()))
}

fn read_body(response: ureq::Response) -> Option<String> {
    let mut text = String::new();
    response
        .into_reader()
        .take(MAX_BODY_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= MAX_BODY_BYTES).then_some(text)
}

fn read_json<T: DeserializeOwned>(
    response: ureq::Response,
    correlation_id: &CorrelationId,
) -> Result<T, CortexError> {
    read_body(response)
        .and_then(|body| serde_json::from_str(&body).ok())
        .ok_or_else(|| error(SERVICE_FAILED, correlation_id))
}

#[derive(Deserialize)]
struct Message {
    message: Option<String>,
}

#[derive(Deserialize)]
struct DeviceAnswer {
    device_code: Option<String>,
    user_code: Option<String>,
    verification_uri: Option<String>,
    expires_in: Option<u64>,
    interval: Option<u64>,
    error: Option<String>,
}

/// The answer of the token endpoint, for a device code and for a refresh token alike.
#[derive(Deserialize)]
struct TokenAnswer {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<i64>,
    refresh_token_expires_in: Option<i64>,
    error: Option<String>,
}

impl TokenAnswer {
    fn grant(self) -> Result<GitHubGrant, Option<String>> {
        match self.access_token {
            Some(access_token) if !access_token.is_empty() => Ok(GitHubGrant {
                access_token: Secret::new(access_token),
                refresh_token: self
                    .refresh_token
                    .filter(|t| !t.is_empty())
                    .map(Secret::new),
                expires_in_secs: self.expires_in,
                refresh_expires_in_secs: self.refresh_token_expires_in,
            }),
            _ => Err(self.error),
        }
    }
}

#[derive(Deserialize)]
struct UserAnswer {
    login: String,
}

#[derive(Deserialize)]
struct InstallationsAnswer {
    installations: Vec<InstallationAnswer>,
}

#[derive(Deserialize)]
struct InstallationAnswer {
    id: u64,
    #[serde(default)]
    permissions: std::collections::BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct RepositoriesAnswer {
    repositories: Vec<RepositoryAnswer>,
}

#[derive(Deserialize)]
struct RepositoryAnswer {
    id: u64,
    full_name: String,
    private: bool,
    default_branch: Option<String>,
    html_url: String,
}

#[derive(Deserialize)]
struct BranchAnswer {
    name: String,
    commit: CommitAnswer,
}

#[derive(Deserialize)]
struct CommitAnswer {
    sha: String,
}

impl From<BranchAnswer> for RemoteBranch {
    fn from(branch: BranchAnswer) -> Self {
        Self {
            name: branch.name,
            head: branch.commit.sha,
        }
    }
}

fn page_query(page: usize) -> String {
    format!("per_page={PAGE_SIZE}&page={}", page.max(1))
}

impl GitHubPort for GitHubHttp {
    fn device_code(&self, correlation_id: &CorrelationId) -> Result<DeviceCode, CortexError> {
        self.configured(correlation_id)?;
        // No `scope`: a GitHub App has permissions, not OAuth scopes.
        let answer: DeviceAnswer = self.form(
            "/login/device/code",
            &[("client_id", &self.client_id)],
            correlation_id,
        )?;
        if let Some(code) = answer.error {
            return Err(match judge_poll(&code) {
                PollJudgement::Fail(failed) => error(failed, correlation_id),
                _ => error(SERVICE_FAILED, correlation_id),
            });
        }
        match answer {
            DeviceAnswer {
                device_code: Some(device_code),
                user_code: Some(user_code),
                verification_uri: Some(verification_uri),
                expires_in: Some(expires_in),
                interval,
                ..
            } if verification_uri.starts_with("https://") => Ok(DeviceCode {
                device_code: Secret::new(device_code),
                user_code,
                verification_uri,
                interval: Duration::from_secs(interval.unwrap_or(5)).max(MIN_POLL_INTERVAL),
                expires_in: Duration::from_secs(expires_in),
            }),
            _ => Err(error(SERVICE_FAILED, correlation_id)),
        }
    }

    fn poll(
        &self,
        device_code: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<PollOutcome, CortexError> {
        self.configured(correlation_id)?;
        let answer: TokenAnswer = self.form(
            "/login/oauth/access_token",
            &[
                ("client_id", &self.client_id),
                ("device_code", device_code.expose()),
                ("grant_type", DEVICE_GRANT),
            ],
            correlation_id,
        )?;
        match answer.grant() {
            Ok(grant) => Ok(PollOutcome::Granted(grant)),
            Err(code) => match judge_poll(code.as_deref().unwrap_or_default()) {
                PollJudgement::Wait => Ok(PollOutcome::Pending),
                PollJudgement::Slower => Ok(PollOutcome::SlowDown),
                PollJudgement::Fail(failed) => Err(error(failed, correlation_id)),
            },
        }
    }

    fn refresh(
        &self,
        refresh_token: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<GitHubGrant, CortexError> {
        self.configured(correlation_id)?;
        // No `client_secret`: GitHub does not ask for one when the token came from the device flow.
        let answer: TokenAnswer = self.form(
            "/login/oauth/access_token",
            &[
                ("client_id", &self.client_id),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token.expose()),
            ],
            correlation_id,
        )?;
        answer.grant().map_err(|code| {
            error(
                match code.as_deref() {
                    Some("incorrect_client_credentials" | "device_flow_disabled") => NOT_CONFIGURED,
                    Some("bad_refresh_token" | "bad_verification_code" | "expired_token") => {
                        AUTHORIZATION_EXPIRED
                    }
                    _ => SERVICE_FAILED,
                },
                correlation_id,
            )
        })
    }

    fn login(
        &self,
        access_token: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        let (user, _): (UserAnswer, bool) =
            self.get("/user", access_token, Asked::Login, correlation_id)?;
        Ok(user.login)
    }

    fn installations(
        &self,
        access_token: &Secret,
        page: usize,
        correlation_id: &CorrelationId,
    ) -> Result<Page<Installation>, CortexError> {
        let (answer, has_next): (InstallationsAnswer, bool) = self.get(
            &format!("/user/installations?{}", page_query(page)),
            access_token,
            Asked::Installations,
            correlation_id,
        )?;
        Ok(Page {
            items: answer
                .installations
                .into_iter()
                .map(|installation| Installation {
                    id: installation.id,
                    permissions: installation.permissions.into_iter().collect(),
                })
                .collect(),
            has_next,
        })
    }

    fn installation_repositories(
        &self,
        access_token: &Secret,
        installation_id: u64,
        page: usize,
        correlation_id: &CorrelationId,
    ) -> Result<Page<RemoteRepository>, CortexError> {
        let (answer, has_next): (RepositoriesAnswer, bool) = self.get(
            &format!(
                "/user/installations/{installation_id}/repositories?{}",
                page_query(page)
            ),
            access_token,
            Asked::InstallationRepositories,
            correlation_id,
        )?;
        Ok(Page {
            items: answer
                .repositories
                .into_iter()
                .map(|repository| RemoteRepository {
                    id: repository.id,
                    full_name: repository.full_name,
                    private: repository.private,
                    default_branch: repository.default_branch.unwrap_or_default(),
                    html_url: repository.html_url,
                })
                .collect(),
            has_next,
        })
    }

    fn branches(
        &self,
        access_token: &Secret,
        full_name: &str,
        page: usize,
        correlation_id: &CorrelationId,
    ) -> Result<Page<RemoteBranch>, CortexError> {
        if !is_full_name(full_name) {
            return Err(error(REPOSITORY_NOT_ACCESSIBLE, correlation_id));
        }
        let (answer, has_next): (Vec<BranchAnswer>, bool) = self.get(
            &format!("/repos/{full_name}/branches?{}", page_query(page)),
            access_token,
            Asked::Branches,
            correlation_id,
        )?;
        Ok(Page {
            items: answer.into_iter().map(RemoteBranch::from).collect(),
            has_next,
        })
    }

    fn branch(
        &self,
        access_token: &Secret,
        full_name: &str,
        branch: &str,
        correlation_id: &CorrelationId,
    ) -> Result<RemoteBranch, CortexError> {
        if !is_full_name(full_name) {
            return Err(error(REPOSITORY_NOT_ACCESSIBLE, correlation_id));
        }
        if !is_branch_name(branch) {
            return Err(error(BRANCH_NOT_FOUND, correlation_id));
        }
        // A branch name may hold `/`, which stays a separator; every other character is encoded.
        let encoded = branch
            .split('/')
            .map(percent_encode)
            .collect::<Vec<_>>()
            .join("/");
        let (answer, _): (BranchAnswer, bool) = self.get(
            &format!("/repos/{full_name}/branches/{encoded}"),
            access_token,
            Asked::Branch,
            correlation_id,
        )?;
        Ok(answer.into())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    use cortex_domain::github::{
        BRANCH_NOT_FOUND, CANCELLED, CODE_EXPIRED, DEVICE_FLOW_SCOPES, MAX_PAGES,
    };
    use cortex_domain::testing::SequentialIds;

    use super::*;

    const TOKEN: &str = "ghu_TESTTOKEN0123456789abcdef";

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    fn token() -> Secret {
        Secret::new(TOKEN)
    }

    /// A server on a free port that answers each connection with the next of `answers` and hands back what it was
    /// sent (head and body).
    fn serve(answers: Vec<String>) -> (u16, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let mut seen = Vec::new();
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    head.push_str(&line);
                    if line == "\r\n" {
                        break;
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                seen.push(format!("{head}{}", String::from_utf8(body).unwrap()));
                stream.write_all(answer.as_bytes()).unwrap();
            }
            seen
        });
        (port, handle)
    }

    fn http(status: &str, headers: &[(&str, &str)], body: &str) -> String {
        let extra: String = headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}\r\n"))
            .collect();
        format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\nconnection: close\r\n{extra}content-length: {}\r\n\r\n{body}",
            body.len()
        )
    }

    fn ok(body: &str) -> String {
        http("200 OK", &[], body)
    }

    fn client(port: u16) -> GitHubHttp {
        let base = format!("http://127.0.0.1:{port}");
        GitHubHttp::with_bases("Iv1.testclientid", &base, &base)
    }

    #[test]
    fn a_build_without_an_app_is_not_configured_and_asks_nothing() {
        let client = GitHubHttp::with_bases("", "http://127.0.0.1:9", "http://127.0.0.1:9");
        assert_eq!(
            client.device_code(&cid()).unwrap_err().code(),
            NOT_CONFIGURED
        );
        assert_eq!(
            client
                .poll(&Secret::new("device-code-x"), &cid())
                .unwrap_err()
                .code(),
            NOT_CONFIGURED
        );
        assert_eq!(
            client.refresh(&token(), &cid()).unwrap_err().code(),
            NOT_CONFIGURED
        );
    }

    #[test]
    fn the_device_code_request_sends_only_the_public_client_id() {
        let (port, server) = serve(vec![ok(
            r#"{"device_code":"dc-secret-0123456789","user_code":"WDJB-MJHT","verification_uri":"https://github.com/login/device","expires_in":900,"interval":5}"#,
        )]);
        let code = client(port).device_code(&cid()).unwrap();
        assert_eq!(code.user_code, "WDJB-MJHT");
        assert_eq!(code.interval, Duration::from_secs(5));
        assert_eq!(code.expires_in, Duration::from_secs(900));
        assert_eq!(code.device_code.expose(), "dc-secret-0123456789");

        let seen = server.join().unwrap().remove(0);
        assert!(seen.starts_with("POST /login/device/code "), "{seen}");
        assert!(seen.contains("client_id=Iv1.testclientid"));
        assert!(!seen.contains("client_secret") && !seen.contains("scope"));
        assert_eq!(DEVICE_FLOW_SCOPES, "");
    }

    #[test]
    fn a_device_code_whose_page_is_not_https_is_refused() {
        let (port, _server) = serve(vec![ok(
            r#"{"device_code":"d","user_code":"U","verification_uri":"http://evil.example/x","expires_in":900}"#,
        )]);
        assert_eq!(
            client(port).device_code(&cid()).unwrap_err().code(),
            SERVICE_FAILED
        );
    }

    #[test]
    fn each_poll_answer_maps_to_an_outcome_or_a_typed_error() {
        let (port, server) = serve(vec![
            ok(r#"{"error":"authorization_pending"}"#),
            ok(r#"{"error":"slow_down","interval":10}"#),
            ok(&format!(
                r#"{{"access_token":"{TOKEN}","token_type":"bearer","expires_in":28800,"refresh_token":"ghr_REFRESH0123456789","refresh_token_expires_in":15897600}}"#
            )),
            ok(r#"{"error":"expired_token"}"#),
            ok(r#"{"error":"access_denied"}"#),
            ok(r#"{"error":"device_flow_disabled"}"#),
            ok(r#"{"error":"something_new"}"#),
        ]);
        let client = client(port);
        let device = Secret::new("dc-secret-0123456789");
        assert!(matches!(
            client.poll(&device, &cid()).unwrap(),
            PollOutcome::Pending
        ));
        assert!(matches!(
            client.poll(&device, &cid()).unwrap(),
            PollOutcome::SlowDown
        ));
        let PollOutcome::Granted(grant) = client.poll(&device, &cid()).unwrap() else {
            panic!("a grant");
        };
        assert_eq!(grant.access_token.expose(), TOKEN);
        assert_eq!(grant.expires_in_secs, Some(28_800));
        assert_eq!(
            grant.refresh_token.as_ref().map(Secret::expose),
            Some("ghr_REFRESH0123456789")
        );
        for expected in [CODE_EXPIRED, CANCELLED, NOT_CONFIGURED, SERVICE_FAILED] {
            assert_eq!(client.poll(&device, &cid()).unwrap_err().code(), expected);
        }

        let seen = server.join().unwrap();
        assert!(seen[0].contains("device_code=dc-secret-0123456789"));
        assert!(
            seen[0].contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code")
        );
        assert!(!seen[0].contains("client_secret"));
    }

    #[test]
    fn a_refresh_needs_no_secret_and_a_refused_one_is_an_expired_authorization() {
        let (port, server) = serve(vec![
            ok(&format!(
                r#"{{"access_token":"{TOKEN}","expires_in":28800,"refresh_token":"ghr_NEWREFRESH0123456789","refresh_token_expires_in":15897600}}"#
            )),
            ok(r#"{"error":"bad_refresh_token"}"#),
        ]);
        let client = client(port);
        let grant = client
            .refresh(&Secret::new("ghr_OLD0123456789"), &cid())
            .unwrap();
        assert_eq!(
            grant.refresh_token.as_ref().map(Secret::expose),
            Some("ghr_NEWREFRESH0123456789")
        );
        assert_eq!(
            client
                .refresh(&Secret::new("ghr_OLD0123456789"), &cid())
                .unwrap_err()
                .code(),
            AUTHORIZATION_EXPIRED
        );
        let seen = server.join().unwrap();
        assert!(
            seen[0].contains("grant_type=refresh_token")
                && seen[0].contains("refresh_token=ghr_OLD0123456789")
        );
        assert!(!seen[0].contains("client_secret"));
    }

    #[test]
    fn the_token_travels_only_in_the_authorization_header() {
        let (port, server) = serve(vec![ok(r#"{"login":"octocat","id":1}"#)]);
        assert_eq!(client(port).login(&token(), &cid()).unwrap(), "octocat");
        let seen = server.join().unwrap().remove(0);
        let (head, rest) = seen.split_once("\r\n").unwrap();
        assert!(
            head.starts_with("GET /user HTTP/1.1") && !head.contains(TOKEN),
            "{head}"
        );
        assert!(
            rest.to_lowercase()
                .contains(&format!("authorization: bearer {}", TOKEN.to_lowercase()))
        );
        assert!(
            rest.contains("x-github-api-version: 2022-11-28")
                || rest.contains("X-GitHub-Api-Version: 2022-11-28")
        );
    }

    #[test]
    fn a_list_is_read_page_by_page_following_the_link_header() {
        let page = |ids: &[u64]| {
            let items: Vec<String> = ids
                .iter()
                .map(|id| {
                    format!(
                        r#"{{"id":{id},"full_name":"acme/r{id}","private":{},"default_branch":"main","html_url":"https://github.com/acme/r{id}"}}"#,
                        id % 2 == 0
                    )
                })
                .collect();
            format!(
                r#"{{"total_count":5,"repositories":[{}]}}"#,
                items.join(",")
            )
        };
        let next = r#"<https://api.github.com/x?page=2>; rel="next", <https://api.github.com/x?page=3>; rel="last""#;
        let (port, server) = serve(vec![
            http("200 OK", &[("link", next)], &page(&[1, 2])),
            http("200 OK", &[("link", next)], &page(&[3, 4])),
            http("200 OK", &[], &page(&[5])),
        ]);
        let client = client(port);
        let mut all = Vec::new();
        for number in 1..=MAX_PAGES {
            let page = client
                .installation_repositories(&token(), 77, number, &cid())
                .unwrap();
            all.extend(page.items);
            if !page.has_next {
                break;
            }
        }
        assert_eq!(all.len(), 5);
        assert_eq!(all[1].full_name, "acme/r2");
        assert!(all[1].private && !all[0].private);
        let seen = server.join().unwrap();
        assert!(
            seen[0].starts_with("GET /user/installations/77/repositories?per_page=100&page=1 ")
        );
        assert!(
            seen[2].starts_with("GET /user/installations/77/repositories?per_page=100&page=3 ")
        );
    }

    #[test]
    fn installations_carry_the_permissions_they_were_granted() {
        let (port, _server) = serve(vec![ok(
            r#"{"total_count":1,"installations":[{"id":9,"permissions":{"metadata":"read","contents":"read"}}]}"#,
        )]);
        let page = client(port).installations(&token(), 1, &cid()).unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].id, 9);
        assert!(
            page.items[0]
                .permissions
                .contains(&("metadata".to_owned(), "read".to_owned()))
        );
    }

    #[test]
    fn limits_say_how_long_to_wait_and_are_never_retried_by_themselves() {
        let (port, server) = serve(vec![
            http(
                "403 Forbidden",
                &[
                    ("x-ratelimit-remaining", "0"),
                    ("x-ratelimit-reset", "99999999999"),
                ],
                r#"{"message":"API rate limit exceeded"}"#,
            ),
            http(
                "429 Too Many Requests",
                &[("retry-after", "42")],
                r#"{"message":"slow down"}"#,
            ),
            http(
                "403 Forbidden",
                &[],
                r#"{"message":"You have exceeded a secondary rate limit."}"#,
            ),
        ]);
        let client = client(port);
        for _ in 0..3 {
            let failure = client.login(&token(), &cid()).unwrap_err();
            assert_eq!(failure.code(), RATE_LIMITED);
        }
        assert_eq!(server.join().unwrap().len(), 3);

        let (port, _server) = serve(vec![http(
            "429 Too Many Requests",
            &[("retry-after", "42")],
            "{}",
        )]);
        let failure = super::GitHubHttp::with_bases(
            "x",
            &format!("http://127.0.0.1:{port}"),
            &format!("http://127.0.0.1:{port}"),
        )
        .login(&token(), &cid())
        .unwrap_err();
        assert_eq!(failure.remediation(), Some("Wait about 42 s and retry."));
    }

    #[test]
    fn a_rejected_token_a_missing_permission_and_a_server_error_are_told_apart() {
        let (port, _server) = serve(vec![
            http("401 Unauthorized", &[], r#"{"message":"Bad credentials"}"#),
            http(
                "403 Forbidden",
                &[("x-ratelimit-remaining", "4000")],
                r#"{"message":"Resource not accessible by integration"}"#,
            ),
            http("500 Internal Server Error", &[], "oops"),
        ]);
        let client = client(port);
        let code = |client: &GitHubHttp| client.login(&token(), &cid()).unwrap_err().code();
        assert_eq!(code(&client), AUTHORIZATION_EXPIRED);
        assert_eq!(code(&client), PERMISSION_MISSING);
        assert_eq!(code(&client), SERVICE_FAILED);
    }

    #[test]
    fn a_private_repository_without_access_and_a_removed_branch_are_told_apart() {
        let (port, server) = serve(vec![
            http("404 Not Found", &[], r#"{"message":"Not Found"}"#),
            http("404 Not Found", &[], r#"{"message":"Branch not found"}"#),
            ok(
                r#"{"name":"feature/new thing","commit":{"sha":"abc1234def5678900000000000000000000000ff"}}"#,
            ),
        ]);
        let client = client(port);
        assert_eq!(
            client
                .branches(&token(), "acme/secret", 1, &cid())
                .unwrap_err()
                .code(),
            REPOSITORY_NOT_ACCESSIBLE
        );
        assert_eq!(
            client
                .branch(&token(), "acme/widgets", "gone", &cid())
                .unwrap_err()
                .code(),
            BRANCH_NOT_FOUND
        );
        let branch = client
            .branch(&token(), "acme/widgets", "feature/new thing", &cid())
            .unwrap();
        assert_eq!(branch.head, "abc1234def5678900000000000000000000000ff");
        let seen = server.join().unwrap();
        assert!(seen[0].starts_with("GET /repos/acme/secret/branches?per_page=100&page=1 "));
        assert!(
            seen[2].starts_with("GET /repos/acme/widgets/branches/feature/new%20thing "),
            "{}",
            seen[2]
        );
    }

    #[test]
    fn a_name_that_could_climb_the_url_is_refused_before_any_request() {
        let client = GitHubHttp::with_bases("x", "http://127.0.0.1:9", "http://127.0.0.1:9");
        for name in ["../orgs/x", "acme/widgets?x=1", "acme", ""] {
            assert_eq!(
                client
                    .branches(&token(), name, 1, &cid())
                    .unwrap_err()
                    .code(),
                REPOSITORY_NOT_ACCESSIBLE,
                "{name:?}"
            );
        }
    }

    #[test]
    fn no_answer_is_unreachable_and_the_error_keeps_no_address() {
        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = closed.local_addr().unwrap().port();
        drop(closed);
        let failure = client(port).login(&token(), &cid()).unwrap_err();
        assert_eq!(failure.code(), UNREACHABLE);
        let shown = format!("{failure:?} {failure}");
        assert!(
            !shown.contains("127.0.0.1") && !shown.contains(TOKEN),
            "{shown}"
        );
    }

    #[test]
    fn an_answer_that_is_not_json_is_a_service_failure() {
        let (port, _server) = serve(vec![ok("<html>not json</html>")]);
        assert_eq!(
            client(port).login(&token(), &cid()).unwrap_err().code(),
            SERVICE_FAILED
        );
    }

    #[test]
    fn a_limit_or_a_server_error_while_waiting_is_a_passing_failure_of_the_poll() {
        let (port, _server) = serve(vec![
            http("503 Service Unavailable", &[], "busy"),
            http("429 Too Many Requests", &[], "{}"),
            http("500 Internal Server Error", &[], "oops"),
        ]);
        let client = client(port);
        let device = Secret::new("dc-secret-0123456789");
        for _ in 0..3 {
            assert_eq!(
                client.poll(&device, &cid()).unwrap_err().code(),
                UNREACHABLE
            );
        }
    }

    #[test]
    fn a_renamed_repository_is_told_apart_from_a_failing_service() {
        let (port, server) = serve(vec![
            http(
                "301 Moved Permanently",
                &[("location", "https://api.github.com/repositories/1/branches")],
                "{}",
            ),
            http("302 Found", &[("location", "https://evil.example/x")], "{}"),
            http("304 Not Modified", &[], ""),
        ]);
        let client = client(port);
        let code = |client: &GitHubHttp| {
            client
                .branches(&token(), "acme/old", 1, &cid())
                .unwrap_err()
                .code()
        };
        assert_eq!(code(&client), REPOSITORY_MOVED);
        assert_eq!(code(&client), REPOSITORY_MOVED);
        assert_eq!(code(&client), SERVICE_FAILED);
        // The redirect was not followed: the server saw three requests to itself and nothing else.
        assert_eq!(server.join().unwrap().len(), 3);
    }

    #[test]
    fn a_branch_name_that_could_climb_the_url_is_refused_before_any_request() {
        let client = GitHubHttp::with_bases("x", "http://127.0.0.1:9", "http://127.0.0.1:9");
        for branch in ["..", "a/../b", "/x", "a//b", "x\ny"] {
            assert_eq!(
                client
                    .branch(&token(), "acme/widgets", branch, &cid())
                    .unwrap_err()
                    .code(),
                BRANCH_NOT_FOUND,
                "{branch:?}"
            );
        }
    }
}
