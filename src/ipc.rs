//! Zdo file protocol. Receipt of a transport ACK does not imply game success.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::VecDeque,
    fs::File,
    io::{self, Read, Seek, Write},
    path::Path,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Message {
    pub id: u64,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(
        rename = "responseTo",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub response_to: Option<u64>,
    #[serde(default)]
    pub data: Value,
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Message(Message),
    Ack(u64),
    DialogueAck(String),
    Reset,
}

#[derive(Default)]
pub struct Lines {
    pending: Vec<u8>,
    overflow: bool,
    pub malformed: u64,
}

impl Lines {
    pub fn feed(&mut self, bytes: &[u8], mut emit: impl FnMut(Event)) {
        for &byte in bytes {
            if byte != b'\n' {
                if self.pending.len() < 65536 {
                    self.pending.push(byte);
                } else {
                    self.overflow = true;
                }
                continue;
            }
            if self.overflow {
                self.malformed += 1;
            } else if let Ok(line) = std::str::from_utf8(&self.pending) {
                if let Some((_, body)) = line.split_once("[ZDORPG_MSG]") {
                    match serde_json::from_str(body) {
                        Ok(msg) => emit(Event::Message(msg)),
                        Err(_) => self.malformed += 1,
                    }
                } else if let Some((_, body)) = line.split_once("[HARNESS_DIALOGUE_ACK] ") {
                    let id = body.trim();
                    if !id.is_empty()
                        && id.len() <= 96
                        && id.bytes().any(|b| b.is_ascii_digit())
                        && id.bytes().all(|b| b.is_ascii_digit() || b == b'-')
                    {
                        emit(Event::DialogueAck(id.to_owned()));
                    } else {
                        self.malformed += 1;
                    }
                } else if let Some((_, body)) = line.split_once("[ZDORPG_ACK]") {
                    match body.trim().parse() {
                        Ok(n) => emit(Event::Ack(n)),
                        Err(_) => self.malformed += 1,
                    }
                }
            } else {
                self.malformed += 1;
            }
            self.overflow = false;
            self.pending.clear();
        }
    }
}

#[cfg(unix)]
fn identity(meta: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}
#[cfg(not(unix))]
fn identity(meta: &std::fs::Metadata) -> (u64, u64) {
    let time = meta
        .created()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .unwrap_or_default();
    (time.as_secs(), time.subsec_nanos() as u64)
}

#[derive(Default)]
pub struct Tail {
    file_id: Option<(u64, u64)>,
    offset: u64,
    lines: Lines,
}

impl Tail {
    pub fn attach(path: &Path) -> io::Result<Self> {
        let meta = File::open(path)?.metadata()?;
        Ok(Self {
            file_id: Some(identity(&meta)),
            offset: meta.len(),
            ..Self::default()
        })
    }
    /// Read one bounded chunk. A caller about to act on a different channel
    /// must first catch up with any save/load messages in this log.
    pub fn poll(&mut self, path: &Path, mut emit: impl FnMut(Event)) -> io::Result<bool> {
        let mut file = File::open(path)?;
        let meta = file.metadata()?;
        let id = identity(&meta);
        if self.file_id.is_some_and(|old| old != id) || meta.len() < self.offset {
            self.lines = Lines::default();
            self.offset = 0;
            emit(Event::Reset);
        }
        self.file_id = Some(id);
        file.seek(io::SeekFrom::Start(self.offset))?;
        let mut buf = [0u8; 16384];
        let n = file.read(&mut buf)?;
        self.offset += n as u64;
        self.lines.feed(&buf[..n], emit);
        Ok(self.offset >= file.metadata()?.len())
    }
}

pub fn publish(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    tmp.write_all(bytes)?;
    tmp.flush()?;
    tmp.persist(path)?;
    Ok(())
}

pub struct Channel {
    session: String,
    ready: bool,
    last_in: u64,
    last_out: u64,
    pub queue: VecDeque<Message>,
}

impl Channel {
    pub fn new(session: &str) -> Self {
        assert!(
            !session.is_empty()
                && session
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        );
        Self {
            session: session.into(),
            ready: false,
            last_in: 0,
            last_out: 0,
            queue: VecDeque::new(),
        }
    }
    pub fn session_id(&self) -> &str {
        &self.session
    }

    pub fn receive(&mut self, event: Event) -> Option<Message> {
        match event {
            Event::Reset => {
                self.ready = false;
                self.queue.clear();
                None
            }
            Event::DialogueAck(_) => None,
            Event::Ack(n) => {
                if self.ready && n <= self.last_out {
                    self.queue.retain(|m| m.id > n);
                }
                None
            }
            Event::Message(m) => {
                if m.kind == "StartSessionAck" {
                    if m.data["sessionId"] != self.session || self.ready || m.id != 1 {
                        return None;
                    }
                    self.ready = true;
                } else if !self.ready {
                    return None;
                } else if m.kind == "GameSaveLoad" {
                    self.ready = false;
                    self.queue.clear();
                } else if m.id <= self.last_in {
                    return None;
                }
                self.last_in = m.id;
                Some(m)
            }
        }
    }
    pub fn send(&mut self, kind: &str, data: Value) -> io::Result<u64> {
        if !self.ready || self.queue.len() >= 32 {
            return Err(io::Error::other("channel unavailable"));
        }
        self.last_out += 1;
        self.queue.push_back(Message {
            id: self.last_out,
            kind: kind.into(),
            response_to: None,
            data,
        });
        Ok(self.last_out)
    }
    pub fn write(&self, path: &Path) -> io::Result<()> {
        let mut buf = format!("session:{}\n", self.session).into_bytes();
        for m in &self.queue {
            serde_json::to_writer(&mut buf, m)?;
            buf.push(b'\n');
        }
        publish(path, &buf)
    }
}

#[test]
fn display_receipts_remain_in_engine_order_and_never_acknowledge_commands() {
    let mut decoder = Lines::default();
    let mut output = Vec::new();
    decoder.feed(b"[12:00:00 I] [HARNESS_DIALOGUE_ACK] 42-", |e| {
        output.push(e)
    });
    decoder.feed(b"7\r\n[ZDORPG_MSG]{\"type\":\"HarnessSave\",\"id\":30}\n[HARNESS_DIALOGUE_ACK] x\n[ZDORPG_ACK] 19\n",|e|output.push(e));
    assert_eq!(output.len(), 3);
    assert_eq!(output[0], Event::DialogueAck("42-7".to_owned()));
    assert!(matches!(&output[1],Event::Message(m) if m.kind=="HarnessSave"));
    assert_eq!(output[2], Event::Ack(19));
    assert_eq!(decoder.malformed, 1);
}

#[test]
fn log_backlog_is_visible_until_the_load_has_been_consumed() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("openmw.log");
    std::fs::write(&file, "")?;
    let mut tail = Tail::attach(&file)?;
    let mut events = Vec::new();
    let mut body = "unrelated log line\n".repeat(900);
    body.push_str("[ZDORPG_MSG]{\"type\":\"GameSaveLoad\",\"id\":12}\n");
    std::fs::write(&file, body)?;
    assert!(!tail.poll(&file, |e| events.push(e))?);
    assert!(events.is_empty());
    assert!(tail.poll(&file, |e| events.push(e))?);
    assert!(matches!(&events[..],[Event::Message(m)] if m.kind=="GameSaveLoad"));
    Ok(())
}
