//! termira-a11y: a hand-written D-Bus layer (marshalling, messages, transport) for talking to
//! the desktop AT-SPI, with no dependencies: the wire protocol (`dbus`) and the terminal's AT-SPI objects (`atspi`).

pub mod dbus {
    #[cfg(unix)]
    pub mod conn;
    pub mod marshal;
    pub mod message;
    #[cfg(unix)]
    pub mod transport;
    pub mod types;
}

pub mod atspi;
#[cfg(unix)]
pub mod server;
