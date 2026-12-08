//! Tracking of command-line agents (Claude Code, Codex CLI, Gemini CLI,
//! OpenCode, Aider, generic) in a terminal, per pane.
//!
//! Principles:
//! * everything is opt-in: no LLM, no network, no telemetry;
//! * pure logic: the time is always passed as a parameter (milliseconds),
//!   the only I/O sits behind traits (`Confirm`, `GitRunner`);
//! * what the agent writes on screen is untrusted data: it is never
//!   executed, only analyzed and displayed after sanitization.
//!
//! Modules: [`state`] (state model), [`osc`] and [`scan`] (OSC 9/99/777),
//! [`patterns`] and [`defaults`] (analysis of the visible output), [`config`]
//! (pattern file), [`text`] (sanitization), [`context`], [`notify`]
//! (notification queue), [`msg`] (`msg notice` command), [`guard`]
//! (confirmation and audit), [`worktree`], [`diff`], and [`wtmanager`] (git).

pub mod config;
pub mod context;
pub mod defaults;
pub mod diff;
pub mod guard;
pub mod launch;
pub mod msg;
pub mod notify;
pub mod osc;
pub mod patterns;
pub mod scan;
pub mod state;
pub mod text;
pub mod worktree;
pub mod wtmanager;

pub use state::{AgentKind, AgentState, PaneAgent, Source, StateChange};
