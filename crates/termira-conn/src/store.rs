//! File of saved connections (`connections.toml`, next to the configuration): one table per connection,
//! the key is the stable identifier.
//!
//! ```toml
//! [connections.prod]
//! type = "ssh"                 # ssh | serial | command
//! name = "Production"
//! host = "prod.example.com"
//! user = "deploy"
//! port = 22
//! identity_file = "~/.ssh/id_ed25519"
//! jump = "bastion"
//! group = "work"
//! tags = ["web"]
//!
//! [connections.routeur]
//! type = "serial"
//! device = "/dev/ttyUSB0"
//! baud = 115200                # data_bits 5-8, parity none|odd|even|mark|space, stop_bits 1|2, flow none|hardware|software
//!
//! [connections.outils]
//! type = "command"
//! argv = ["htop"]
//! ```
//!
//! Everything is validated (`Connection::validate`): an invalid file is rejected with the name of the offending connection.

use termira_toml::{Table, Value};

use crate::model::{Connection, Kind, SerialSpec};
use crate::serial::{DataBits, FlowControl, Parity, SerialConfig, StopBits};
use crate::sshcmd::SshSpec;

fn text(t: &Table, k: &str) -> Result<Option<String>, String> {
    match t.get(k) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(v) => Err(format!("`{k}` must be a string (found: {})", v.type_name())),
    }
}

fn int(t: &Table, k: &str) -> Result<Option<i64>, String> {
    match t.get(k) {
        None => Ok(None),
        Some(Value::Integer(i)) => Ok(Some(*i)),
        Some(v) => Err(format!("`{k}` must be an integer (found: {})", v.type_name())),
    }
}

fn flag(t: &Table, k: &str) -> Result<Option<bool>, String> {
    match t.get(k) {
        None => Ok(None),
        Some(Value::Boolean(b)) => Ok(Some(*b)),
        Some(v) => Err(format!("`{k}` must be true or false (found: {})", v.type_name())),
    }
}

fn strings(t: &Table, k: &str) -> Result<Vec<String>, String> {
    match t.get(k) {
        None => Ok(vec![]),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| v.as_str().map(str::to_string).ok_or_else(|| format!("`{k}` must contain only strings")))
            .collect(),
        Some(v) => Err(format!("`{k}` must be a list of strings (found: {})", v.type_name())),
    }
}

const KNOWN_SSH: &[&str] = &["type", "name", "host", "user", "port", "identity_file", "jump", "options", "group", "tags"];
const KNOWN_SERIAL: &[&str] = &["type", "name", "device", "baud", "data_bits", "parity", "stop_bits", "flow", "dtr", "rts", "exclusive", "group", "tags"];
const KNOWN_COMMAND: &[&str] = &["type", "name", "argv", "group", "tags"];

fn serial_spec(t: &Table) -> Result<SerialSpec, String> {
    let device = text(t, "device")?.ok_or("`device` is required")?;
    let mut c = SerialConfig::default();
    if let Some(b) = int(t, "baud")? {
        c.baud = u32::try_from(b).map_err(|_| "`baud` out of range".to_string())?;
    }
    c.data_bits = match int(t, "data_bits")? {
        None | Some(8) => DataBits::Eight,
        Some(7) => DataBits::Seven,
        Some(6) => DataBits::Six,
        Some(5) => DataBits::Five,
        Some(n) => return Err(format!("`data_bits`: 5, 6, 7, or 8 (found: {n})")),
    };
    c.parity = match text(t, "parity")?.as_deref() {
        None | Some("none") => Parity::None,
        Some("odd") => Parity::Odd,
        Some("even") => Parity::Even,
        Some("mark") => Parity::Mark,
        Some("space") => Parity::Space,
        Some(o) => return Err(format!("`parity`: none, odd, even, mark, or space (found: {o:?})")),
    };
    c.stop_bits = match int(t, "stop_bits")? {
        None | Some(1) => StopBits::One,
        Some(2) => StopBits::Two,
        Some(n) => return Err(format!("`stop_bits`: 1 or 2 (found: {n})")),
    };
    c.flow = match text(t, "flow")?.as_deref() {
        None | Some("none") => FlowControl::None,
        Some("hardware") => FlowControl::Hardware,
        Some("software") => FlowControl::Software,
        Some(o) => return Err(format!("`flow`: none, hardware, or software (found: {o:?})")),
    };
    c.dtr = flag(t, "dtr")?;
    c.rts = flag(t, "rts")?;
    c.exclusive = flag(t, "exclusive")?.unwrap_or(false);
    Ok(SerialSpec { device, config: c })
}

fn unknown(t: &Table, known: &[&str]) -> Result<(), String> {
    match t.keys().find(|k| !known.contains(k)) {
        Some(k) => Err(format!("unknown key `{k}`")),
        None => Ok(()),
    }
}

fn one(id: &str, t: &Table) -> Result<Connection, String> {
    let kind = match text(t, "type")?.as_deref() {
        Some("ssh") => {
            unknown(t, KNOWN_SSH)?;
            let mut options = Vec::new();
            if let Some(Value::Table(o)) = t.get("options") {
                for (k, v) in o.iter() {
                    let v = v.as_str().ok_or_else(|| format!("`options.{k}` must be a string"))?;
                    options.push((k.to_string(), v.to_string()));
                }
            }
            Kind::Ssh(SshSpec {
                host: text(t, "host")?.ok_or("`host` is required")?,
                user: text(t, "user")?,
                port: int(t, "port")?.map(|p| u16::try_from(p).map_err(|_| "`port` out of range".to_string())).transpose()?,
                identity_file: text(t, "identity_file")?,
                proxy_jump: text(t, "jump")?,
                options,
            })
        }
        Some("serial") => {
            unknown(t, KNOWN_SERIAL)?;
            Kind::Serial(serial_spec(t)?)
        }
        Some("command") => {
            unknown(t, KNOWN_COMMAND)?;
            Kind::Command(strings(t, "argv")?)
        }
        Some(o) => return Err(format!("`type`: ssh, serial, or command (found: {o:?})")),
        None => return Err("`type` is required".into()),
    };
    let mut c = Connection::new(id, text(t, "name")?.unwrap_or_else(|| id.to_string()), kind);
    c.group = text(t, "group")?;
    c.tags = strings(t, "tags")?;
    c.validate().map_err(|e| e.to_string())?;
    Ok(c)
}

/// Reads the contents of `connections.toml`.
pub fn parse(src: &str) -> Result<Vec<Connection>, String> {
    let root = termira_toml::parse(src).map_err(|e| e.to_string())?;
    let Value::Table(root) = root else { return Err("the file must be a table".into()) };
    if let Some(k) = root.keys().find(|k| *k != "connections") {
        return Err(format!("unknown key `{k}` (only the [connections] table is expected)"));
    }
    let Some(conns) = root.get("connections") else { return Ok(vec![]) };
    let Value::Table(conns) = conns else { return Err("`connections` must be a table".into()) };
    let mut out = Vec::new();
    for (id, v) in conns.iter() {
        let Value::Table(t) = v else { return Err(format!("[connections.{id}] must be a table")) };
        out.push(one(id, t).map_err(|e| format!("[connections.{id}]: {e}"))?);
    }
    Ok(out)
}

/// Reads the file; missing = no connections.
pub fn load(path: &std::path::Path) -> Result<Vec<Connection>, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => parse(&t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Launch;

    const FILE: &str = r#"
[connections.prod]
type = "ssh"
name = "Production"
host = "prod.example.com"
user = "deploy"
port = 2222
identity_file = "~/.ssh/id"
jump = "bastion"
group = "work"
tags = ["web", "critical"]
[connections.prod.options]
ServerAliveInterval = "30"

[connections.routeur]
type = "serial"
device = "/dev/ttyUSB0"
baud = 9600
data_bits = 7
parity = "even"
stop_bits = 2
flow = "hardware"

[connections.outils]
type = "command"
argv = ["htop", "-d", "5"]
"#;

    #[test]
    fn reads_the_three_kinds() {
        let c = parse(FILE).unwrap();
        assert_eq!(c.len(), 3);
        let prod = c.iter().find(|x| x.id == "prod").unwrap();
        assert_eq!(prod.name, "Production");
        assert_eq!(prod.group.as_deref(), Some("work"));
        assert_eq!(prod.tags, ["web", "critical"]);
        let Launch::Process(argv) = prod.launch().unwrap() else { panic!("ssh = process") };
        assert_eq!(argv[0], "ssh");
        assert!(argv.iter().any(|a| a == "2222") && argv.last().unwrap().contains("prod.example.com"), "{argv:?}");
        let r = c.iter().find(|x| x.id == "routeur").unwrap();
        let Launch::Serial(s) = r.launch().unwrap() else { panic!("serial") };
        assert_eq!((s.config.baud, s.config.data_bits, s.config.parity, s.config.stop_bits, s.config.flow), (9600, DataBits::Seven, Parity::Even, StopBits::Two, FlowControl::Hardware));
        let o = c.iter().find(|x| x.id == "outils").unwrap();
        assert_eq!(o.launch().unwrap(), Launch::Process(vec!["htop".into(), "-d".into(), "5".into()]));
    }

    #[test]
    fn refuses_what_is_wrong_and_says_which_connection() {
        for (bad, why) in [
            ("[connections.a]\ntype = \"ssh\"\n", "host"),
            ("[connections.a]\ntype = \"ssh\"\nhost = \"-oProxyCommand=x\"\n", "host name"),
            ("[connections.a]\ntype = \"serial\"\ndevice = \"/etc/passwd\"\n", "serial device"),
            ("[connections.a]\ntype = \"serial\"\ndevice = \"/dev/ttyS0\"\nbaud = 7\n", "baud"),
            ("[connections.a]\ntype = \"serial\"\ndevice = \"/dev/ttyS0\"\nparity = \"x\"\n", "parity"),
            ("[connections.a]\ntype = \"command\"\nargv = []\n", "command"),
            ("[connections.a]\ntype = \"telnet\"\n", "type"),
            ("[connections.a]\ntype = \"command\"\nargv = [\"ls\"]\nbogus = 1\n", "bogus"),
            ("[connections.\"a b\"]\ntype = \"command\"\nargv = [\"ls\"]\n", "identifier"),
            ("autre = 1\n", "unknown"),
        ] {
            let e = parse(bad).expect_err(bad);
            assert!(e.contains(why), "{bad:?} -> {e}");
        }
        assert!(parse("[connections.zz]\ntype = \"ssh\"\n").unwrap_err().contains("[connections.zz]"));
    }

    #[test]
    fn missing_file_means_no_connection() {
        assert!(load(std::path::Path::new("/nonexistent/connections.toml")).unwrap().is_empty());
    }
}
