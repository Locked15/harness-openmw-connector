//! Single-snapshot IPC for the native dialogue window, independent of voice IPC.
mod lines;
mod locale;
pub use locale::{npc_name, ui_text};
mod draft;
mod follow;
mod route;
mod social;
pub(crate) mod spoken;
mod world;

use crate::{
    ipc::publish,
    providers::{Profile, Provider},
    replay::Result,
};
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::{self, Read},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

/// Voice HUD, mock replies and diagnostics use the same embedded catalogs as the window.
pub fn voice_text(english: bool, key: &str) -> &'static str {
    locale::text(english, key)
}

pub(crate) fn exact_command(key: &str, phrase: &str) -> bool {
    locale::terms(key).any(|command| command == phrase)
}

/// Commands use direct forms of address only. A case-inflected reference
/// to someone in conversation does not grant authority over that actor.
pub(crate) fn matches_name(id: &str, label: &str, matches: impl Fn(&str) -> bool) -> bool {
    if matches(label) {
        return true;
    }
    let id = id.to_lowercase().replace(' ', "_");
    let key = format!("name.{id}");
    [true, false].into_iter().any(|english| {
        let name = locale::text(english, &key);
        !name.is_empty() && matches(name)
    }) || locale::terms(&format!("address.{id}")).any(matches)
}

pub(crate) fn mentions_npc(id: &str, label: &str, input: &str) -> bool {
    let words = format!(" {} ", locale::normalize(input));
    matches_name(id, label, |name| {
        let normalized = locale::normalize(name);
        !normalized.is_empty() && words.contains(&format!(" {normalized} "))
    })
}

pub(crate) fn mentions_merchant(input: &str) -> bool {
    locale::mentions(&locale::normalize(input), "mock.merchant")
}

const MAX_SNAPSHOT: u64 = 1024 * 1024;
const INTERVAL: Duration = Duration::from_millis(20);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Look,
    Ask,
    Preview,
    Click,
    Rewrite,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Look => "look",
            Kind::Preview => "preview",
            Kind::Click => "click",
            Kind::Ask => "ask",
            Kind::Rewrite => "rewrite",
        }
    }

    fn timeout(self) -> Duration {
        Duration::from_millis(match self {
            Kind::Look | Kind::Preview => 1200,
            Kind::Click => 2500,
            Kind::Ask | Kind::Rewrite => 5000,
        })
    }
}

#[derive(Clone)]
struct Action {
    kind: String,
    label: String,
}

#[derive(Clone)]
struct Request {
    id: String,
    kind: Kind,
    npc: String,
    query: String,
    original: String,
    context: String,
    actions: Vec<Action>,
    state: Option<social::Snapshot>,
    flags: Option<[bool; 6]>,
    profession: Option<String>,
    destination: Option<String>,
    scene: Option<super::environment::Snapshot>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id.bytes().any(|b| b.is_ascii_digit())
        && id.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

pub(crate) fn decode(hex: &str, limit: usize) -> Option<String> {
    if !hex.len().is_multiple_of(2)
        || hex.len() > 2 * limit
        || !hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let data: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect::<Option<_>>()?;
    let text = String::from_utf8(data).ok()?;
    (!text.contains('\0')).then_some(text)
}

impl Request {
    fn parse(source: &str) -> Option<Self> {
        let mut lines = source.lines();
        let id = lines.next()?.to_owned();
        if !valid_id(&id) {
            return None;
        }
        let kind = match lines.next()? {
            "look" => Kind::Look,
            "ask" => Kind::Ask,
            "preview" => Kind::Preview,
            "click" => Kind::Click,
            "rewrite" => Kind::Rewrite,
            _ => return None,
        };
        let npc = decode(lines.next()?, 512)?;
        let query = decode(lines.next()?, 4096)?;
        let original = decode(lines.next()?, 32768)?;
        let context = decode(lines.next()?, 65536)?;
        if npc.trim().is_empty()
            || (kind != Kind::Rewrite && query.trim().is_empty())
            || (kind == Kind::Rewrite) == original.trim().is_empty()
        {
            return None;
        }
        let mut actions = Vec::new();
        let mut state = None;
        let mut scene = None;
        let mut flags = None;
        let mut profession = None;
        let mut destination = None;
        // Reject the whole snapshot on a bad row. Filtering would shift action indices.
        for line in lines {
            let (kind, hex) = line.split_once(' ')?;
            if kind == "destination.v1" && destination.is_none() {
                destination = Some(decode(hex, 512)?);
                continue;
            }
            if kind == "scene.v1" && scene.is_none() {
                let current = super::environment::Snapshot::parse(line).ok()?;
                if current.id != id {
                    return None;
                }
                scene = Some(current);
                continue;
            }
            if kind == "class.v1" && profession.is_none() && scene.is_some() {
                profession = Some(decode(hex, 512)?);
                continue;
            }
            if kind == "willing.v1" && flags.is_none() && scene.is_some() {
                flags = Some(follow::parse(hex)?);
                continue;
            }
            if kind == "social.v1" && state.is_none() {
                state = Some(social::Snapshot::parse(hex)?);
                continue;
            }
            if kind == "equipped.v1" {
                state.as_mut()?.equip(hex)?;
                continue;
            }
            if actions.len() >= 512
                || !matches!(
                    kind,
                    "topic"
                        | "travel"
                        | "barter"
                        | "persuasion"
                        | "training"
                        | "spells"
                        | "enchanting"
                        | "repair"
                        | "spellmaking"
                        | "companion"
                        | "choice"
                )
            {
                return None;
            }
            let label = decode(hex, 2048)?;
            if label.trim().is_empty() {
                return None;
            }
            actions.push(Action {
                kind: kind.to_owned(),
                label,
            });
        }
        if let Some(snapshot) = &scene
            && (kind != Kind::Ask || state.as_ref()?.actor != snapshot.target.record_id)
        {
            return None;
        }
        Some(Self {
            id,
            kind,
            npc,
            query,
            original,
            context,
            actions,
            state,
            flags,
            profession,
            destination,
            scene,
        })
    }
}

fn snapshot(path: &Path) -> io::Result<String> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(e),
    };
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("invalid dialogue IPC file"));
    }
    let mut body = String::new();
    file.take(MAX_SNAPSHOT + 1).read_to_string(&mut body)?;
    if body.len() as u64 > MAX_SNAPSHOT {
        body.clear();
    }
    Ok(body)
}

fn respond(dir: &Path, id: &str, index: Option<usize>, text: &str) -> io::Result<()> {
    respond_control(dir, id, index, text, "")
}

fn respond_control(
    dir: &Path,
    id: &str,
    index: Option<usize>,
    text: &str,
    control: &str,
) -> io::Result<()> {
    use std::fmt::Write;
    let mut output = format!("{}\n{}\n", id, index.map_or(-1, |i| i as i32));
    for byte in text.as_bytes() {
        write!(output, "{byte:02x}").unwrap();
    }
    output.push('\n');
    if !control.is_empty() {
        writeln!(output, "{control}").unwrap();
    }
    publish(&dir.join("response.txt"), output.as_bytes())
}

struct Job {
    trust: i16,
    request: Request,
    index: Option<usize>,
    deadline: Instant,
    english: bool,
}

impl Job {
    fn new(request: Request, english: bool) -> Self {
        let deadline = Instant::now() + request.kind.timeout();
        let index = if social::intent(&request).is_some() {
            None
        } else {
            route::select(&request)
        };
        Self {
            trust: 0,
            request,
            index,
            deadline,
            english,
        }
    }
}

struct Answer {
    text: String,
    source: &'static str,
}

impl Answer {
    fn local(job: &Job) -> Self {
        if matches!(job.request.kind, Kind::Click | Kind::Preview) {
            return draft::local(job);
        }
        Self {
            text: lines::fallback(job),
            source: if job.request.kind == Kind::Rewrite {
                "original"
            } else {
                "fallback"
            },
        }
    }
}

struct Pending {
    snapshot: String,
    job: Arc<Job>,
    sent: bool,
    answer: Option<Answer>,
}

struct Adapter {
    world: world::World,
    seen: HashSet<String>,
    pending: Option<Pending>,
    english: bool,
    outgoing: mpsc::SyncSender<Arc<Job>>,
    incoming: mpsc::Receiver<(String, Answer)>,
}

impl Adapter {
    fn new(provider: Provider, english: bool, limit: Option<u64>) -> Self {
        let (outgoing, jobs) = mpsc::sync_channel::<Arc<Job>>(0);
        let (results, incoming) = mpsc::channel();
        // Keep at most one HTTP call in flight and one current snapshot. A newer
        // request can be answered locally even if an old HTTP call has stalled.
        thread::spawn(move || {
            let mut budget = lines::Budget::new(limit);
            for job in jobs {
                let text = if matches!(job.request.kind, Kind::Click | Kind::Preview) {
                    draft::render(&job, &provider, &mut budget)
                } else {
                    lines::render(&provider, &job, &mut budget)
                };
                if results.send((job.request.id.clone(), text)).is_err() {
                    break;
                }
            }
        });
        Self {
            world: world::World::default(),
            seen: HashSet::new(),
            pending: None,
            english,
            outgoing,
            incoming,
        }
    }

    fn poll(&mut self, dir: &Path) -> Result<()> {
        self.world.poll(dir, self.english)?;
        let input = dir.join("request.txt");
        let body = snapshot(&input)?;
        let Some(id) = body.lines().next().filter(|s| valid_id(s)) else {
            self.pending = None;
            return Ok(());
        };
        if !self.seen.contains(id) {
            if self.seen.len() >= 65536 {
                return Err("dialogue session limit reached".into());
            }
            self.seen.insert(id.to_string());
            self.pending = None;
            let Some(mut request) = Request::parse(&body) else {
                respond(dir, id, None, "")?;
                return Ok(());
            };
            if follow::handle(dir, &request, self.english)? {
                return Ok(());
            }
            if self.world.receive(&mut request, dir, self.english)? {
                return Ok(());
            }
            let trust = self.world.observe(&request)?;
            let mut job = Job::new(request, self.english);
            job.trust = trust;
            self.pending = Some(Pending {
                snapshot: body.clone(),
                job: Arc::new(job),
                sent: false,
                answer: None,
            });
        }
        let Some(current) = &mut self.pending else {
            return Ok(());
        };
        let job = &current.job;
        if id != job.request.id || current.snapshot != body {
            self.pending = None;
            return Ok(());
        }
        for (answered, text) in self.incoming.try_iter() {
            if answered == id {
                current.answer = Some(text);
            }
        }
        if Instant::now() >= job.deadline {
            current.answer = Some(Answer::local(job));
        } else if !current.sent {
            match self.outgoing.try_send(Arc::clone(job)) {
                Ok(()) => current.sent = true,
                Err(mpsc::TrySendError::Full(_)) => {}
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    current.answer = Some(Answer::local(job))
                }
            }
        }
        if let Some(answer) = &current.answer {
            // A response always carries the source ID. The engine must check it
            // against its current NPC and option snapshot before dispatch.
            if body == snapshot(&input)? {
                respond(dir, id, job.index, &answer.text)?;
                println!(
                    "dialogue kind={} source={}",
                    job.request.kind.label(),
                    answer.source
                );
            }
            self.pending = None;
        }
        Ok(())
    }
}

pub fn run(args: &[String]) -> Result<()> {
    let [dir, profile, flags @ ..] = args else {
        return Err(
            "dialogue <dir> <profile.toml> [--live] [--en] [--ui=en|ru] [--limit=N]".into(),
        );
    };
    let mut live = false;
    let mut english = false;
    let mut ui = None;
    let mut limit = None;
    for flag in flags {
        match flag.as_str() {
            "--live" if !live => live = true,
            "--en" if !english => english = true,
            "--ui=en" if ui.is_none() => ui = Some(true),
            "--ui=ru" if ui.is_none() => ui = Some(false),
            value if value.starts_with("--limit=") && limit.is_none() => {
                limit = Some(
                    value[8..]
                        .parse::<u64>()
                        .map_err(|_| "invalid dialogue limit")?,
                )
            }
            _ => return Err("invalid dialogue option".into()),
        }
    }
    let mut connection = Connection::open(Path::new(dir), profile, live, english, ui, limit)?;
    let stopping = Arc::new(AtomicBool::new(false));
    let stop = stopping.clone();
    ctrlc::set_handler(move || stop.store(true, Ordering::Relaxed))?;
    println!("Dialogue ready. Ctrl+C to stop.");
    while !stopping.load(Ordering::Relaxed) {
        connection.poll()?;
        thread::sleep(INTERVAL);
    }
    Ok(())
}

/// Share the same nonblocking menu adapter with an in-world client.
pub(crate) struct Connection {
    dir: std::path::PathBuf,
    adapter: Adapter,
    _lock: fs::File,
}
impl Connection {
    pub(crate) fn open(
        dir: &Path,
        profile: &str,
        live: bool,
        english: bool,
        ui: Option<bool>,
        limit: Option<u64>,
    ) -> Result<Self> {
        if !fs::symlink_metadata(dir)?.is_dir() {
            return Err("expected prepared dialogue directory".into());
        }
        let lock = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(dir.join(".harness-dialogue.lock"))?;
        lock.try_lock()?;
        let initial = snapshot(&dir.join("request.txt"))?;
        let profile = Profile::parse(&fs::read_to_string(profile)?)?;
        let mut adapter = Adapter::new(Provider::new(profile, live)?, english, limit);
        if let Some(old) = initial.lines().next().filter(|s| valid_id(s)) {
            adapter.seen.insert(old.to_owned());
        }
        let mut strings = String::new();
        for key in [
            "ui.points",
            "ui.send",
            "ui.ai",
            "ui.base",
            "ui.offline",
            "ui.question",
            "ui.prompt",
            "ui.negotiate",
            "ui.appearance",
            "ui.confirm",
            "ui.expired",
            "ui.cancel",
            "world_test.insult",
            "world_test.take",
            "world_test.throw",
            "world_test.strike",
        ] {
            let label = locale::text(ui.unwrap_or(english), key);
            if label.is_empty() || label.chars().any(char::is_control) {
                return Err("invalid UI label".into());
            }
            strings.push_str(label);
            strings.push('\n');
        }
        publish(&dir.join("ui.txt"), strings.as_bytes())?;

        Ok(Self {
            dir: dir.to_owned(),
            adapter,
            _lock: lock,
        })
    }
    pub(crate) fn poll(&mut self) -> Result<()> {
        self.adapter.poll(&self.dir)
    }
}
#[cfg(test)]
mod tests;

#[cfg(test)]
mod world_tests;

#[cfg(test)]
mod skeptic_tests;
