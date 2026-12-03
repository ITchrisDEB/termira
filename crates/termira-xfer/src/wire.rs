//! Command format: `OSC 5113 ; key=value ; key=value … ST`. Key names are those of the specification (`ac`, `id`, `fid`, `n`…);
//! long names are accepted too. Unknown keys are ignored. Code written for termira (MIT).

use termira_gfx::base64;

pub const OSC_NUMBER: &str = "5113";
/// Maximum size of a data chunk, in bytes (before base64).
pub const CHUNK: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Send,
    File,
    Data,
    EndData,
    Receive,
    Cancel,
    Status,
    Finish,
}

impl Action {
    fn parse(s: &str) -> Option<Action> {
        Some(match s {
            "send" => Action::Send,
            "file" => Action::File,
            "data" => Action::Data,
            "end_data" => Action::EndData,
            "receive" => Action::Receive,
            "cancel" => Action::Cancel,
            "status" => Action::Status,
            "finish" => Action::Finish,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Action::Send => "send",
            Action::File => "file",
            Action::Data => "data",
            Action::EndData => "end_data",
            Action::Receive => "receive",
            Action::Cancel => "cancel",
            Action::Status => "status",
            Action::Finish => "finish",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Compression {
    #[default]
    None,
    Zlib,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FileType {
    #[default]
    Regular,
    Directory,
    Symlink,
    Link,
}

impl FileType {
    fn name(self) -> &'static str {
        match self {
            FileType::Regular => "regular",
            FileType::Directory => "directory",
            FileType::Symlink => "symlink",
            FileType::Link => "link",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Transmission {
    #[default]
    Simple,
    Rsync,
}

/// A command received from the program in the terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub action: Action,
    pub id: String,
    pub file_id: String,
    /// Value of the `bypass` field, already decoded from base64 (`sha256:…`).
    pub bypass: Option<String>,
    pub quiet: u8,
    pub mtime: Option<i64>,
    pub perms: Option<u32>,
    pub size: Option<i64>,
    pub name: Option<String>,
    pub status: Option<String>,
    pub parent: Option<String>,
    pub data: Vec<u8>,
    pub compression: Compression,
    pub file_type: FileType,
    pub transmission: Transmission,
}

/// `safe_string`: `[0-9a-zA-Z_:./@-]`, non-empty, at most 256 characters.
pub fn safe_string(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_:./@-".contains(&b))
}

fn int(v: &str) -> Option<i64> {
    v.parse().ok()
}

fn b64_string(v: &str) -> Option<String> {
    String::from_utf8(base64::decode(v.as_bytes())?).ok()
}

/// Parses a command body (what follows `5113;`). `None`: invalid command, to be ignored.
pub fn parse(body: &str) -> Option<Command> {
    let mut c = Command {
        action: Action::Status,
        id: String::new(),
        file_id: String::new(),
        bypass: None,
        quiet: 0,
        mtime: None,
        perms: None,
        size: None,
        name: None,
        status: None,
        parent: None,
        data: Vec::new(),
        compression: Compression::None,
        file_type: FileType::Regular,
        transmission: Transmission::Simple,
    };
    let mut action = None;
    for field in body.split(';').filter(|f| !f.is_empty()) {
        let (k, v) = field.split_once('=')?;
        match k {
            "ac" | "action" => action = Some(Action::parse(v)?),
            "id" => {
                if !safe_string(v) {
                    return None;
                }
                c.id = v.to_string();
            }
            "fid" | "file_id" => {
                if !safe_string(v) {
                    return None;
                }
                c.file_id = v.to_string();
            }
            "pw" | "bypass" => c.bypass = Some(b64_string(v)?),
            "q" | "quiet" => c.quiet = u8::try_from(int(v)?.clamp(0, 2)).ok()?,
            "mod" | "mtime" => c.mtime = Some(int(v)?).filter(|t| *t >= 0),
            "prm" | "permissions" => c.perms = Some(int(v)?).filter(|p| *p >= 0).map(|p| (p & 0o7777) as u32),
            "sz" | "size" => c.size = Some(int(v)?).filter(|s| *s >= 0),
            "n" | "name" => c.name = Some(b64_string(v)?),
            "st" | "status" => c.status = Some(b64_string(v)?),
            "pr" | "parent" => {
                if !safe_string(v) {
                    return None;
                }
                c.parent = Some(v.to_string());
            }
            "d" | "data" => c.data = base64::decode(v.as_bytes())?,
            "zip" | "compression" => {
                c.compression = match v {
                    "none" => Compression::None,
                    "zlib" => Compression::Zlib,
                    _ => return None,
                }
            }
            "ft" | "file_type" => {
                c.file_type = match v {
                    "regular" => FileType::Regular,
                    "directory" => FileType::Directory,
                    "symlink" => FileType::Symlink,
                    "link" => FileType::Link,
                    _ => return None,
                }
            }
            "tt" | "transmission_type" => {
                c.transmission = match v {
                    "simple" => Transmission::Simple,
                    "rsync" => Transmission::Rsync,
                    _ => return None,
                }
            }
            _ => {}
        }
    }
    c.action = action?;
    if c.id.is_empty() {
        return None;
    }
    Some(c)
}

/// Reply class, for the `quiet` setting: 1 drops acknowledgements, 2 also drops errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Ack,
    Error,
    Data,
}

/// A reply to send to the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub class: Class,
    pub action: Action,
    pub id: String,
    pub file_id: Option<String>,
    pub status: Option<String>,
    pub name: Option<String>,
    pub mtime: Option<i64>,
    pub perms: Option<u32>,
    pub size: Option<i64>,
    pub parent: Option<String>,
    pub file_type: Option<FileType>,
    pub data: Option<Vec<u8>>,
    pub transmission: Option<Transmission>,
}

impl Reply {
    pub fn new(class: Class, action: Action, id: &str) -> Reply {
        Reply { class, action, id: id.to_string(), file_id: None, status: None, name: None, mtime: None, perms: None, size: None, parent: None, file_type: None, data: None, transmission: None }
    }

    /// `status` reply; the class is inferred from the text: `OK`, `STARTED`, `PROGRESS`, `CANCELED` are acknowledgements, the rest are errors.
    pub fn status(id: &str, file_id: Option<&str>, text: &str) -> Reply {
        let class = if matches!(text, "OK" | "STARTED" | "PROGRESS" | "CANCELED") { Class::Ack } else { Class::Error };
        let mut r = Reply::new(class, Action::Status, id);
        r.file_id = file_id.map(str::to_string);
        r.status = Some(text.to_string());
        r
    }

    /// Complete sequence to write into the terminal.
    pub fn to_osc(&self) -> String {
        let mut s = format!("\x1b]{OSC_NUMBER};ac={};id={}", self.action.name(), self.id);
        let mut put = |k: &str, v: String| {
            s.push(';');
            s.push_str(k);
            s.push('=');
            s.push_str(&v);
        };
        if let Some(f) = &self.file_id {
            put("fid", f.clone());
        }
        if let Some(t) = self.file_type {
            put("ft", t.name().to_string());
        }
        if let Some(m) = self.mtime {
            put("mod", m.to_string());
        }
        if let Some(p) = self.perms {
            put("prm", p.to_string());
        }
        if let Some(z) = self.size {
            put("sz", z.to_string());
        }
        if let Some(p) = &self.parent {
            put("pr", p.clone());
        }
        if let Some(t) = self.transmission {
            put("tt", if t == Transmission::Rsync { "rsync" } else { "simple" }.to_string());
        }
        if let Some(n) = &self.name {
            put("n", base64::encode(n.as_bytes()));
        }
        if let Some(st) = &self.status {
            put("st", base64::encode(st.as_bytes()));
        }
        if let Some(d) = &self.data {
            put("d", base64::encode(d));
        }
        s.push_str("\x1b\\");
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exemple_de_la_specification() {
        // "action=send id=test name=somefile size=3 data=01 02 03"
        let c = parse("ac=send;id=test;n=c29tZWZpbGU=;sz=3;d=AQID").unwrap();
        assert_eq!(c.action, Action::Send);
        assert_eq!(c.id, "test");
        assert_eq!(c.name.as_deref(), Some("somefile"));
        assert_eq!(c.size, Some(3));
        assert_eq!(c.data, vec![1, 2, 3]);
    }

    #[test]
    fn mot_de_passe_de_la_specification() {
        let c = parse("ac=send;id=mysession;pw=c2hhMjU2OjE5MmJkMjE1OTE1ZWVhYThjMmIyYTRjMGY4Zjg1MTgyNjQ5N2QxMmIzMDAzNmQ4YjViMWI0ZmM0NDExY2FmMmM=").unwrap();
        assert_eq!(c.bypass.as_deref(), Some("sha256:192bd215915eeaa8c2b2a4c0f8f851826497d12b30036d8b5b1b4fc4411caf2c"));
    }

    #[test]
    fn cles_inconnues_ignorees_et_noms_longs_acceptes() {
        let c = parse("action=file;id=a;file_id=f1;zzz=1;file_type=directory;mtime=5;permissions=493;quiet=2").unwrap();
        assert_eq!((c.action, c.file_id.as_str(), c.file_type, c.mtime, c.perms, c.quiet), (Action::File, "f1", FileType::Directory, Some(5), Some(0o755), 2));
    }

    #[test]
    fn commandes_invalides_ignorees() {
        for bad in [
            "",
            "id=x",                       // no action
            "ac=send",                    // no identifier
            "ac=nope;id=x",               // unknown action
            "ac=send;id=a b",             // character not allowed in a safe_string
            "ac=send;id=a;n=!!!",         // invalid base64
            "ac=file;id=a;zip=gzip",      // unknown enumeration
            "ac=file;id=a;sz=abc",        // invalid integer
            "ac=file;id=",                // empty identifier
            "ac=send;id=a;noequals",      // field without "="
        ] {
            assert!(parse(bad).is_none(), "{bad:?}");
        }
        // Negative values: "unspecified".
        let c = parse("ac=file;id=a;mod=-1;prm=-1;sz=-1").unwrap();
        assert_eq!((c.mtime, c.perms, c.size), (None, None, None));
    }

    #[test]
    fn serialisation_de_reponses() {
        let r = Reply::status("s1", Some("f1"), "PROGRESS");
        assert_eq!(r.class, Class::Ack);
        let osc = r.to_osc();
        assert!(osc.starts_with("\x1b]5113;ac=status;id=s1;fid=f1;st=") && osc.ends_with("\x1b\\"));
        let body = osc.trim_start_matches("\x1b]5113;").trim_end_matches("\x1b\\");
        let back = parse(body).unwrap();
        assert_eq!(back.status.as_deref(), Some("PROGRESS"));
        assert_eq!(Reply::status("s", None, "EPERM:non").class, Class::Error);
    }
}
