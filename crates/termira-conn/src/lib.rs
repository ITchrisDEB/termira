//! termira-conn: connections for termira — serial port (termios via libc), SSH hosts read from
//! `~/.ssh/config`, safe construction of the `ssh` command line, and a model of saved
//! connections. See `docs/CONNECTIONS.md`. SSH itself is not reimplemented: the system `ssh` is launched.

pub mod detect;
pub mod glob;
pub mod model;
#[cfg(unix)]
pub mod port;
pub mod serial;
pub mod store;
pub mod sshcmd;
pub mod sshconfig;
#[cfg(unix)]
pub mod transport;
