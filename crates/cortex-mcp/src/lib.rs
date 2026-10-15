//! Cortex MCP server (ADR 0008): the Presentation layer that exposes the Cortex
//! API to MCP clients over Streamable HTTP on `127.0.0.1`, and, through a
//! public URL, to remote clients that authorize with OAuth 2.1 (ADR 0010).
//!
//! It holds no Agent state and no business rule. Every tool authenticates the
//! caller through the Cortex API, runs one of its `*_as` use cases and maps the
//! result to the tool's stable shape; who may do what is decided in the Core.
//! The composition root binds an [`McpListener`], hands its endpoint to the
//! Core and, once the Core is `READY`, starts an [`McpServer`] on it. The crate
//! never logs: a failure reaches the operator through the structured error the
//! client receives or through the Core's own log, found by correlation id.

mod errors;
mod html;
mod http;
mod oauth;
mod protocol;
mod server;
mod tools;
mod url;

pub use server::{McpListener, McpServer};
