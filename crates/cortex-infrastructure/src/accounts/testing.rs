//! A simulated machine for the account drivers: a temporary home, no network,
//! no CLI and no window.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cortex_domain::error::CortexError;
use cortex_domain::ids::CorrelationId;
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::{FakeCommands, FakeRuntime, SequentialIds};
use cortex_domain::time::Timestamp;
use serde_json::Value;

use super::{AccountHttp, AccountMachine, HttpAnswer, SignInWindow};
use crate::filesystem::LocalFilesystem;

pub(super) fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("accounts"))
}

pub(super) fn now() -> Timestamp {
    Timestamp::from_unix_millis(1_800_000_000_000)
}

/// One request a driver made.
#[derive(Debug, Clone)]
pub(super) struct Sent {
    pub url: String,
    pub authorization: Option<String>,
    pub body: Option<Value>,
}

/// A provider that answers what it was told to, in order.
#[derive(Default)]
pub(super) struct FakeHttp {
    answers: Mutex<VecDeque<HttpAnswer>>,
    sent: Mutex<Vec<Sent>>,
}

impl FakeHttp {
    pub fn answer(&self, status: u16, body: &str) {
        self.answers.lock().unwrap().push_back(HttpAnswer {
            status,
            body: body.to_owned(),
            retry_after_seconds: (status == 429).then_some(120),
        });
    }

    pub fn sent(&self) -> Vec<Sent> {
        self.sent.lock().unwrap().clone()
    }

    fn reply(&self, sent: Sent) -> Result<HttpAnswer, String> {
        self.sent.lock().unwrap().push(sent);
        self.answers
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| "offline".to_owned())
    }
}

impl AccountHttp for FakeHttp {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpAnswer, String> {
        self.reply(Sent {
            url: url.to_owned(),
            authorization: headers
                .iter()
                .find(|(name, _)| *name == "Authorization")
                .map(|(_, value)| (*value).to_owned()),
            body: None,
        })
    }

    fn post_json(&self, url: &str, body: &Value) -> Result<HttpAnswer, String> {
        self.reply(Sent {
            url: url.to_owned(),
            authorization: None,
            body: Some(body.clone()),
        })
    }
}

#[derive(Debug, Clone)]
pub(super) struct Opened {
    pub args: Vec<String>,
    pub environment: Vec<(String, String)>,
}

#[derive(Default)]
pub(super) struct FakeWindow {
    opened: Mutex<Vec<Opened>>,
}

impl FakeWindow {
    pub fn opened(&self) -> Vec<Opened> {
        self.opened.lock().unwrap().clone()
    }
}

impl SignInWindow for FakeWindow {
    fn open(
        &self,
        _executable: &Path,
        args: &[&str],
        environment: &[(String, String)],
        _correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.opened.lock().unwrap().push(Opened {
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            environment: environment.to_vec(),
        });
        Ok(())
    }
}

pub(super) struct World {
    directory: tempfile::TempDir,
    pub http: Arc<FakeHttp>,
    pub window: Arc<FakeWindow>,
    pub commands: Arc<FakeCommands>,
    variables: Arc<Mutex<BTreeMap<String, String>>>,
}

impl World {
    pub fn new() -> Self {
        Self {
            directory: tempfile::tempdir().unwrap(),
            http: Arc::default(),
            window: Arc::default(),
            commands: Arc::default(),
            variables: Arc::default(),
        }
    }

    pub fn user_home(&self) -> PathBuf {
        self.directory.path().join("user")
    }

    pub fn root(&self) -> PathBuf {
        self.directory.path().join("accounts")
    }

    pub fn runtime(&self, runtime_id: &str) -> Arc<dyn AgentRuntime> {
        Arc::new(FakeRuntime::new(runtime_id))
    }

    pub fn set_variable(&self, name: &str, value: &str) {
        self.variables
            .lock()
            .unwrap()
            .insert(name.to_owned(), value.to_owned());
    }

    pub fn machine(&self) -> AccountMachine {
        let variables = Arc::clone(&self.variables);
        AccountMachine {
            root: self.root(),
            user_home: self.user_home(),
            variables: Arc::new(move |name| variables.lock().unwrap().get(name).cloned()),
            filesystem: Arc::new(LocalFilesystem),
            window: self.window.clone(),
        }
    }
}
