//! Sessions (D26, D27): a conversation kept in one JSON file,
//! `$HOME/.local/state/rig/sessions/<name>.json`, rewritten atomically after every step and
//! size-checked before it is read back.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::api::Message;
use crate::history::History;
use crate::tools::write_atomic_path;

/// The longest session name, in bytes.
pub const MAX_NAME: usize = 64;

/// The session file format this rig writes and reads.
pub const FORMAT_VERSION: u32 = 1;

/// The slack over `max_history` a file may have on load (the header, a last step).
pub const LOAD_SLACK: usize = 64 * 1024;

/// A valid session name: 1–64 bytes of `[A-Za-z0-9._-]`, not starting with `.`. It is a
/// plain file name, so it can never leave the session directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionName(String);

impl SessionName {
    /// The name, or the error text for an invalid one (without a `rig: ` prefix).
    pub fn parse(s: &str) -> Result<SessionName, String> {
        let allowed = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-');
        if s.is_empty() || s.len() > MAX_NAME || s.starts_with('.') || !s.bytes().all(allowed) {
            return Err(format!(
                "invalid session name {s:?}: use letters, digits, '.', '_' and '-' \
                 (at most {MAX_NAME}, not starting with '.')"
            ));
        }
        Ok(SessionName(s.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SessionName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// `$HOME/.local/state/rig/sessions`, reading `HOME` through `lookup`. An error when `HOME`
/// is unset or empty.
pub fn session_dir(lookup: impl Fn(&str) -> Option<String>) -> Result<PathBuf, String> {
    match lookup("HOME") {
        Some(home) if !home.trim().is_empty() => {
            Ok(Path::new(&home).join(".local/state/rig/sessions"))
        }
        _ => Err("HOME is not set, so there is no place for sessions".to_owned()),
    }
}

/// The file's contents: a header and the messages as the model sees them, trimmed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionFile {
    pub version: u32,
    pub model: String,
    /// Unix seconds.
    pub created: u64,
    pub updated: u64,
    pub messages: Vec<Message>,
}

/// The same, borrowing the messages, so saving does not copy the history.
#[derive(Serialize)]
struct SessionFileRef<'a> {
    version: u32,
    model: &'a str,
    created: u64,
    updated: u64,
    messages: &'a [Message],
}

/// Read first, to tell a file of another version from one that is not JSON.
#[derive(Deserialize)]
struct Probe {
    version: u32,
}

/// Why a session file cannot be loaded.
#[derive(Debug)]
pub enum SessionError {
    /// The file is larger than `max` bytes; it was not read.
    TooLarge { size: u64, max: u64 },
    /// It could not be read.
    Io(io::Error),
    /// It is not a session file in JSON.
    NotJson(String),
    /// It was written in another format version.
    Version(u32),
    /// It holds no messages.
    Empty,
    /// Its first message is not the system prompt.
    NoSystem,
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SessionError::TooLarge { size, max } => {
                write!(f, "the file is {size} bytes, more than the {max} allowed")
            }
            SessionError::Io(e) => write!(f, "{e}"),
            SessionError::NotJson(e) => write!(f, "not a session file: {e}"),
            SessionError::Version(v) => write!(
                f,
                "format version {v}; this rig reads version {FORMAT_VERSION}"
            ),
            SessionError::Empty => f.write_str("it holds no messages"),
            SessionError::NoSystem => f.write_str("its first message is not the system prompt"),
        }
    }
}

impl std::error::Error for SessionError {}

/// One session: its name, its file, and when it was created.
#[derive(Debug, Clone)]
pub struct Session {
    pub name: SessionName,
    pub path: PathBuf,
    /// Unix seconds; now for a new session, the file's once it is loaded.
    pub created: u64,
}

impl Session {
    /// The session `name` in `dir` (from `session_dir`), created now unless loaded.
    pub fn new(name: SessionName, dir: &Path) -> Session {
        let path = dir.join(format!("{name}.json"));
        Session {
            name,
            path,
            created: now(),
        }
    }

    /// The session's file, or `Ok(None)` when it does not exist. A file larger than
    /// `max + LOAD_SLACK` is refused before it is read (and read through a capped reader,
    /// in case it grows meanwhile); then it must be JSON of version 1 whose first message
    /// is a system message. On success `created` is taken from the file.
    pub fn load(&mut self, max: usize) -> Result<Option<SessionFile>, SessionError> {
        let limit = max.saturating_add(LOAD_SLACK) as u64;
        let file = match File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(SessionError::Io(e)),
        };
        let size = file.metadata().map_err(SessionError::Io)?.len();
        if size > limit {
            return Err(SessionError::TooLarge { size, max: limit });
        }
        let mut bytes = Vec::with_capacity(size as usize);
        file.take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(SessionError::Io)?;
        if bytes.len() as u64 > limit {
            return Err(SessionError::TooLarge {
                size: bytes.len() as u64,
                max: limit,
            });
        }
        let probe: Probe =
            serde_json::from_slice(&bytes).map_err(|e| SessionError::NotJson(e.to_string()))?;
        if probe.version != FORMAT_VERSION {
            return Err(SessionError::Version(probe.version));
        }
        let loaded: SessionFile =
            serde_json::from_slice(&bytes).map_err(|e| SessionError::NotJson(e.to_string()))?;
        drop(bytes);
        match loaded.messages.first() {
            None => return Err(SessionError::Empty),
            Some(Message::System { .. }) => {}
            Some(_) => return Err(SessionError::NoSystem),
        }
        self.created = loaded.created;
        Ok(Some(loaded))
    }

    /// Writes the header and `history` as one line of JSON, atomically (temporary file,
    /// sync, rename), creating the directory if it is missing.
    pub fn save(&self, model: &str, history: &History) -> io::Result<()> {
        let file = SessionFileRef {
            version: FORMAT_VERSION,
            model,
            created: self.created,
            updated: now(),
            messages: history.messages(),
        };
        let bytes = serde_json::to_vec(&file).map_err(io::Error::other)?;
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        write_atomic_path(&self.path, &bytes)
    }
}

/// The time now in Unix seconds; 0 if the clock is before 1970.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{FunctionCall, ToolCall};

    /// A fresh directory under the system temp dir, removed when dropped.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let dir =
                std::env::temp_dir().join(format!("rig-session-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn name(s: &str) -> SessionName {
        SessionName::parse(s).unwrap()
    }

    fn history() -> History {
        History::from_messages(vec![
            Message::System {
                content: "you are rig".into(),
            },
            Message::User {
                content: "list the files".into(),
            },
            Message::Assistant {
                content: None,
                tool_calls: vec![ToolCall {
                    id: "c1".into(),
                    kind: "function".into(),
                    function: FunctionCall {
                        name: "list_dir".into(),
                        arguments: r#"{"path":"."}"#.into(),
                    },
                }],
            },
            Message::Tool {
                tool_call_id: "c1".into(),
                content: "a.txt\nb \"quoted\" é".into(),
            },
            Message::Assistant {
                content: Some("two files".into()),
                tool_calls: vec![],
            },
        ])
    }

    #[test]
    fn valid_names() {
        let longest = "a".repeat(MAX_NAME);
        for s in ["a", "foo", "A-b_c.9", "x.", "a..b", longest.as_str()] {
            assert_eq!(SessionName::parse(s).unwrap().as_str(), s);
        }
    }

    #[test]
    fn invalid_names() {
        let too_long = "a".repeat(MAX_NAME + 1);
        for s in [
            "",
            ".x",
            ".",
            "..",
            "a/b",
            "../x",
            "a b",
            "a\\b",
            "sé",
            too_long.as_str(),
        ] {
            let e = SessionName::parse(s).unwrap_err();
            assert!(e.starts_with("invalid session name"), "{s:?}: {e}");
        }
    }

    #[test]
    fn session_dir_from_home() {
        let set = |v: &'static str| move |k: &str| (k == "HOME").then(|| v.to_owned());
        assert_eq!(
            session_dir(set("/home")).unwrap(),
            PathBuf::from("/home/.local/state/rig/sessions")
        );
        assert!(session_dir(set("")).is_err());
        assert!(session_dir(set("  ")).is_err());
        assert!(session_dir(|_: &str| None).is_err());
    }

    #[test]
    fn save_then_load_gives_the_same_messages_and_created() {
        let dir = TempDir::new("roundtrip");
        let sessions = dir.0.join("state/rig/sessions");
        let mut s = Session::new(name("s1"), &sessions);
        s.created = 1_765_400_000;
        let h = history();
        s.save("some/model", &h).unwrap();

        let text = fs::read_to_string(&s.path).unwrap();
        assert_eq!(text.lines().count(), 1, "one line of JSON");

        let mut again = Session::new(name("s1"), &sessions);
        let f = again.load(512 * 1024).unwrap().unwrap();
        assert_eq!(f.version, FORMAT_VERSION);
        assert_eq!(f.model, "some/model");
        assert_eq!(f.created, 1_765_400_000);
        assert!(f.updated >= f.created);
        assert_eq!(f.messages, h.messages());
        assert_eq!(again.created, 1_765_400_000);
        assert_eq!(History::from_messages(f.messages).bytes(), h.bytes());
    }

    #[test]
    fn save_creates_the_directory_and_leaves_no_temporary_file() {
        let dir = TempDir::new("nodir");
        let sessions = dir.0.join("a/b/sessions");
        let s = Session::new(name("s1"), &sessions);
        s.save("m", &history()).unwrap();
        s.save("m", &history()).unwrap(); // over an existing file, too
        let names: Vec<_> = fs::read_dir(&sessions)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, ["s1.json"]);
    }

    #[test]
    fn a_missing_file_is_none() {
        let dir = TempDir::new("missing");
        let mut s = Session::new(name("nope"), &dir.0);
        assert!(s.load(1024).unwrap().is_none());
    }

    #[test]
    fn a_file_over_the_limit_is_refused_before_it_is_read() {
        let dir = TempDir::new("large");
        let mut s = Session::new(name("big"), &dir.0);
        // Sparse and not JSON: were it read, the error would be NotJson.
        let max = 1000;
        let f = File::create(&s.path).unwrap();
        f.set_len((max + LOAD_SLACK + 1) as u64).unwrap();
        match s.load(max) {
            Err(SessionError::TooLarge { size, max: limit }) => {
                assert_eq!(size, (max + LOAD_SLACK + 1) as u64);
                assert_eq!(limit, (max + LOAD_SLACK) as u64);
            }
            other => panic!("expected TooLarge, got {other:?}"),
        }
        // At the limit it is read (and is then not JSON).
        f.set_len((max + LOAD_SLACK) as u64).unwrap();
        assert!(matches!(s.load(max), Err(SessionError::NotJson(_))));
    }

    #[test]
    fn bad_files_are_each_refused_with_their_own_error() {
        let dir = TempDir::new("bad");
        let mut s = Session::new(name("bad"), &dir.0);
        let mut load = |text: &str| {
            fs::write(&s.path, text).unwrap();
            let r = s.load(1024 * 1024);
            assert!(r.is_err(), "{text}");
            r.unwrap_err()
        };
        let header = r#""model":"m","created":1,"updated":2"#;
        let system = r#"{"role":"system","content":"s"}"#;
        let user = r#"{"role":"user","content":"u"}"#;

        assert!(matches!(load("not json"), SessionError::NotJson(_)));
        assert!(matches!(load(""), SessionError::NotJson(_)));
        assert!(matches!(
            load(&format!(r#"{{"version":1,{header}}}"#)),
            SessionError::NotJson(_)
        ));
        assert!(matches!(
            load(r#"{"version":2,"other":"shape"}"#),
            SessionError::Version(2)
        ));
        assert!(matches!(
            load(&format!(
                r#"{{"version":2,{header},"messages":[{system}]}}"#
            )),
            SessionError::Version(2)
        ));
        assert!(matches!(
            load(&format!(r#"{{"version":1,{header},"messages":[]}}"#)),
            SessionError::Empty
        ));
        assert!(matches!(
            load(&format!(
                r#"{{"version":1,{header},"messages":[{user},{system}]}}"#
            )),
            SessionError::NoSystem
        ));
        // The same with the system prompt first is fine.
        fs::write(
            &s.path,
            format!(r#"{{"version":1,{header},"messages":[{system},{user}]}}"#),
        )
        .unwrap();
        assert_eq!(s.load(1024).unwrap().unwrap().messages.len(), 2);
    }
}
