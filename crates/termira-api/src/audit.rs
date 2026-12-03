//! Timestamped audit log: one JSON line per event, appended to the end of the file.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use termira_json::Value;

/// Clock: (Unix seconds, milliseconds).
pub type Clock = Box<dyn Fn() -> (u64, u32) + Send>;

fn system_clock() -> (u64, u32) {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    (d.as_secs(), d.subsec_millis())
}

/// Civil date from the days elapsed since 1970-01-01 (H. Hinnant's algorithm, public domain).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// `2026-11-27T10:00:00.123Z`
pub fn format_timestamp(secs: u64, millis: u32) -> String {
    let (y, mo, d) = civil_from_days((secs / 86_400) as i64);
    let rem = secs % 86_400;
    format!("{y:04}-{mo:02}-{d:02}T{:02}:{:02}:{:02}.{millis:03}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Shared buffer, for tests or a live display.
#[derive(Clone, Default)]
pub struct SharedBuf(pub Arc<Mutex<Vec<u8>>>);

impl SharedBuf {
    pub fn contents(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap_or_else(|e| e.into_inner())).into_owned()
    }
}

impl Write for SharedBuf {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct Audit {
    sink: Option<Box<dyn Write + Send>>,
    clock: Clock,
}

impl Audit {
    /// No writes (log disabled): avoid this outside tests; writes into a pane require a log.
    pub fn disabled() -> Audit {
        Audit { sink: None, clock: Box::new(system_clock) }
    }

    pub fn to_writer(w: impl Write + Send + 'static) -> Audit {
        Audit { sink: Some(Box::new(w)), clock: Box::new(system_clock) }
    }

    /// Append-only file, created mode 0600 (the log may contain fragments of input).
    pub fn to_file(path: &Path) -> io::Result<Audit> {
        let mut o = OpenOptions::new();
        o.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        Ok(Audit::to_writer(o.open(path)?))
    }

    pub fn with_clock(mut self, clock: Clock) -> Audit {
        self.clock = clock;
        self
    }

    pub fn is_enabled(&self) -> bool {
        self.sink.is_some()
    }

    /// Records an event. A write error is returned: the caller then refuses the action.
    pub fn record(&mut self, event: &str, tool: &str, pane: Option<u64>, detail: Value) -> io::Result<()> {
        let Some(sink) = self.sink.as_mut() else { return Ok(()) };
        let (s, ms) = (self.clock)();
        let line = Value::object([
            ("ts", Value::from(format_timestamp(s, ms))),
            ("event", event.into()),
            ("tool", tool.into()),
            ("pane", Value::from(pane)),
            ("detail", detail),
        ]);
        let mut text = termira_json::to_string(&line);
        text.push('\n');
        sink.write_all(text.as_bytes())?;
        sink.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps() {
        assert_eq!(format_timestamp(0, 0), "1970-01-01T00:00:00.000Z");
        assert_eq!(format_timestamp(951_782_400, 5), "2000-02-29T00:00:00.005Z");
        assert_eq!(format_timestamp(1_795_773_600, 123), "2026-11-27T10:00:00.123Z");
        assert_eq!(format_timestamp(4_102_444_799, 999), "2099-12-31T23:59:59.999Z");
    }

    #[test]
    fn records_json_lines() {
        let buf = SharedBuf::default();
        let mut a = Audit::to_writer(buf.clone()).with_clock(Box::new(|| (0, 7)));
        a.record("call", "read_screen", Some(3), Value::object([("n", Value::from(1u64))])).unwrap();
        let line = buf.contents();
        assert!(line.ends_with('\n'));
        let v = termira_json::parse(line.trim()).unwrap();
        assert_eq!(v["ts"].as_str(), Some("1970-01-01T00:00:00.007Z"));
        assert_eq!(v["pane"].as_u64(), Some(3));
    }
}
