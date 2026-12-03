//! termira-xfer: file transfer over the TTY (the `OSC 5113` protocol described in the kitty documentation), with no external dependency.
//! Written for termira (MIT) from the protocol description; no kitty code (GPLv3) is copied.
//! The application connects this crate to the terminal: it passes the commands read by the VT parser, shows the approval request, writes the
//! replies into the terminal, and calls `pump` while data remains to send.

pub mod policy;
pub mod session;
pub mod sha256;
pub mod wire;
pub mod zlib;

pub use policy::Policy;
pub use session::{Output, Transfer};
pub use wire::{parse, Command, Reply};
