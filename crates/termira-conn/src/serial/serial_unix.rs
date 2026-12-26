//! termios mapping of the serial settings (Unix).

use std::io;

use super::*;

/// `CMSPAR` (linux/termbits: `0x40000000`), absent from the libc crate.
pub(crate) const CMSPAR: libc::tcflag_t = 0x4000_0000;

/// `B…` constant of a standard baud rate.
pub fn baud_constant(baud: u32) -> Option<libc::speed_t> {
    use libc::*;
    Some(match baud {
        50 => B50,
        75 => B75,
        110 => B110,
        134 => B134,
        150 => B150,
        200 => B200,
        300 => B300,
        600 => B600,
        1200 => B1200,
        1800 => B1800,
        2400 => B2400,
        4800 => B4800,
        9600 => B9600,
        19_200 => B19200,
        38_400 => B38400,
        57_600 => B57600,
        115_200 => B115200,
        230_400 => B230400,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        460_800 => B460800,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        500_000 => B500000,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        576_000 => B576000,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        921_600 => B921600,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        1_000_000 => B1000000,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        1_152_000 => B1152000,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        1_500_000 => B1500000,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        2_000_000 => B2000000,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        2_500_000 => B2500000,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        3_000_000 => B3000000,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        3_500_000 => B3500000,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        4_000_000 => B4000000,
        _ => return None,
    })
}

/// Baud rate corresponding to a `B…` constant.
pub fn baud_from_constant(c: libc::speed_t) -> Option<u32> {
    STANDARD_BAUDS.iter().copied().find(|&b| baud_constant(b) == Some(c))
}

impl SerialConfig {
    /// Writes into `t` the flags corresponding to these settings (raw mode).
    pub(crate) fn apply_to(&self, t: &mut libc::termios) -> io::Result<()> {
        // SAFETY: t is a valid, exclusive termios structure.
        unsafe { libc::cfmakeraw(t) };
        t.c_cflag |= libc::CLOCAL | libc::CREAD;
        t.c_cflag &= !(libc::CSIZE | libc::PARENB | libc::PARODD | CMSPAR | libc::CSTOPB | libc::CRTSCTS);
        t.c_cflag |= match self.data_bits {
            DataBits::Five => libc::CS5,
            DataBits::Six => libc::CS6,
            DataBits::Seven => libc::CS7,
            DataBits::Eight => libc::CS8,
        };
        match self.parity {
            Parity::None => {}
            Parity::Even => t.c_cflag |= libc::PARENB,
            Parity::Odd => t.c_cflag |= libc::PARENB | libc::PARODD,
            Parity::Mark => t.c_cflag |= libc::PARENB | libc::PARODD | CMSPAR,
            Parity::Space => t.c_cflag |= libc::PARENB | CMSPAR,
        }
        if self.stop_bits == StopBits::Two {
            t.c_cflag |= libc::CSTOPB;
        }
        t.c_iflag &= !(libc::IXON | libc::IXOFF | libc::IXANY);
        match self.flow {
            FlowControl::None => {}
            FlowControl::Hardware => t.c_cflag |= libc::CRTSCTS,
            FlowControl::Software => t.c_iflag |= libc::IXON | libc::IXOFF,
        }
        // Non-blocking read at the termios level: waiting is done with poll.
        t.c_cc[libc::VMIN] = 0;
        t.c_cc[libc::VTIME] = 0;
        if let Some(c) = baud_constant(self.baud) {
            // SAFETY: t is valid.
            let ok = unsafe { libc::cfsetispeed(t, c) == 0 && libc::cfsetospeed(t, c) == 0 };
            if !ok {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }

    /// Reads back the settings of a terminal descriptor (baud, bits, parity, stop, flow).
    /// The `dtr`, `rts`, and `exclusive` fields cannot be read back here and stay at their default.
    pub(crate) fn from_fd(fd: libc::c_int) -> io::Result<SerialConfig> {
        // SAFETY: structure filled by tcgetattr.
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(fd, &mut t) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut cfg = SerialConfig::default();
        // SAFETY: t is initialized.
        let out = unsafe { libc::cfgetospeed(&t) };
        cfg.baud = match baud_from_constant(out) {
            Some(b) => b,
            None => custom_baud(fd)?.ok_or_else(|| io::Error::other("unrecognized baud rate"))?,
        };
        cfg.data_bits = match t.c_cflag & libc::CSIZE {
            libc::CS5 => DataBits::Five,
            libc::CS6 => DataBits::Six,
            libc::CS7 => DataBits::Seven,
            _ => DataBits::Eight,
        };
        let (pe, po, ms) = (t.c_cflag & libc::PARENB != 0, t.c_cflag & libc::PARODD != 0, t.c_cflag & CMSPAR != 0);
        cfg.parity = match (pe, po, ms) {
            (false, _, _) => Parity::None,
            (true, false, false) => Parity::Even,
            (true, true, false) => Parity::Odd,
            (true, true, true) => Parity::Mark,
            (true, false, true) => Parity::Space,
        };
        cfg.stop_bits = if t.c_cflag & libc::CSTOPB != 0 { StopBits::Two } else { StopBits::One };
        cfg.flow = if t.c_cflag & libc::CRTSCTS != 0 {
            FlowControl::Hardware
        } else if t.c_iflag & (libc::IXON | libc::IXOFF) != 0 {
            FlowControl::Software
        } else {
            FlowControl::None
        };
        Ok(cfg)
    }
}

/// Forces a non-standard baud rate through `termios2` / `BOTHER`.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) fn set_custom_baud(fd: libc::c_int, baud: u32) -> io::Result<()> {
    // SAFETY: structure filled by the TCGETS2 ioctl then written back by TCSETS2.
    let mut t: libc::termios2 = unsafe { std::mem::zeroed() };
    if unsafe { libc::ioctl(fd, libc::TCGETS2, &mut t) } != 0 {
        return Err(io::Error::last_os_error());
    }
    t.c_cflag &= !libc::CBAUD;
    t.c_cflag |= libc::BOTHER;
    t.c_ispeed = baud;
    t.c_ospeed = baud;
    if unsafe { libc::ioctl(fd, libc::TCSETS2, &t) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Baud rate read through `termios2` when it is of type `BOTHER`.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn custom_baud(fd: libc::c_int) -> io::Result<Option<u32>> {
    // SAFETY: see set_custom_baud.
    let mut t: libc::termios2 = unsafe { std::mem::zeroed() };
    if unsafe { libc::ioctl(fd, libc::TCGETS2, &mut t) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((t.c_cflag & libc::CBAUD == libc::BOTHER).then_some(t.c_ospeed))
}

/// macOS: non-standard baud rates go through the `IOSSIOSPEED` ioctl (`_IOW('T', 2, speed_t)`). Written, not run on a Mac.
#[cfg(target_os = "macos")]
pub(crate) fn set_custom_baud(fd: libc::c_int, baud: u32) -> io::Result<()> {
    const IOSSIOSPEED: libc::c_ulong = 0x8008_5402;
    let speed: libc::speed_t = baud as libc::speed_t;
    // SAFETY: the ioctl reads one speed_t through the pointer.
    if unsafe { libc::ioctl(fd, IOSSIOSPEED, &speed) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// macOS keeps the speed in `termios` itself: a non-standard rate cannot be read back.
#[cfg(target_os = "macos")]
fn custom_baud(_fd: libc::c_int) -> io::Result<Option<u32>> {
    Ok(None)
}

/// FreeBSD: `speed_t` is the rate itself, so any rate goes through `cfsetspeed`.
#[cfg(target_os = "freebsd")]
pub(crate) fn set_custom_baud(fd: libc::c_int, baud: u32) -> io::Result<()> {
    // SAFETY: termios is plain data; tcgetattr/tcsetattr get valid pointers.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(fd, &mut t) != 0 || libc::cfsetspeed(&mut t, baud as libc::speed_t) != 0 || libc::tcsetattr(fd, libc::TCSANOW, &t) != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// FreeBSD: the output speed read from `termios` is already the rate.
#[cfg(target_os = "freebsd")]
fn custom_baud(fd: libc::c_int) -> io::Result<Option<u32>> {
    // SAFETY: see set_custom_baud.
    let mut t: libc::termios = unsafe { std::mem::zeroed() };
    if unsafe { libc::tcgetattr(fd, &mut t) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Some(unsafe { libc::cfgetospeed(&t) } as u32).filter(|&b| b > 0))
}
