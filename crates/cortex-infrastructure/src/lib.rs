//! Cortex Infrastructure layer (Plan §6.4): implementations of the Domain ports
//! and the OS-facing pieces of startup (directories, instance lock,
//! configuration). It depends only on the Domain.

pub mod artifacts;
pub mod avatar;
pub mod beta_access;
pub mod browser;
pub mod clock;
pub mod collaboration;
pub mod commands;
pub mod config;
pub mod dirs;
pub mod dpapi;
pub mod event_bus;
pub mod filesystem;
pub mod github_api;
pub mod github_store;
pub mod identity_store;
pub mod ids;
pub mod instance_lock;
pub mod jitter;
pub mod locator;
pub mod local_repository;
pub mod logger;
pub mod loopback;
pub mod oauth_store;
pub mod onboarding;
mod orphans;
pub mod planner;
pub mod policies;
pub mod preferences;
pub mod processes;
pub mod project_scan;
mod pty;
pub mod repositories;
pub mod router;
pub mod runtimes;
pub mod secrets;
pub mod skills;
pub mod startup;
pub mod storage;
pub mod supabase_auth;
pub mod transcripts;
pub mod verification;
pub mod windows_cmd;
pub mod workspaces;
pub mod worktrees;
