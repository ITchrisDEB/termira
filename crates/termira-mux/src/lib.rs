//! Terminal multiplexer for termira: one daemon per user holds the panes
//! (PTY + `Term` from `termira-term`); clients attach, detach, and reattach without
//! ever killing the shells. See `docs/MUX.md` for the architecture, the protocol, and the limits.
//!
//! Entry points for the `termira mux …` subcommands:
//! * `mux daemon`: [`Daemon::run_foreground`];
//! * `mux proxy`: [`run_stdio_proxy`];
//! * every other one: [`Client`] with a [`Domain`], after [`ensure_daemon`] when needed.

#![cfg(unix)]

pub mod client;
pub mod codec;
mod conn;
pub mod daemon;
pub mod domain;
pub mod guests;
pub mod pane;
pub mod paths;
pub mod persist;
pub mod procs;
pub mod proto;
pub mod predict;
pub mod proxy;
mod reparent;
pub mod roam;
pub mod share;
pub mod snapshot;
pub mod state;
pub mod tls;

pub use client::{ensure_daemon, Client};
pub use daemon::{Daemon, DaemonConfig};
pub use domain::{Domain, SshDomain};
pub use tls::{Identity, TlsDomain, TlsListen, Trust};
pub use paths::Paths;
pub use proto::{LayoutOp, Msg, PaneId, Request, SnapshotMsg, SpawnSpec, TreeItem, NEW_TAB};
pub use reparent::{node_of, tree_items};
pub use proxy::{run_proxy, run_proxy_as, run_stdio_proxy, run_stdio_proxy_as};
pub use state::{PaneInfo, SessionTree};
