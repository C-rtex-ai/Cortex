//! Who holds which credential (TODO 6.4, ADR 0008): the user's token and the
//! credential of each Session, which `start_session` issues and hands the
//! runtime's process through its environment.

use std::mem;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cortex_domain::agent::AgentRole;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{AgentId, CorrelationId, SessionId};
use cortex_domain::ports::{LogLevel, LogRecord, UserToken, UserTokenStore};
use cortex_domain::secret::Secret;
use cortex_domain::session::SessionRegistry;
use cortex_domain::time::Timestamp;

use crate::context::{CallContext, Caller, Origin};
use crate::{Access, CortexApi, failure_record};

/// How often a refused credential is logged at most. Anyone who can reach the
/// MCP port can repeat a call without a credential at will: one record per
/// call would rotate everything else, the permission decisions included, out
/// of the log.
const REFUSAL_LOG_INTERVAL_MILLIS: i64 = 10_000;

/// Variable carrying the endpoint of the Cortex MCP server to a runtime.
pub const MCP_URL_ENV: &str = "CORTEX_MCP_URL";
/// Variable carrying the credential of the Session to a runtime.
pub const MCP_TOKEN_ENV: &str = "CORTEX_MCP_TOKEN";

const MODULE: &str = "application.credentials";

/// Whether local MCP clients may use the user token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTokenStatus {
    pub enabled: bool,
}

/// The Cortex MCP server as the Core needs to know it: where runtimes reach it
/// and the token that identifies the user, with where a change of it is kept.
pub struct McpAccess {
    /// `http://127.0.0.1:<port>/mcp`.
    pub endpoint: String,
    /// The HTTPS origin that reaches the server from outside (`mcp.public_url`
    /// of the configuration, already validated, with no final `/`), if any.
    pub public_url: Option<String>,
    user_token: Mutex<UserToken>,
    token_store: Arc<dyn UserTokenStore>,
}

impl McpAccess {
    pub fn new(
        endpoint: String,
        user_token: UserToken,
        token_store: Arc<dyn UserTokenStore>,
        public_url: Option<String>,
    ) -> Self {
        Self {
            endpoint,
            public_url,
            user_token: Mutex::new(user_token),
            token_store,
        }
    }

    /// Whether `credential` is the user token and local clients may use it.
    fn local_token_matches(&self, credential: &str) -> bool {
        let token = self.token();
        token.enabled && token.token.matches(credential)
    }

    /// The token's value, on or off, for the redaction set.
    pub(crate) fn user_token_value(&self) -> String {
        self.token().token.expose().to_owned()
    }

    fn token(&self) -> MutexGuard<'_, UserToken> {
        self.user_token
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
    /// `B` of ADR 0010, the base of the OAuth endpoints and the issuer: the
    /// public URL when there is one, else `http://127.0.0.1:<port>`.
    pub fn base_url(&self) -> &str {
        self.public_url
            .as_deref()
            .unwrap_or_else(|| self.endpoint.strip_suffix("/mcp").unwrap_or(&self.endpoint))
    }

    /// The resource the OAuth tokens are for: `B/mcp`.
    pub fn resource(&self) -> String {
        format!("{}/mcp", self.base_url())
    }

    /// Every name of the resource a client may ask a token for: `B/mcp` and,
    /// with a public URL, the local endpoint too.
    pub(crate) fn resources(&self) -> Vec<String> {
        let mut resources = vec![self.resource()];
        if !resources.contains(&self.endpoint) {
            resources.push(self.endpoint.clone());
        }
        resources
    }
}

/// The credentials issued to Sessions. A credential is honoured only while
/// its Session is live (`SessionRegistry::is_live`), checked when it is
/// presented, so no path that ends a Session has to revoke it; dead entries
/// are dropped when they are presented and on each issue. Lock order: this
/// one, then the `SessionRegistry`'s, never the reverse.
#[derive(Default)]
pub(crate) struct SessionCredentials(Mutex<Vec<Issued>>);

struct Issued {
    credential: Secret,
    agent_id: AgentId,
    session_id: SessionId,
}

impl SessionCredentials {
    pub(crate) fn issue(
        &self,
        credential: Secret,
        agent_id: &AgentId,
        session_id: &SessionId,
        sessions: &SessionRegistry,
    ) {
        let mut issued = self.lock();
        issued.retain(|entry| sessions.is_current(&entry.agent_id, &entry.session_id));
        issued.push(Issued {
            credential,
            agent_id: agent_id.clone(),
            session_id: session_id.clone(),
        });
    }

    /// The Session `candidate` was issued to, if that Session is live. Every
    /// entry is compared, each in constant time, so the answer does not
    /// depend on where a match is.
    pub(crate) fn resolve(
        &self,
        candidate: &str,
        sessions: &SessionRegistry,
    ) -> Option<(AgentId, SessionId)> {
        let mut issued = self.lock();
        // A fold, not a search that stops at the first match.
        let found = issued
            .iter()
            .enumerate()
            .fold(None, |found, (index, entry)| {
                if entry.credential.matches(candidate) {
                    Some(index)
                } else {
                    found
                }
            })?;
        let entry = &issued[found];
        if sessions.is_live(&entry.agent_id, &entry.session_id) {
            Some((entry.agent_id.clone(), entry.session_id.clone()))
        } else {
            issued.swap_remove(found);
            None
        }
    }

    /// Every credential issued, for the exact redaction of a verification's
    /// output (ADR 0020): an Agent may have written its own into a file the
    /// project's command prints.
    pub(crate) fn values(&self) -> Vec<String> {
        self.lock()
            .iter()
            .map(|issued| issued.credential.expose().to_owned())
            .collect()
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Issued>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// When refused credentials were last logged, and how many were refused since
/// without a record.
#[derive(Default)]
pub(crate) struct LogThrottle(Mutex<Refusals>);

#[derive(Default)]
struct Refusals {
    last_logged: Option<Timestamp>,
    unlogged: u64,
}

impl LogThrottle {
    /// `Some(n)` when the refusal at `now` is to be logged, `n` being the
    /// refusals left unlogged before it; `None` when it is only counted.
    pub(crate) fn record(&self, now: Timestamp) -> Option<u64> {
        let mut refusals = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let due = refusals.last_logged.is_none_or(|last| {
            now.as_unix_millis() - last.as_unix_millis() >= REFUSAL_LOG_INTERVAL_MILLIS
        });
        if due {
            refusals.last_logged = Some(now);
            Some(mem::take(&mut refusals.unlogged))
        } else {
            refusals.unlogged += 1;
            None
        }
    }
}

impl CortexApi {
    /// Resolves who presents `credential` through `origin`: the user (the
    /// token of the MCP record), the Agent of a live Session or a remote client
    /// with a live OAuth access token (ADR 0010). Refused with
    /// `auth.credential_missing` without one and `auth.credential_invalid`
    /// for any other value, a credential of an ended Session included (the
    /// same answer, so it does not tell whether that Session existed). The
    /// credential is never part of a message or a log record, and refusals
    /// are logged at most once every 10 s, with the count of those left out.
    pub fn authenticate(
        &self,
        origin: Origin,
        credential: Option<&str>,
    ) -> Result<CallContext, CortexError> {
        self.admit(
            Access::Read,
            |correlation_id| {
                let Some(credential) = credential.filter(|credential| !credential.is_empty())
                else {
                    return Err(credential_missing(correlation_id));
                };
                let user = self
                    .mcp
                    .as_ref()
                    .is_some_and(|mcp| mcp.local_token_matches(credential));
                let mut role = AgentRole::Worker;
                let caller = if user {
                    Caller::User
                } else if let Some((agent_id, session_id)) =
                    self.credentials.resolve(credential, &self.sessions)
                {
                    // Read now, for this request: the role of an Agent cannot
                    // change while the session this credential belongs to is
                    // live (ADR 0035), and it never outlives that session.
                    role = self.agents.get(&agent_id, correlation_id)?.role();
                    Caller::Agent {
                        agent_id,
                        session_id,
                    }
                } else if let Some(client_id) = self.oauth_client_for(credential) {
                    Caller::Client { client_id }
                } else {
                    return Err(credential_invalid(correlation_id));
                };
                Ok(CallContext::new(origin, caller).with_agent_role(role))
            },
            |error| self.log_refusal("authenticate", origin, error),
        )
    }

    /// Whether local MCP clients may use the user token (SEC-002), for the
    /// MCP screen; never its value. `mcp.disabled` while the server is off.
    pub fn local_token_status(&self) -> Result<LocalTokenStatus, CortexError> {
        self.run_use_case("local_token_status", Access::Read, |correlation_id| {
            let mcp = self.mcp_on(correlation_id)?;
            Ok(LocalTokenStatus {
                enabled: mcp.token().enabled,
            })
        })
    }

    /// Turns the user token on or off for local clients. Desktop only: a
    /// person decides that whoever reads the data directory may act as them.
    pub fn set_local_token_enabled(&self, enabled: bool) -> Result<LocalTokenStatus, CortexError> {
        self.run_use_case("set_local_token_enabled", Access::Write, |correlation_id| {
            let mcp = self.mcp_on(correlation_id)?;
            let mut token = mcp.token();
            let changed = UserToken {
                token: token.token.clone(),
                enabled,
            };
            mcp.token_store.save(&changed, correlation_id)?;
            *token = changed;
            drop(token);
            self.log.log(
                LogRecord::new(
                    LogLevel::Info,
                    MODULE,
                    "mcp.local_token_changed",
                    correlation_id,
                )
                .field("enabled", if enabled { "true" } else { "false" }),
            );
            Ok(LocalTokenStatus { enabled })
        })
    }

    /// Replaces the user token with a new one; the old value stops working at
    /// once, for every client that has it. Whether it is on stays. Desktop only.
    pub fn regenerate_local_token(&self) -> Result<LocalTokenStatus, CortexError> {
        self.run_use_case("regenerate_local_token", Access::Write, |correlation_id| {
            let mcp = self.mcp_on(correlation_id)?;
            let mut token = mcp.token();
            let regenerated = UserToken {
                token: self.secrets.new_secret(),
                enabled: token.enabled,
            };
            mcp.token_store.save(&regenerated, correlation_id)?;
            *token = regenerated;
            let enabled = token.enabled;
            drop(token);
            self.log.log(LogRecord::new(
                LogLevel::Info,
                MODULE,
                "mcp.local_token_regenerated",
                correlation_id,
            ));
            Ok(LocalTokenStatus { enabled })
        })
    }

    /// The user token's value, for the window's Copy button: the only place
    /// it is shown, now that the file holds it sealed. Desktop only.
    pub fn reveal_local_token(&self) -> Result<Secret, CortexError> {
        self.run_use_case("reveal_local_token", Access::Read, |correlation_id| {
            Ok(self.mcp_on(correlation_id)?.token().token.clone())
        })
    }

    fn mcp_on(&self, correlation_id: &CorrelationId) -> Result<&McpAccess, CortexError> {
        self.mcp.as_ref().ok_or_else(|| {
            CortexError::new(
                "mcp.disabled",
                ErrorCategory::User,
                "The MCP server is off",
                correlation_id,
            )
            .with_remediation("Set mcp.enabled to true in config.json and restart Cortex.")
        })
    }

    /// Logs the refusal of a call no credential stands behind (a failed
    /// authentication, a failure of an OAuth endpoint): at most once every
    /// 10 s, with the count of those left out. The caller of an anonymous
    /// endpoint can repeat it at will, so one record per call would rotate
    /// everything else out of the log.
    pub(crate) fn log_refusal(&self, operation: &str, origin: Origin, error: &CortexError) {
        if let Some(unlogged) = self.refused_credentials.record(self.clock.now()) {
            let mut record = failure_record(operation, error, origin, None);
            if unlogged > 0 {
                let unlogged = u32::try_from(unlogged).unwrap_or(u32::MAX);
                record = record.field("unlogged_refusals", unlogged);
            }
            self.log.log(record);
        }
    }
}

fn credential_missing(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "auth.credential_missing",
        ErrorCategory::User,
        "The call carries no credential",
        correlation_id,
    )
    .with_remediation("Send `Authorization: Bearer <credential>` with a valid Cortex credential.")
}

fn credential_invalid(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "auth.credential_invalid",
        ErrorCategory::User,
        "The credential is not valid: it is unknown, or the agent session it belonged to ended",
        correlation_id,
    )
    .with_remediation("Send a current Cortex credential.")
}

/// Authentication, the credential of each Session and the permission gate
/// of the use cases a surface shares (TODO 6.3–6.5).
#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cortex_domain::agent::{Agent, InteractionMode};
    use cortex_domain::error::ErrorCategory;
    use cortex_domain::lifecycle::AgentState;
    use cortex_domain::ports::{LogLevel, LogValue};
    use cortex_domain::testing::FakeRuntime;

    use super::*;
    use crate::fixture::{Fixture, MCP_ENDPOINT, RUNTIME, USER_TOKEN};
    use crate::{AgentChange, CreateAgentRequest};

    fn with_agent(fixture: Fixture) -> (Fixture, Agent) {
        let project = fixture.api.create_project("Cortex", &fixture.root).unwrap();
        let agent = fixture
            .api
            .create_agent(request(project.project_id().clone(), "Coder"))
            .unwrap();
        (fixture, agent)
    }

    fn request(project_id: cortex_domain::ids::ProjectId, name: &str) -> CreateAgentRequest {
        CreateAgentRequest {
            display_name: name.to_owned(),
            project_id,
            runtime_id: RUNTIME.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        }
    }

    fn runtime(fixture: &Fixture) -> std::sync::Arc<FakeRuntime> {
        fixture.runtimes.fake(RUNTIME)
    }

    fn user(fixture: &Fixture) -> CallContext {
        fixture
            .api
            .authenticate(Origin::Mcp, Some(USER_TOKEN))
            .unwrap()
    }

    /// No log record carries a credential, whatever field it is in.
    fn assert_no_credential_logged(fixture: &Fixture, credentials: &[&str]) {
        for record in fixture.log.records() {
            let shown = format!("{record:?}");
            for credential in credentials {
                assert!(!shown.contains(credential), "{shown}");
            }
        }
    }

    #[test]
    fn a_call_without_a_credential_or_with_an_unknown_one_is_refused_and_logged_without_it() {
        let fixture = Fixture::with_mcp();

        let cases = [
            (None, "auth.credential_missing"),
            (Some(""), "auth.credential_missing"),
            (Some("not-a-credential"), "auth.credential_invalid"),
            (Some("user-tokeN"), "auth.credential_invalid"),
        ];
        for (credential, code) in cases {
            let error = fixture
                .api
                .authenticate(Origin::Mcp, credential)
                .unwrap_err();
            assert_eq!(error.code(), code, "{credential:?}");
            assert_eq!(error.category(), ErrorCategory::User);
            assert!(error.remediation().is_some());
        }

        // A flood of refusals is one record, then one every 10 s with a count.
        assert_eq!(fixture.log.failures().len(), 1);
        fixture.clock.advance(9_999);
        fixture.api.authenticate(Origin::Mcp, None).unwrap_err();
        assert_eq!(fixture.log.failures().len(), 1);
        fixture.clock.advance(1);
        fixture.api.authenticate(Origin::Mcp, None).unwrap_err();
        let failures = fixture.log.failures();
        assert_eq!(failures.len(), 2);
        for record in &failures {
            assert_eq!(record.level, LogLevel::Warn);
            assert!(
                record
                    .fields
                    .contains(&("operation", LogValue::from("authenticate")))
            );
            assert!(record.fields.contains(&("origin", LogValue::from("mcp"))));
        }
        assert_eq!(
            failures[1].fields.last(),
            Some(&("unlogged_refusals", LogValue::from(4_u32))),
            "three of the cases and the call at 9 999 ms"
        );
        assert_no_credential_logged(&fixture, &["not-a-credential", "user-tokeN"]);
    }

    #[test]
    fn the_user_token_identifies_the_user_and_only_while_the_mcp_server_is_on() {
        let on = Fixture::with_mcp();
        let context = user(&on);
        assert_eq!(context.origin(), Origin::Mcp);
        assert_eq!(context.caller(), &Caller::User);

        let off = Fixture::new();
        let error = off
            .api
            .authenticate(Origin::Mcp, Some(USER_TOKEN))
            .unwrap_err();
        assert_eq!(error.code(), "auth.credential_invalid");
    }

    /// SEC-002: the user token works only while the user has it on; turning
    /// it off or regenerating it is saved and takes effect at once.
    #[test]
    fn the_user_token_works_only_while_it_is_on_and_a_new_one_retires_the_old() {
        let fixture = Fixture::with_mcp();
        let refused = |token: &str| {
            fixture
                .api
                .authenticate(Origin::Mcp, Some(token))
                .unwrap_err()
                .code()
        };

        let off = fixture.api.set_local_token_enabled(false).unwrap();
        assert!(!off.enabled);
        assert_eq!(refused(USER_TOKEN), "auth.credential_invalid");
        assert!(!fixture.api.local_token_status().unwrap().enabled);

        fixture.api.set_local_token_enabled(true).unwrap();
        assert!(
            fixture
                .api
                .authenticate(Origin::Mcp, Some(USER_TOKEN))
                .is_ok()
        );

        let regenerated = fixture.api.regenerate_local_token().unwrap();
        assert!(regenerated.enabled, "a new token keeps the switch");
        assert_eq!(refused(USER_TOKEN), "auth.credential_invalid");
        let new = fixture.api.reveal_local_token().unwrap();
        assert!(!new.matches(USER_TOKEN));
        let context = fixture
            .api
            .authenticate(Origin::Mcp, Some(new.expose()))
            .unwrap();
        assert_eq!(context.caller(), &Caller::User);

        let saved = fixture.token_store.saved();
        assert_eq!(
            saved.iter().map(|token| token.enabled).collect::<Vec<_>>(),
            [false, true, true]
        );
        assert!(saved[2].token.matches(new.expose()));
        assert!(
            fixture
                .log
                .records()
                .iter()
                .all(|record| !format!("{record:?}").contains(new.expose())),
            "the value is never logged"
        );
    }

    #[test]
    fn the_user_token_cannot_be_changed_while_the_mcp_server_is_off() {
        let fixture = Fixture::new();

        for error in [
            fixture.api.local_token_status().map(drop).unwrap_err(),
            fixture
                .api
                .set_local_token_enabled(true)
                .map(drop)
                .unwrap_err(),
            fixture.api.regenerate_local_token().map(drop).unwrap_err(),
            fixture.api.reveal_local_token().map(drop).unwrap_err(),
        ] {
            assert_eq!(error.code(), "mcp.disabled");
        }
        assert!(fixture.token_store.saved().is_empty());
    }

    #[test]
    fn each_session_gets_the_endpoint_and_a_credential_of_its_own_that_names_its_agent() {
        let (fixture, agent) = with_agent(Fixture::with_mcp());

        fixture.api.start_agent(agent.agent_id()).unwrap();

        assert_eq!(
            runtime(&fixture).environments(),
            [vec![
                (MCP_URL_ENV.to_owned(), MCP_ENDPOINT.to_owned()),
                (MCP_TOKEN_ENV.to_owned(), "secret-1".to_owned()),
            ]]
        );
        let context = fixture
            .api
            .authenticate(Origin::Mcp, Some("secret-1"))
            .unwrap();
        let Caller::Agent { agent_id, .. } = context.caller() else {
            panic!("a Session credential identifies an Agent");
        };
        assert_eq!(agent_id, agent.agent_id());
        assert_no_credential_logged(&fixture, &["secret-1"]);
    }

    #[test]
    fn without_the_mcp_server_a_session_gets_no_variable() {
        let (fixture, agent) = with_agent(Fixture::new());

        fixture.api.start_agent(agent.agent_id()).unwrap();

        assert_eq!(runtime(&fixture).environments(), [Vec::new()]);
    }

    #[test]
    fn the_credential_of_a_session_that_ended_is_refused_and_a_new_session_gets_a_new_one() {
        let (fixture, agent) = with_agent(Fixture::with_mcp());
        let id = agent.agent_id();

        fixture.api.start_agent(id).unwrap();
        fixture.api.stop_agent(id).unwrap();
        let stopped = fixture
            .api
            .authenticate(Origin::Mcp, Some("secret-1"))
            .unwrap_err();
        assert_eq!(stopped.code(), "auth.credential_invalid");

        fixture.api.start_agent(id).unwrap();
        runtime(&fixture).sessions()[1].exit_by_itself(1);
        assert_eq!(
            fixture.api.get_agent(id).unwrap().state(),
            AgentState::Crashed
        );
        let crashed = fixture
            .api
            .authenticate(Origin::Mcp, Some("secret-2"))
            .unwrap_err();
        assert_eq!(crashed.code(), "auth.credential_invalid");

        fixture.api.restart_agent(id).unwrap();
        assert!(
            fixture
                .api
                .authenticate(Origin::Mcp, Some("secret-3"))
                .is_ok()
        );
        for ended in ["secret-1", "secret-2"] {
            assert!(fixture.api.authenticate(Origin::Mcp, Some(ended)).is_err());
        }
    }

    #[test]
    fn an_agent_caller_may_read_and_nothing_else_and_every_denial_is_logged() {
        let (fixture, agent) = with_agent(Fixture::with_mcp());
        let id = agent.agent_id();
        let project = fixture.api.list_projects().unwrap().remove(0);
        fixture.api.start_agent(id).unwrap();
        let caller = fixture
            .api
            .authenticate(Origin::Mcp, Some("secret-1"))
            .unwrap();
        let failures_before = fixture.log.failures().len();

        assert_eq!(fixture.api.list_projects_as(&caller).unwrap().len(), 1);
        assert_eq!(fixture.api.list_agents_as(&caller).unwrap().len(), 1);
        assert_eq!(
            fixture.api.get_agent_as(&caller, id).unwrap().state(),
            AgentState::Ready
        );
        assert!(fixture.api.agent_events_as(&caller, None).is_ok());
        assert!(fixture.api.list_runtimes_as(&caller).is_ok());

        let denied = [
            (
                "create_agent",
                fixture
                    .api
                    .create_agent_as(&caller, request(project.project_id().clone(), "Rogue"))
                    .map(drop),
            ),
            (
                "send_to_agent",
                fixture.api.send_to_agent_as(&caller, id, "hello"),
            ),
            (
                "start_agent",
                fixture.api.start_agent_as(&caller, id).map(drop),
            ),
            (
                "stop_agent",
                fixture.api.stop_agent_as(&caller, id).map(drop),
            ),
            (
                "interrupt_agent",
                fixture.api.interrupt_agent_as(&caller, id).map(drop),
            ),
        ];

        let failures = fixture.log.failures()[failures_before..].to_vec();
        assert_eq!(failures.len(), denied.len());
        for ((operation, result), record) in denied.into_iter().zip(&failures) {
            let error = result.unwrap_err();
            assert_eq!(error.code(), "permission.denied", "{operation}");
            assert_eq!(error.category(), ErrorCategory::User);
            assert!(error.message().contains(id.as_str()));
            assert!(error.message().contains(operation));
            assert_eq!(record.level, LogLevel::Warn);
            assert_eq!(
                record.fields,
                [
                    ("operation", LogValue::from(operation)),
                    ("code", LogValue::from("permission.denied")),
                    ("message", LogValue::from(error.message())),
                    ("origin", LogValue::from("mcp")),
                    ("caller", LogValue::from(format!("agent:{id}"))),
                ]
            );
        }
        assert_eq!(
            fixture.api.list_agents().unwrap().len(),
            1,
            "nothing created"
        );
        assert_eq!(
            fixture.api.get_agent(id).unwrap().state(),
            AgentState::Ready,
            "nothing stopped"
        );
        assert!(
            runtime(&fixture).sessions()[0].inputs().is_empty(),
            "nothing sent"
        );
        assert!(
            !fixture
                .log
                .records()
                .iter()
                .any(|record| record.event == "permission.granted"),
            "a denial is never recorded as granted"
        );
    }

    #[test]
    fn the_user_through_mcp_gets_the_effect_of_the_desktop_and_its_writes_are_recorded() {
        let fixture = Fixture::with_mcp();
        let project = fixture.api.create_project("Cortex", &fixture.root).unwrap();
        let context = user(&fixture);

        let created = fixture
            .api
            .create_agent_as(&context, request(project.project_id().clone(), "Coder"))
            .unwrap();
        let started = fixture
            .api
            .start_agent_as(&context, created.agent_id())
            .unwrap();
        fixture
            .api
            .send_to_agent_as(&context, created.agent_id(), "hello")
            .unwrap();
        let stopped = fixture
            .api
            .stop_agent_as(&context, created.agent_id())
            .unwrap();

        assert_eq!(created.state(), AgentState::Created);
        assert_eq!(started.state(), AgentState::Ready);
        assert_eq!(stopped.state(), AgentState::Stopped);
        assert_eq!(
            fixture.api.get_agent(created.agent_id()).unwrap(),
            stopped,
            "the desktop sees what the MCP did"
        );
        assert_eq!(runtime(&fixture).sessions()[0].inputs(), ["hello"]);
        let granted: Vec<_> = fixture
            .log
            .records()
            .into_iter()
            .filter(|record| record.event == "permission.granted")
            .map(|record| (record.level, record.fields))
            .collect();
        let expected = |operation: &str, class: &str| {
            (
                LogLevel::Info,
                vec![
                    ("operation", LogValue::from(operation)),
                    ("class", LogValue::from(class)),
                    ("origin", LogValue::from("mcp")),
                    ("caller", LogValue::from("user")),
                ],
            )
        };
        assert_eq!(
            granted,
            [
                expected("create_agent", "write"),
                expected("start_agent", "control"),
                expected("send_to_agent", "write"),
                expected("stop_agent", "control"),
            ],
            "reads are not recorded; the desktop's calls neither"
        );
        let changes: Vec<_> = fixture
            .api
            .agent_events_as(&context, None)
            .unwrap()
            .events
            .into_iter()
            .map(|event| match event.change {
                AgentChange::StateChanged { to, .. } => to.as_str(),
                AgentChange::Created => "created",
                AgentChange::Removed => "removed",
                AgentChange::TurnCompleted { .. } => "turn completed",
                AgentChange::TurnFailed { .. } => "turn failed",
            })
            .collect();
        assert_eq!(
            changes,
            ["created", "STARTING", "READY", "STOPPING", "STOPPED"]
        );
    }
}
