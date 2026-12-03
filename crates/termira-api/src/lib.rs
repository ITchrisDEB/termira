//! Platform-independent control API for termira.
//!
//! - [`McpServer`]: MCP (Model Context Protocol) server over JSON-RPC 2.0, one message per line.
//! - [`Policy`]: explicit allow list (per tool, per pane, read-only by default).
//! - [`Audit`]: timestamped audit log; [`Confirmer`]: confirmation required before any write.
//! - [`Client`]: library client for the current IPC protocol (`termira-ipc`), which implements [`Backend`].
//!
//! The written specification is in `docs/API.md`.

pub mod audit;
pub mod backend;
pub mod client;
pub mod confirm;
pub mod exec;
pub mod jsonrpc;
pub mod policy;
pub mod server;
pub mod tools;

pub use audit::Audit;
pub use backend::{Backend, BackendError, OpenKind, OpenSpec, PaneInfo};
pub use client::Client;
pub use confirm::{ConfirmRequest, Confirmer};
pub use exec::{Executor, Outcome};
pub use policy::Policy;
pub use server::McpServer;
