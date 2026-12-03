//! Serial-port configuration and application of `termios` settings (libc only).
//!
//! The port is put in raw mode (no echo, no line processing), with `CLOCAL | CREAD`.
//! Standard baud rates go through the termios `B…` constants; the others go through
//! `termios2` / `BOTHER` (ioctl `TCSETS2`), which the Linux kernel accepts or rejects depending on the driver.

use std::io;

/// Number of data bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataBits {
    Five,
    Six,
    Seven,
    Eight,
}

/// Parity. `Mark`/`Space` use `CMSPAR` ("stick" parity, specific to Linux).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parity {
    None,
    Odd,
    Even,
    Mark,
    Space,
}

/// Stop bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopBits {
    One,
    Two,
}

/// Flow control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowControl {
    None,
    /// RTS/CTS (`CRTSCTS`).
    Hardware,
    /// XON/XOFF (`IXON | IXOFF`).
    Software,
}

/// Complete settings of a serial port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerialConfig {
    pub baud: u32,
    pub data_bits: DataBits,
    pub parity: Parity,
    pub stop_bits: StopBits,
    pub flow: FlowControl,
    /// State to force on the DTR line after opening (`None`: leave it alone).
    pub dtr: Option<bool>,
    /// Same for RTS.
    pub rts: Option<bool>,
    /// Requests exclusive access (`TIOCEXCL`): a second unprivileged `open` then fails.
    pub exclusive: bool,
}

impl Default for SerialConfig {
    fn default() -> Self {
        SerialConfig {
            baud: 115_200,
            data_bits: DataBits::Eight,
            parity: Parity::None,
            stop_bits: StopBits::One,
            flow: FlowControl::None,
            dtr: None,
            rts: None,
            exclusive: false,
        }
    }
}

/// Baud rates that have a `B…` constant on Linux (a subset of those in termios.h).
pub const STANDARD_BAUDS: &[u32] = &[
    50, 75, 110, 134, 150, 200, 300, 600, 1200, 1800, 2400, 4800, 9600, 19_200, 38_400, 57_600, 115_200, 230_400,
    460_800, 500_000, 576_000, 921_600, 1_000_000, 1_152_000, 1_500_000, 2_000_000, 2_500_000, 3_000_000,
    3_500_000, 4_000_000,
];

/// Minimum and maximum baud rate accepted by [`SerialConfig::validate`].
pub const BAUD_RANGE: (u32, u32) = (50, 4_000_000);

impl SerialConfig {
    /// Rejects a baud rate outside [`BAUD_RANGE`].
    pub fn validate(&self) -> io::Result<()> {
        if self.baud < BAUD_RANGE.0 || self.baud > BAUD_RANGE.1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("baud {} is outside {}..={}", self.baud, BAUD_RANGE.0, BAUD_RANGE.1),
            ));
        }
        Ok(())
    }
}

#[cfg(unix)]
mod serial_unix;
#[cfg(unix)]
pub use serial_unix::*;
