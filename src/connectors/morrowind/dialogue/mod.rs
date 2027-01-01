//! Single-snapshot IPC for the native dialogue window, independent of voice IPC.
mod approach;
mod language;
mod lines;
mod native_history;
mod settings;
mod theft;
mod transactions;
use settings::Settings;
mod locale;
pub use locale::{npc_name, ui_text};
mod draft;
mod field;
mod follow;
mod rewrite;
mod route;
mod social;
pub(crate) mod spoken;
mod witness;
mod world;
pub(crate) use world::witness_answer;

use crate::{
    ipc::publish,
    memory::Memory,
    providers::{Profile, Provider},
    replay::Result,
};
use std::{
    collections::{HashSet, VecDeque},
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
    instance: Option<String>,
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
    fn memory_key(&self) -> Option<String> {
        let actor = &self.state.as_ref()?.actor;
        let instance = self.instance.as_deref()?;
        Some(crate::connectors::morrowind::memory_key(
            actor,
            Some(instance),
        ))
    }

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
        let mut instance = None;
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
            if kind == "instance.v1" && instance.is_none() {
                let actor = &state.as_ref()?.actor;
                let id = decode(hex, 128)?;
                if actor.len() > 128
                    || actor.chars().any(char::is_control)
                    || id.trim().is_empty()
                    || id.chars().any(char::is_control)
                {
                    return None;
                }
                instance = Some(id);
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
            instance,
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
    let output = encode_response(id, index, text, control);
    publish(&dir.join("response.txt"), output.as_bytes())
}

fn encode_response(id: &str, index: Option<usize>, text: &str, control: &str) -> String {
    use std::fmt::Write;
    let mut output = format!("{}\n{}\n", id, index.map_or(-1, |i| i as i32));
    for byte in text.as_bytes() {
        write!(output, "{byte:02x}").unwrap();
    }
    output.push('\n');
    if !control.is_empty() {
        writeln!(output, "{control}").unwrap();
    }
    output
}

#[derive(Clone)]
struct Job {
    grade: i16,
    check: Option<approach::Check>,
    native: bool,
    field: bool,
    style: Option<[i16; 4]>,
    options: Option<Settings>,
    history: Vec<(String, String)>,
    trust: i16,
    request: Request,
    index: Option<usize>,
    deadline: Instant,
    english: bool,
}

impl Job {
    fn new(request: Request, english: bool) -> Self {
        let deadline = Instant::now() + request.kind.timeout();
        let index = if request.kind == Kind::Rewrite || social::intent(&request).is_some() {
            None
        } else {
            route::select(&request)
        };
        Self {
            grade: 0,
            check: None,
            native: false,
            field: false,
            style: None,
            options: None,
            history: Vec::new(),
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
    grade: i16,
}

struct Exchange {
    id: String,
    epoch: u64,
    actor: String,
    question: String,
    reply: String,
    published: Instant,
}

// Dropped after the sender, so the worker can finish before library unload.
struct Worker(Option<thread::JoinHandle<()>>);
impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(thread) = self.0.take() {
            let _ = thread.join();
        }
    }
}

struct Adapter {
    live: bool,
    library: bool,
    native_history: native_history::History,
    awaiting_receipt: VecDeque<Exchange>,
    world: world::World,
    seen: HashSet<String>,
    pending: Option<Pending>,
    english: bool,
    outgoing: mpsc::SyncSender<Arc<Job>>,
    incoming: mpsc::Receiver<(String, Answer, i16)>,
    _worker: Worker,
}

impl Adapter {
    #[cfg(test)]
    fn new(provider: Provider, english: bool, limit: Option<u64>) -> Self {
        Self::configured(provider, english, limit, std::path::PathBuf::new(), false)
    }
    fn configured(
        provider: Provider,
        english: bool,
        limit: Option<u64>,
        path: std::path::PathBuf,
        live: bool,
    ) -> Self {
        let (outgoing, jobs) = mpsc::sync_channel::<Arc<Job>>(0);
        let (results, incoming) = mpsc::channel();
        // Keep at most one HTTP call in flight and one current snapshot. A newer
        // request can be answered locally even if an old HTTP call has stalled.
        let worker = thread::spawn(move || {
            let mut budget = lines::Budget::new(limit);
            let mut selected: Option<(Settings, Provider)> = None;
            for job in jobs {
                let active = if let Some(options) = job.options.as_ref() {
                    if selected.as_ref().is_none_or(|(last, _)| last != options) {
                        selected = match options.provider(&path, live) {
                            Ok(p) => Some((options.clone(), p)),
                            Err(error) => {
                                crate::dll::report("profile", error.as_ref());
                                None
                            }
                        };
                    }
                    selected.as_ref().map(|(_, p)| p)
                } else {
                    Some(&provider)
                };
                let mut job = (*job).clone();
                job.grade = active.map_or(0, |p| approach::grade(&job, p, &mut budget));
                let local_check = job
                    .check
                    .is_some_and(|check| !matches!(check, approach::Check::Social(_)));
                let mut text = match active {
                    // For a native menu selection the engine supplies the actual INFO.
                    // Never pay for a speculative response before the service or script.
                    _ if job.native && job.index.is_some() && job.request.kind == Kind::Ask => {
                        Answer::local(&job)
                    }
                    Some(p) if local_check => {
                        lines::reaction(p, &job, &mut budget).unwrap_or_else(|| Answer::local(&job))
                    }
                    None => Answer::local(&job),
                    Some(p) if matches!(job.request.kind, Kind::Click | Kind::Preview) => {
                        if job.options.as_ref().is_some_and(|s| !s.ai_drafts) {
                            draft::local(&job)
                        } else {
                            draft::render(&job, p, &mut budget)
                        }
                    }
                    Some(p) => lines::render(p, &job, &mut budget),
                };
                if matches!(text.source, "live" | "player_live" | "connector")
                    && !language::accepts(job.english, &text.text)
                {
                    text = Answer::local(&job);
                }
                if results
                    .send((job.request.id.clone(), text, job.grade))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            live,
            library: false,
            world: world::World::default(),
            native_history: Default::default(),
            awaiting_receipt: VecDeque::new(),
            seen: HashSet::new(),
            pending: None,
            english,
            _worker: Worker(Some(worker)),
            outgoing,
            incoming,
        }
    }

    fn receipt(&mut self, id: &str, memory: &mut Memory) -> Result<()> {
        if let Some(index) = self.awaiting_receipt.iter().position(|p| p.id == id) {
            let p = self.awaiting_receipt.remove(index).unwrap();
            if p.epoch == memory.epoch() && p.published.elapsed() < Duration::from_secs(8) {
                memory.remember_turn(&p.actor, &p.question, &p.reply)?;
            }
        }
        Ok(())
    }

    fn clear_branch(&mut self, branch: Option<String>) {
        self.pending = None;
        self.awaiting_receipt.clear();
        self.native_history.clear();
        self.world = world::World::default();
        self.world.branch = branch;
    }

    fn reset(&mut self, dir: &Path, branch: &str) -> Result<()> {
        self.clear_branch(Some(branch.to_owned()));
        // Retire the entire old mailbox including unseen proposals. Keeping
        // seen IDs also fences late HTTP completions from a previous save.
        let old = snapshot(&dir.join("request.txt"))?;
        if let Some(id) = old.lines().next().filter(|s| valid_id(s)) {
            self.seen.insert(id.to_owned());
        }
        Ok(())
    }

    fn poll(&mut self, dir: &Path, memory: &mut Memory) -> Result<()> {
        self.poll_with(dir, memory, respond)
    }

    fn poll_with(
        &mut self,
        dir: &Path,
        memory: &mut Memory,
        send: impl FnOnce(&Path, &str, Option<usize>, &str) -> io::Result<()>,
    ) -> Result<()> {
        if !self.library {
            self.world.poll(dir, self.english, memory)?;
        }
        let body = snapshot(&dir.join("request.txt"))?;
        self.poll_snapshot(dir, memory, body, |d, i, n, t, _| send(d, i, n, t))
    }

    fn poll_snapshot(
        &mut self,
        dir: &Path,
        memory: &mut Memory,
        body: String,
        send: impl FnOnce(&Path, &str, Option<usize>, &str, &str) -> io::Result<()>,
    ) -> Result<()> {
        let input = dir.join("request.txt");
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
            let parsed = if self.library {
                self.native_history.begin(&body, memory)?
            } else {
                Request::parse(&body).map(|request| (request, None))
            };
            let Some((mut request, options)) = parsed else {
                send(dir, id, None, "", "")?;
                return Ok(());
            };
            // The question attached to an INFO is context, not a second submission.
            let rewriting = request.kind == Kind::Rewrite;
            let check = if rewriting {
                None
            } else {
                approach::classify(&request, self.library, options.as_ref())
            };
            if self.library {
                if let Some(prefs) = options.as_ref()
                    && let Some(data) = social::Snapshot::from_menu(prefs)
                {
                    request.state = Some(data);
                }
                if rewriting {
                    if !self.live
                        || !options.as_ref().is_some_and(Settings::allows_rewrite)
                        || !request.actions.is_empty()
                    {
                        send(dir, id, None, "", "")?;
                        return Ok(());
                    }
                } else if !matches!(request.kind, Kind::Preview | Kind::Click | Kind::Ask) {
                    return Ok(());
                }
            } else if !rewriting
                && !matches!(
                    check,
                    Some(
                        approach::Check::Follow
                            | approach::Check::Physical(_)
                            | approach::Check::Taunt
                            | approach::Check::Admire
                    )
                )
            {
                if follow::handle(dir, &request, self.english)? {
                    return Ok(());
                }
                if self
                    .world
                    .receive(&mut request, dir, self.english, memory)?
                {
                    return Ok(());
                }
            }
            let trust = self.world.observe(&request, memory)?;
            let game_english = options.as_ref().map_or(self.english, |s| s.english);
            let english = if self.library && matches!(request.kind, Kind::Ask | Kind::Rewrite) {
                language::choose(
                    game_english,
                    &request.query,
                    request
                        .actions
                        .iter()
                        .map(|a| a.label.as_str())
                        .chain(std::iter::once(request.npc.as_str())),
                )
            } else {
                game_english
            };
            let mut job = Job::new(request, english);
            job.native = self.library;
            job.field = self.library && options.as_ref().is_some_and(|o| o.field);
            job.check = check;
            if job.check.is_some() {
                job.index = None;
            }
            if let Some(prefs) = &options {
                job.style = prefs.style;
                if prefs.balmora && matches!(job.request.kind, Kind::Preview | Kind::Click) {
                    job.request.destination = Some("Balmora".into());
                }
            }
            if self.library
                && !options.as_ref().is_some_and(|p| p.facts.is_some())
                && job.index.is_none()
                && job.request.kind == Kind::Ask
                && !job.request.query.contains(['?', '？', '[', ']'])
                && !route::quoted(&job.request.query)
                && locale::terms("world_intent.insult")
                    .any(|phrase| phrase == locale::normalize(&job.request.query))
            {
                // Offer the vanilla menu. Only the player may press Taunt.
                let mut row = job
                    .request
                    .actions
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.kind == "persuasion");
                if let Some((i, _)) = row.next()
                    && row.next().is_none()
                {
                    job.index = Some(i);
                    job.check = None;
                }
            }
            job.options = options;
            job.trust = trust;
            if matches!(job.request.kind, Kind::Ask | Kind::Rewrite) && job.index.is_none() {
                if self.library {
                    job.history = self.native_history.recent(memory)?;
                    eprintln!(
                        "context turns={} gear={} location={}",
                        job.history.len(),
                        job.options.as_ref().is_some_and(|s| s.outfit.is_some()),
                        !job.request.context.is_empty()
                    );
                } else if let Some(actor) = job.request.memory_key() {
                    job.history = memory.recent_turns(&actor)?;
                }
            }
            let answer = witness::answer(&job).or_else(|| {
                field::service(&job).map(|(_, text)| Answer {
                    text: text.to_owned(),
                    source: "offer",
                })
            });
            self.pending = Some(Pending {
                snapshot: body.clone(),
                job: Arc::new(job),
                sent: false,
                answer,
                grade: 0,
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
        // Preserve the completed result across failed reads and atomic renames.
        if current.answer.is_none() {
            for (answered, text, grade) in self.incoming.try_iter() {
                if answered == id {
                    current.answer = Some(text);
                    current.grade = grade;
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
        }
        if let Some(answer) = &current.answer {
            // A response always carries the source ID. The engine must check it
            // against its current NPC and option snapshot before dispatch.
            if body == snapshot(&input)? {
                let grade = current.grade;
                let mut text = answer.text.clone();
                let mut event = if let Some((kind, _)) = field::service(job) {
                    format!("result.v1 offer {kind}")
                } else {
                    String::new()
                };
                if let Some(check) = job.check {
                    // Keep the patched engine's offline replay deterministic.
                    // Live neutral grades use the same roll as every other grade.
                    let roll = if job.native || self.live {
                        super::quality::roll(approach::actor(job), check.key())
                    } else {
                        1
                    };
                    if job.native {
                        if let Some((line, message)) = approach::result(job, grade) {
                            if answer.source != "reaction" || message.is_empty() {
                                text = line;
                            }
                            event = message;
                        }
                    } else {
                        let delivered = match check {
                            approach::Check::Follow => {
                                follow::handle_graded(dir, &job.request, job.english, grade, roll)?
                            }
                            approach::Check::Physical(_) => self.world.receive_graded(
                                &mut job.request.clone(),
                                dir,
                                job.english,
                                memory,
                                grade,
                                roll,
                            )?,
                            approach::Check::Taunt | approach::Check::Admire => {
                                let chance = job
                                    .request
                                    .state
                                    .as_ref()
                                    .map(|s| {
                                        50 + (s.player.speech.clamp(0, 100)
                                            - s.resistance.clamp(0, 100))
                                            / 2
                                    })
                                    .unwrap_or(0);
                                let passed = super::quality::resolve(chance, grade, roll).success;
                                let key = match (check == approach::Check::Admire, passed) {
                                    (true, true) => "check.admire_ok",
                                    (true, false) => "check.admire_fail",
                                    (false, true) => "check.taunt_ok",
                                    (false, false) => "check.taunt_fail",
                                };
                                let control = if passed && job.request.state.is_some() {
                                    if check == approach::Check::Admire {
                                        "admire.v1"
                                    } else {
                                        "insult.v1"
                                    }
                                } else {
                                    ""
                                };
                                respond_control(
                                    dir,
                                    id,
                                    None,
                                    locale::text(job.english, key),
                                    control,
                                )?;
                                true
                            }
                            _ => false,
                        };
                        if delivered {
                            self.pending = None;
                            return Ok(());
                        }
                    }
                }
                send(dir, id, job.index, &text, &event)?;
                if !job.field
                    && (job.request.kind == Kind::Ask
                        || (self.library
                            && job.request.kind == Kind::Rewrite
                            && answer.source == "live"
                            && !job.request.query.trim().is_empty()))
                    && job.index.is_none()
                    && !text.is_empty()
                {
                    if self.library {
                        self.native_history.published(&job.request, &text);
                    } else if let Some(actor) = job.request.memory_key() {
                        if self.awaiting_receipt.len() == 32 {
                            self.awaiting_receipt.pop_front();
                        }
                        self.awaiting_receipt.push_back(Exchange {
                            id: id.to_owned(),
                            epoch: memory.epoch(),
                            actor,
                            question: job.request.query.clone(),
                            reply: text.clone(),
                            published: Instant::now(),
                        });
                    }
                }
                {
                    use std::io::Write;
                    if let Some(check) = job.check {
                        let _ = writeln!(
                            io::stdout().lock(),
                            "check action={} grade={} roll={} event={}",
                            check.key(),
                            grade,
                            super::quality::roll(approach::actor(job), check.key()),
                            !event.is_empty()
                        );
                    }
                    let _ = writeln!(
                        io::stdout().lock(),
                        "dialogue kind={} source={} lang={} options={}",
                        job.request.kind.label(),
                        answer.source,
                        if job.english { "en" } else { "ru" },
                        job.options.is_some()
                    );
                }
            }
            self.pending = None;
        }
        Ok(())
    }
}

fn backoff(error: &(dyn std::error::Error + 'static), failures: u32) -> Option<Duration> {
    let io = error.downcast_ref::<io::Error>()?;
    let temporary = matches!(
        io.kind(),
        io::ErrorKind::PermissionDenied
            | io::ErrorKind::WouldBlock
            | io::ErrorKind::Interrupted
            | io::ErrorKind::TimedOut
            | io::ErrorKind::ResourceBusy
    ) || (cfg!(windows) && matches!(io.raw_os_error(), Some(32 | 33)));
    (temporary && failures < 12).then(|| INTERVAL * (1 << failures.min(3)))
}

pub(crate) fn serve_library(
    dir: &Path,
    profile: &str,
    live: bool,
    running: extern "C" fn() -> i32,
    ready: impl FnOnce(),
) -> Result<()> {
    let mut connection = Connection::open(dir, profile, live, false, None, None)?;
    connection.adapter.library = true;
    let mut memory = Memory::open(":memory:")?;
    let mut stamp = snapshot(&dir.join("reset.txt"))?;
    let mut transport = transactions::Transport::prepare(dir)?;
    ready();
    let mut failures = 0;
    while running() == 1 {
        match transport.poll(&mut connection, &mut memory, &mut stamp) {
            Ok(()) => {
                failures = 0;
                thread::sleep(INTERVAL);
            }
            Err(error) => {
                let Some(delay) = backoff(error.as_ref(), failures) else {
                    return Err(error);
                };
                if failures == 0 {
                    crate::dll::report("retry", error.as_ref());
                }
                failures += 1;
                thread::sleep(delay);
            }
        }
    }
    Ok(())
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
    let mut memory = Memory::open(":memory:")?;
    let mut stamp = snapshot(&connection.dir.join("reset.txt"))?;
    while !stopping.load(Ordering::Relaxed) {
        connection.standalone(&mut memory, &mut stamp)?;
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
        let path = Path::new(profile).to_path_buf();
        let profile = Profile::parse(&fs::read_to_string(&path)?)?;
        let mut adapter =
            Adapter::configured(Provider::new(profile, live)?, english, limit, path, live);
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
    // Without h1 there is no trustworthy save checkpoint. Forget the prior
    // world entirely instead of reusing its witnesses after a load.
    fn standalone(&mut self, memory: &mut Memory, stamp: &mut String) -> Result<()> {
        let marker = snapshot(&self.dir.join("reset.txt"))?;
        if marker != *stamp {
            *stamp = marker;
            self.adapter.clear_branch(None);
            memory.load_checkpoint(None)?;
        }
        if !self.adapter.awaiting_receipt.is_empty() {
            let shown = snapshot(&self.dir.join("displayed.txt"))?;
            self.receipt(shown.trim(), memory)?;
        }
        self.poll(memory)
    }
    pub(crate) fn poll(&mut self, memory: &mut Memory) -> Result<()> {
        self.adapter.poll(&self.dir, memory)
    }
    pub(crate) fn reset(&mut self, branch: &str) -> Result<()> {
        self.adapter.reset(&self.dir, branch)
    }
    pub(crate) fn receipt(&mut self, id: &str, memory: &mut Memory) -> Result<()> {
        self.adapter.receipt(id, memory)
    }
}
#[cfg(test)]
mod tests;

#[cfg(test)]
mod world_tests;

#[cfg(test)]
mod skeptic_tests;
