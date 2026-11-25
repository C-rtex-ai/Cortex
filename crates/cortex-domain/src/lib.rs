//! Cortex Domain layer (Plan §6.3): structured errors, state machines, value
//! types and the ports the Core requires from infrastructure. It depends on no
//! other Cortex layer; infrastructure implements the ports defined here.

pub mod agent;
pub mod agent_manager;
pub mod approval;
pub mod behavior;
pub mod collaboration;
pub mod conversation;
pub mod error;
pub mod event;
pub mod execution;
pub mod feed;
pub mod flow;
pub mod github;
pub mod handoff;
pub mod hook;
pub mod identity;
pub mod ids;
pub mod lifecycle;
pub mod local_repository;
pub mod message;
pub mod model_routing;
pub mod name;
pub mod oauth;
pub mod orchestrator;
pub mod output;
pub mod percent;
pub mod permission;
pub mod planning;
pub mod ports;
pub mod process;
pub mod project;
pub mod project_context;
pub mod proposal;
pub mod redaction;
pub mod resource;
pub mod routing;
pub mod runtime;
pub mod scheduler;
pub mod secret;
pub mod session;
pub mod settings;
pub mod setup;
pub mod skill;
pub mod snapshot;
pub mod supervision;
pub mod task;
pub mod terminal;
pub mod terminal_session;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod time;
pub mod usage;
pub mod verification;
pub mod work;
pub mod workspace;
