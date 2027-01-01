//! Interactive client. Only the event loop owns the game channel and the microphone.
mod actions;
mod target;
mod worker;
mod world;

use crate::{
    audio::Capture,
    director::{Intent, Slots},
    ipc::{Channel, Event, Message, Tail, publish},
    memory::Memory,
    providers::{Profile, Provider},
    replay::{Result, new_session},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, IsTerminal, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use target::{Choice, choose, snapshot};
use worker::{Candidate, Job, Output, Worker};

const IPC: &str = "zdorpgai_to_mod.txt";
const RPC_LIMIT: Duration = Duration::from_secs(5);

// A diagnostic stream can prefix the normal text input with exactly one
// bounded block of PCM. No file names or samples ever come from the game.
fn probe_size(flags: &[String]) -> Result<Option<usize>> {
    let mut sizes = flags.iter().filter_map(|s| s.strip_prefix("--pcm-once="));
    let Some(value) = sizes.next() else {
        return Ok(None);
    };
    if sizes.next().is_some()
        || flags
            .iter()
            .any(|s| matches!(s.as_str(), "--mic" | "--mic-once" | "--allow-follow"))
    {
        return Err("PCM probe cannot be repeated or combined with microphone or movement".into());
    }
    let size = value.parse::<usize>()?;
    if !(1..=30 * 16000).contains(&size) {
        return Err("invalid PCM probe sample count".into());
    }
    Ok(Some(size))
}

fn read_probe(input: &mut impl Read, samples: usize) -> std::io::Result<Vec<i16>> {
    let mut raw = vec![0; samples * 2];
    input.read_exact(&mut raw)?;
    Ok(raw
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(i16::from_le_bytes)
        .collect())
}

struct Hold {
    device: Option<Capture>,
    aim: Option<String>,
    instance: Option<String>,
    since: Instant,
    pulse: Instant,
}
impl Hold {
    fn expired(&self) -> bool {
        (self.device.is_some() && !crate::audio::game_active())
            || self.pulse.elapsed() >= Duration::from_millis(1200)
            || self.since.elapsed() >= Duration::from_secs(30)
    }
}

struct Turn {
    id: u64,
    start: Instant,
    aim: Option<String>,
    aimed_instance: Option<String>,
    candidates: Vec<Candidate>,
    instances: std::collections::HashMap<String, String>,
    pcm: Option<Vec<i16>>,
    question: String,
    npc: String,
    answer: String,
    clip: Option<(Vec<u8>, f64)>,
    // t1, t2, t4, t5, t6 are cumulative times since release.
    stages: [u128; 5],
}
impl Turn {
    fn instance(&self) -> Option<&str> {
        self.instances.get(&self.npc).map(String::as_str)
    }

    fn key(&self, id: &str) -> String {
        crate::connectors::morrowind::memory_key(id, self.instances.get(id).map(String::as_str))
    }

    fn still_present(&self, view: &target::Snapshot) -> bool {
        view.instances.get(&self.npc) == self.instances.get(&self.npc)
            && view.people.iter().any(|a| a.0 == self.npc)
    }

    fn bind(&self, data: &mut Value) {
        if let Some(instance) = self.instance() {
            data["instanceId"] = json!(instance);
        }
    }

    fn mark(&mut self, step: usize) {
        self.stages[step] = self.start.elapsed().as_micros();
    }
}
enum Waiting {
    List(u64),
    Model,
    Validate(u64),
    Receipt(u64),
    GradingFollow,
    ActionCheck(u64, Intent, Option<i16>),
    ActionResult(u64, Intent, u64),
}

struct Client {
    root: PathBuf,
    channel: Channel,
    worker: Worker,
    memory: Memory,
    slots: Slots,
    origin: Instant,
    player: Option<String>,
    aim: Option<String>,
    last: Option<String>,
    hold: Option<Hold>,
    turn: Option<Turn>,
    waiting: Option<Waiting>,
    deadline: Instant,
    connected: bool,
    dirty: bool,
    microphone: bool,
    mic_once: bool,
    live: bool,
    profile_speech: bool,
    game_speech: bool,
    allow_follow: bool,
    barter_dir: Option<PathBuf>,
    language: &'static str,
}
fn session() -> Channel {
    Channel::new(&format!("h1-{}", new_session()))
}
fn actor_id(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 128 && !s.chars().any(char::is_control))
        .map(String::from)
}

impl Client {
    fn send(&mut self, kind: &str, data: Value) -> Result<u64> {
        self.dirty = true;
        Ok(self.channel.send(kind, data)?)
    }
    fn flush(&mut self) -> Result<()> {
        if self.dirty {
            self.channel.write(&self.root.join(IPC))?;
            self.dirty = false;
        }
        Ok(())
    }
    fn status(&mut self, key: &str) -> Result<()> {
        let text = crate::dialogue::voice_text(self.language == "en", key);
        self.send("HarnessStatus", json!({"text":text}))?;
        Ok(())
    }
    fn clear(&mut self) {
        self.hold = None;
        self.turn = None;
        self.waiting = None;
        self.worker.advance();
        self.channel.queue.clear();
        self.dirty = true;
    }
    fn cancel(&mut self) -> Result<()> {
        self.clear();
        if self.connected {
            self.send("HarnessInterrupt", json!({}))?;
            self.status("")?;
        }
        Ok(())
    }
    fn reset_world(&mut self) -> Result<()> {
        self.clear();
        self.channel = session();
        self.player = None;
        self.aim = None;
        self.last = None;
        self.connected = false;
        self.deadline = Instant::now() + Duration::from_secs(30);
        self.memory.load_checkpoint(None)?;
        Ok(())
    }
    fn press(&mut self, data: &Value) -> Result<()> {
        if self.player.is_none() || data["playerId"].as_str() != self.player.as_deref() {
            return Ok(());
        }
        self.cancel()?;
        let instance = actor_id(&data["instanceId"]);
        if !target::same_instance(data, instance.as_deref())
            || (instance.is_some() && actor_id(&data["npcId"]).is_none())
        {
            return self.status("voice.status.missing");
        }
        if self.live && !self.microphone {
            return self.status("voice.status.text");
        }
        let device = if self.microphone {
            if !crate::audio::game_active() {
                eprintln!("OpenMW foreground check failed");
                return self.status("voice.status.focus");
            }
            match Capture::start() {
                Ok(c) => Some(c),
                Err(message) => {
                    eprintln!("{message}");
                    return self.status("voice.status.microphone");
                }
            }
        } else {
            None
        };
        self.aim = actor_id(&data["npcId"]);
        let now = Instant::now();
        self.hold = Some(Hold {
            device,
            aim: self.aim.clone(),
            instance,
            since: now,
            pulse: now,
        });
        self.status(if self.microphone {
            "voice.status.listening"
        } else {
            "voice.status.synthetic"
        })
    }
    fn release(&mut self) -> Result<()> {
        let Some(hold) = self.hold.take() else {
            return Ok(());
        };
        if hold.expired() || hold.aim != self.aim {
            return self.cancel();
        }
        let start = Instant::now();
        let pcm = match hold.device {
            Some(c) => match c.finish() {
                Ok(samples) => {
                    if self.mic_once {
                        self.microphone = false;
                        println!(
                            "Offline microphone test completed, input_ms={}, device closed",
                            samples.len() / 16
                        );
                    }
                    samples
                }
                Err(message) => {
                    eprintln!("{message}");
                    return self.cancel();
                }
            },
            None => vec![1; 1600],
        };
        if pcm.is_empty() || pcm.iter().all(|x| *x == 0) {
            return self.cancel();
        }
        self.begin_for_instance(start, Some(pcm), String::new(), hold.instance)
    }
    fn begin_aimed(
        &mut self,
        start: Instant,
        pcm: Option<Vec<i16>>,
        question: String,
        data: &Value,
    ) -> Result<()> {
        let instance = actor_id(&data["instanceId"]);
        if !target::same_instance(data, instance.as_deref())
            || (instance.is_some() && actor_id(&data["npcId"]) != self.aim)
        {
            return self.status("voice.status.missing");
        }
        self.begin_for_instance(start, pcm, question, instance)
    }
    fn begin(&mut self, start: Instant, pcm: Option<Vec<i16>>, question: String) -> Result<()> {
        self.begin_for_instance(start, pcm, question, None)
    }
    fn begin_for_instance(
        &mut self,
        start: Instant,
        pcm: Option<Vec<i16>>,
        question: String,
        aimed_instance: Option<String>,
    ) -> Result<()> {
        if self.player.is_none() {
            eprintln!("Waiting for player");
            return Ok(());
        }
        let id = self.worker.advance();
        self.turn = Some(Turn {
            id,
            start,
            aim: self.aim.clone(),
            aimed_instance,
            candidates: vec![],
            instances: Default::default(),
            pcm,
            question,
            npc: String::new(),
            answer: String::new(),
            clip: None,
            stages: [0; 5],
        });
        self.status("voice.status.target")?;
        let req = self.request_snapshot()?;
        self.waiting = Some(Waiting::List(req));
        Ok(())
    }
    fn request_snapshot(&mut self) -> Result<u64> {
        self.deadline = Instant::now() + RPC_LIMIT;
        self.send(
            "GetCharactersWhoHear",
            json!({"characterId":self.player,"maxDistanceMeters":15}),
        )
    }
    fn submit(&mut self, job: Job) -> Result<()> {
        if matches!(job, Job::Speak(_)) && !(self.game_speech && self.profile_speech) {
            return self.validate_audio(None);
        }
        let turn = self.turn.as_ref().expect("active turn");
        let grading = matches!(job, Job::GradeFollow { .. });
        if !self.worker.submit(turn.id, job) {
            eprintln!("Provider queue full");
            return self.cancel();
        }
        self.waiting = Some(if grading {
            Waiting::GradingFollow
        } else {
            Waiting::Model
        });
        self.deadline = Instant::now() + Duration::from_secs(35);
        Ok(())
    }
    fn resolve(&mut self) -> Result<()> {
        let turn = self.turn.as_mut().unwrap();
        if turn.question.trim().is_empty() || turn.question.len() > 2048 {
            return self.cancel();
        }
        turn.mark(0);
        if turn.question.contains(['[', ']']) {
            self.cancel()?;
            return self.status("spoken.speech_only");
        }
        match actions::parse(&turn.question, &turn.candidates, turn.aim.as_deref()) {
            actions::Command::Dialogue => (),
            actions::Command::Ambiguous => {
                self.cancel()?;
                return self.status("voice.status.ambiguous");
            }
            actions::Command::Request(intent, id) => return self.request_action(intent, id),
        }
        let last = self.last.as_ref().and_then(|key| {
            turn.candidates
                .iter()
                .find(|c| turn.key(&c.0) == *key)
                .map(|c| c.0.as_str())
        });
        match choose(&turn.candidates, &turn.question, turn.aim.as_deref(), last) {
            Choice::Chosen(id) => self.address(id),
            Choice::Ask => {
                let job = Job::Classify(turn.question.clone(), turn.candidates.clone());
                self.submit(job)
            }
            Choice::Reject => self.cancel(),
        }
    }
    fn address(&mut self, id: String) -> Result<()> {
        let turn = self.turn.as_mut().unwrap();
        let Some((_, name, _)) = turn.candidates.iter().find(|c| c.0 == id) else {
            return self.cancel();
        };
        // The same observer evidence and branch are used inside and outside
        // the dialogue window. Only voice rendering may use a model here.
        if let Some(line) = crate::dialogue::witness_answer(
            &mut self.memory,
            self.channel.session_id(),
            turn.instances.get(&id).map(String::as_str),
            &turn.question,
            self.language == "en",
        )? {
            turn.npc = id;
            turn.mark(1);
            let request = turn.id;
            return self.model(request, Ok(Output::Answer(line.to_owned())));
        }
        use crate::dialogue::spoken::{self, Intent};
        match spoken::intent(&turn.question, &id, name) {
            Intent::SpeechOnly => {
                self.cancel()?;
                return self.status("spoken.speech_only");
            }
            Intent::Browse(product) => {
                let Some(dir) = self
                    .barter_dir
                    .as_ref()
                    .filter(|_| turn.aim.as_deref() == Some(&id) && self.aim == turn.aim)
                else {
                    self.cancel()?;
                    return self.status("spoken.unavailable");
                };
                let offer = spoken::ticket(&id, product);
                let mut data = json!({"sessionId": self.channel.session_id(),"npcId":id,"ticket":offer.lines().next()});
                turn.npc = id;
                turn.bind(&mut data);
                publish(&dir.join("barter.txt"), offer.as_bytes())?;
                self.waiting = None;
                self.turn = None;
                self.status("")?;
                self.send("HarnessBarter", data)?;
                return Ok(());
            }
            Intent::Talk => {}
        }
        let job = Job::Reply {
            id: id.clone(),
            name: name.clone(),
            question: turn.question.clone(),
            history: self.memory.recent_turns(&turn.key(&id))?,
        };
        turn.npc = id;
        turn.mark(1);
        self.status("voice.status.thinking")?;
        self.submit(job)
    }
    fn model(
        &mut self,
        id: u64,
        output: std::result::Result<Output, crate::providers::Error>,
    ) -> Result<()> {
        let Some(turn) = self.turn.as_mut().filter(|t| t.id == id) else {
            return Ok(());
        };
        match output {
            Err(e) => {
                eprintln!("Turn {id} failed ({e})");
                self.cancel()?;
                self.status("voice.status.unavailable")
            }
            Ok(Output::FollowGrade(grade)) => {
                if !matches!(self.waiting, Some(Waiting::GradingFollow)) {
                    return Ok(());
                }
                if turn.aim != self.aim || !self.allow_follow || Instant::now() >= self.deadline {
                    return self.cancel();
                }
                // The original snapshot may have expired while the worker was busy.
                self.action_snapshot(Intent::Follow, Some(grade))
            }
            Ok(Output::Words(words)) => {
                turn.question = words;
                self.resolve()
            }
            Ok(Output::Target(npc)) => self.address(npc),
            Ok(Output::Answer(answer)) => {
                if answer.trim().is_empty()
                    || answer.len() > 2048
                    || answer.contains(['<', '>', '{', '}'])
                {
                    return self.cancel();
                }
                turn.mark(2);
                turn.answer = answer.clone();
                self.submit(Job::Speak(answer))
            }
            Ok(Output::Clip(clip)) => self.validate_audio(clip),
        }
    }
    fn validate_audio(&mut self, clip: Option<(Vec<u8>, f64)>) -> Result<()> {
        let turn = self.turn.as_mut().unwrap();
        turn.mark(3);
        turn.clip = clip;
        let id = self.request_snapshot()?;
        self.waiting = Some(Waiting::Validate(id));
        Ok(())
    }
    fn set_game_speech(&mut self, enabled: bool) -> Result<()> {
        self.game_speech = enabled;
        if !enabled && let Some(turn) = self.turn.as_mut() {
            turn.clip = None;
            // A completed answer awaiting synthesis can go straight to the
            // presence check. Ignore the old worker's completion, even on unmute.
            if matches!(self.waiting, Some(Waiting::Model)) && !turn.answer.is_empty() {
                turn.id = self.worker.advance();
                return self.validate_audio(None);
            }
        }
        Ok(())
    }
    fn deliver(&mut self, actors: target::Snapshot) -> Result<()> {
        let turn = self.turn.as_mut().unwrap();
        if !turn.still_present(&actors) || turn.aim != self.aim {
            return self.cancel();
        }
        let mut data = json!({"npcId":turn.npc,"text":turn.answer,"durationSec":5.0});
        turn.bind(&mut data);
        let mut kind = "HarnessSubtitle";
        if self.game_speech
            && self.profile_speech
            && let Some((bytes, seconds)) = turn.clip.take()
            && seconds > 0.
            && seconds <= 30.
            && let Some(file) = self.slots.reserve(
                self.origin.elapsed(),
                Duration::from_secs_f64(seconds) + RPC_LIMIT,
            )
        {
            publish(&self.root.join("Sound/zdorpgai_mp3").join(&file), &bytes)?;
            data["mp3Name"] = json!(file);
            data["durationSec"] = json!(seconds);
            kind = "SayMp3File";
        }
        self.status("")?;
        let id = self.send(kind, data)?;
        self.flush()?;
        self.turn.as_mut().unwrap().mark(4);
        self.waiting = Some(Waiting::Receipt(id));
        self.deadline = Instant::now() + RPC_LIMIT;
        Ok(())
    }
    fn response(&mut self, m: &Message) -> Result<()> {
        match (&self.waiting, m.kind.as_str()) {
            (Some(Waiting::List(id)), "GetCharactersWhoHear") if Some(*id) == m.response_to => {
                let view = snapshot(&m.data);
                let candidates = view.people;
                let turn = self.turn.as_mut().unwrap();
                if candidates.is_empty()
                    || turn.aimed_instance.as_ref().is_some_and(|expected| {
                        turn.aim.as_ref().and_then(|id| view.instances.get(id)) != Some(expected)
                    })
                    || turn
                        .aim
                        .as_ref()
                        .is_some_and(|aim| !candidates.iter().any(|a| a.0 == *aim))
                {
                    self.cancel()?;
                    return self.status("voice.status.missing");
                }
                turn.candidates = candidates;
                turn.instances = view.instances;
                if let Some(pcm) = turn.pcm.take() {
                    self.status("voice.status.transcribing")?;
                    self.submit(Job::Transcribe(pcm))
                } else {
                    self.resolve()
                }
            }
            (Some(Waiting::ActionCheck(id, Intent::Follow, grade)), "HarnessSnapshot")
                if Some(*id) == m.response_to =>
            {
                self.dispatch_action(*id, Intent::Follow, &m.data, *grade)
            }
            (Some(Waiting::ActionCheck(id, Intent::Stop, None)), "GetCharactersWhoHear")
                if Some(*id) == m.response_to =>
            {
                self.dispatch_action(*id, Intent::Stop, &m.data, None)
            }
            (Some(Waiting::ActionResult(id, intent, epoch)), "HarnessActionResult")
                if Some(*id) == m.response_to =>
            {
                self.action_result(m, *id, *intent, *epoch)
            }
            (Some(Waiting::Validate(id)), "GetCharactersWhoHear") if Some(*id) == m.response_to => {
                self.deliver(snapshot(&m.data))
            }
            (Some(Waiting::Receipt(id)), "HarnessReceipt") if Some(*id) == m.response_to => {
                let turn = self.turn.take().unwrap();
                if m.data["npcId"] != turn.npc
                    || m.data.get("error").is_some()
                    || !target::same_instance(&m.data, turn.instance())
                {
                    return self.cancel();
                }
                let key = turn.key(&turn.npc);
                self.memory
                    .remember_turn(&key, &turn.question, &turn.answer)?;
                self.last = Some(key);
                self.waiting = None;
                println!(
                    "turn={} t1,t2,t4,t5,t6_us={:?} audio_call={} t7=unmeasured",
                    turn.id,
                    turn.stages,
                    m.data["audio"].as_bool().unwrap_or(false)
                );
                Ok(())
            }
            _ => Ok(()),
        }
    }
    fn event(&mut self, event: Event) -> Result<()> {
        if matches!(event, Event::Reset)
            || matches!(&event, Event::Message(m) if m.kind == "GameSaveLoad" || (m.kind == "HarnessNewGame" && self.connected))
        {
            return self.reset_world();
        }
        let n = self.channel.queue.len();
        let m = self.channel.receive(event);
        self.dirty |= n != self.channel.queue.len();
        let Some(m) = m else { return Ok(()) };
        match m.kind.as_str() {
            "StartSessionAck" => {
                self.memory.load_checkpoint(m.data["checkpoint"].as_str())?;
                self.connected = true;
                println!("Connected to OpenMW");
            }
            "HarnessSave" => {
                let key = format!("{}-{}", self.channel.session_id(), m.id);
                if m.data["checkpoint"] == key {
                    self.memory.save(&key)?;
                }
            }
            "PlayerAdded" => self.player = actor_id(&m.data["playerId"]),
            "CellChange" => {
                self.last = None;
                self.aim = None;
                self.cancel()?;
            }
            "TargetChanged"
                if self.player.is_some()
                    && m.data["playerId"].as_str() == self.player.as_deref() =>
            {
                let next = actor_id(&m.data["npcId"]);
                if next != self.aim && (self.hold.is_some() || self.turn.is_some()) {
                    self.cancel()?;
                }
                self.aim = next;
            }
            "HarnessFreeLine"
                if m.data["sessionId"] == self.channel.session_id()
                    && self.player.is_some()
                    && self.hold.is_none() =>
            {
                let Some(text) = m.data["hex"]
                    .as_str()
                    .and_then(|v| crate::dialogue::decode(v, 1024))
                else {
                    return Ok(());
                };
                if text.trim().is_empty() || text.chars().any(char::is_control) {
                    return Ok(());
                }
                self.cancel()?;
                if text.contains(['[', ']']) {
                    return self.status("spoken.unsupported");
                }
                if let Some(target) = actor_id(&m.data["npcId"])
                    && self.aim.as_ref() != Some(&target)
                {
                    return self.status("voice.status.missing");
                }
                return self.begin_aimed(Instant::now(), None, text, &m.data);
            }
            "HarnessSpeechSetting" if m.data["sessionId"] == self.channel.session_id() => {
                if let Some(enabled) = m.data["enabled"].as_bool() {
                    self.set_game_speech(enabled)?;
                }
            }
            "HarnessPress" => self.press(&m.data)?,
            "HarnessHeld" => {
                if let Some(h) = &mut self.hold
                    && !h.expired()
                {
                    h.pulse = Instant::now();
                }
            }
            "HarnessRelease" => self.release()?,
            "HarnessCancel" => self.cancel()?,
            _ => self.response(&m)?,
        }
        Ok(())
    }
}

pub fn run(args: &[String]) -> Result<()> {
    let [dir, log, profile, flags @ ..] = args else {
        return Err(
            "run <mod-dir> <openmw.log> <profile.toml> [--live] [--mic|--mic-once|--pcm-once=N] [--allow-follow] [--dialogue-dir=<dir>] [--en] [--world=<name>]"
                .into(),
        );
    };
    if flags.iter().any(|f| {
        !matches!(
            f.as_str(),
            "--live" | "--mic" | "--mic-once" | "--allow-follow" | "--en"
        ) && !f.starts_with("--world=")
            && !f.starts_with("--pcm-once=")
            && !matches!(f.as_str(), "--ui=en" | "--ui=ru")
            && !f.starts_with("--dialogue-dir=")
    }) {
        return Err("unknown run option".into());
    }
    let enabled = |option: &str| flags.iter().any(|f| f == option);
    let mic_once = enabled("--mic-once");
    if mic_once && (enabled("--live") || enabled("--mic")) {
        return Err("--mic-once is for an offline test only".into());
    }
    let microphone = enabled("--mic") || mic_once;
    let allow_follow = enabled("--allow-follow");
    let mut trade_paths = flags
        .iter()
        .filter_map(|s| s.strip_prefix("--dialogue-dir="));
    let barter_dir = trade_paths.next().map(PathBuf::from);
    if trade_paths.next().is_some()
        || barter_dir.as_ref().is_some_and(|p| {
            !p.is_dir() || p.is_symlink() || p.file_name().is_none_or(|v| v != "Harness")
        })
    {
        return Err("barter requires the dedicated game Harness directory".into());
    }
    if microphone && !cfg!(feature = "microphone") {
        return Err("rebuild with --features microphone".into());
    }
    let live = enabled("--live");
    let sample_count = probe_size(flags)?;
    if sample_count.is_some() && std::io::stdin().is_terminal() {
        return Err("PCM probe expects a binary input pipe".into());
    }
    let lang = if enabled("--en") { "en" } else { "ru" };
    let root = PathBuf::from(dir);
    let log = Path::new(log);
    if !root.join("zdorpgai.omwscripts").is_file()
        || !root.join(IPC).is_file()
        || !(1..=10).all(|n| {
            root.join(format!("Sound/zdorpgai_mp3/voice_{n:03}.mp3"))
                .is_file()
        })
    {
        return Err("prepare a dedicated mod profile first".into());
    }
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(root.join(".harness.lock"))?;
    lock.try_lock()?;
    let ui = if enabled("--ui=en") {
        Some(true)
    } else if enabled("--ui=ru") {
        Some(false)
    } else {
        None
    };
    if ui.is_some() && (barter_dir.is_none() || enabled("--ui=en") && enabled("--ui=ru")) {
        return Err("select one UI language with --dialogue-dir".into());
    }
    let mut menu = barter_dir
        .as_ref()
        .map(|dir| crate::dialogue::Connection::open(dir, profile, live, lang == "en", ui, None))
        .transpose()?;
    let profile = Profile::parse(&fs::read_to_string(profile)?)?;
    if sample_count.is_some() && barter_dir.is_some() {
        return Err("PCM diagnostics cannot open services".into());
    }
    let profile_speech = profile.models.can_speak();
    if sample_count.is_some() && live && profile_speech {
        return Err("live PCM probe requires disabled speech synthesis".into());
    }
    let provider = Provider::new(profile, live)?;
    let mut tail = Tail::attach(log)?;
    let mut worlds = flags.iter().filter_map(|f| f.strip_prefix("--world="));
    let world = worlds.next();
    if worlds.next().is_some() {
        return Err("only one world per client".into());
    }
    let (memory, _world_lock) = world::open(world)?;
    let shutdown = Arc::new(AtomicBool::new(false));
    let sigint = shutdown.clone();
    let stopping = shutdown.clone();
    ctrlc::set_handler(move || sigint.store(true, Ordering::Release))?;
    enum Input {
        Sample(Vec<i16>),
        Text(String),
    }
    let (sender, input) = mpsc::sync_channel(2);
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        if let Some(size) = sample_count {
            let Ok(pcm) = read_probe(&mut stdin, size) else {
                let _ = sender.send(Err("Incomplete PCM probe"));
                return;
            };
            if sender.send(Ok(Input::Sample(pcm))).is_err() {
                return;
            }
        }
        for line in stdin.lines().map_while(|line| line.ok()) {
            let text = line.trim();
            if text == "/quit" {
                shutdown.store(true, Ordering::Release);
                break;
            }
            if !text.is_empty()
                && text.len() <= 2048
                && sender.send(Ok(Input::Text(text.to_string()))).is_err()
            {
                break;
            }
        }
    });
    let mut client = Client {
        root,
        allow_follow,
        barter_dir,
        language: lang,
        channel: session(),
        worker: Worker::spawn(provider, lang),
        memory,
        slots: Slots::default(),
        origin: Instant::now(),
        player: None,
        aim: None,
        last: None,
        hold: None,
        turn: None,
        waiting: None,
        deadline: Instant::now() + Duration::from_secs(30),
        connected: false,
        dirty: true,
        microphone,
        mic_once,
        live,
        profile_speech,
        game_speech: true,
    };
    println!(
        "Harness live={live} microphone={microphone} language={lang}. Type a line, /quit or Ctrl+C."
    );
    let result = (|| -> Result<()> {
        client.flush()?;
        if menu.is_some() {
            println!("Dialogue ready. Ctrl+C to stop.");
        }
        let mut events = vec![];
        while !stopping.load(Ordering::Acquire) {
            // Preserve engine order: a displayed answer immediately before
            // HarnessSave belongs to that save, even inside one log read.
            let caught_up = tail.poll(log, |e| events.push(e))?;
            for event in events.drain(..) {
                if let Event::DialogueAck(id) = event {
                    if client.connected
                        && let Some(adapter) = menu.as_mut()
                    {
                        adapter.receipt(&id, &mut client.memory)?;
                    }
                    continue;
                }
                let epoch = client.memory.epoch();
                client.event(event)?;
                if epoch != client.memory.epoch()
                    && let Some(adapter) = menu.as_mut()
                {
                    adapter.reset(client.channel.session_id())?;
                }
            }
            if !caught_up {
                continue;
            }
            if client.connected
                && let Some(adapter) = menu.as_mut()
            {
                adapter.poll(&mut client.memory)?;
            }
            if !client.connected && menu.is_none() && Instant::now() >= client.deadline {
                return Err("OpenMW handshake timeout".into());
            }
            if client.hold.as_ref().is_some_and(Hold::expired)
                || client.waiting.is_some() && Instant::now() >= client.deadline
            {
                eprintln!("Turn timed out");
                if matches!(
                    client.waiting,
                    Some(Waiting::ActionCheck(_, Intent::Follow, _))
                ) {
                    // This is a refusal, never an action retry. Speech still
                    // requires the normal final check for a present listener.
                    client.refuse_follow("missing_facts")?;
                } else {
                    client.cancel()?;
                }
            }
            if let Ok(line) = input.try_recv() {
                let line = line?;
                if client.connected && client.player.is_some() {
                    client.cancel()?;
                    match line {
                        Input::Sample(pcm) => {
                            client.begin(Instant::now(), Some(pcm), String::new())?
                        }
                        Input::Text(text) => client.begin(Instant::now(), None, text)?,
                    }
                } else if matches!(line, Input::Sample(_)) {
                    return Err("PCM probe received before player handshake".into());
                } else {
                    eprintln!("Waiting for player, input discarded");
                }
            }
            while let Some((id, result)) = client.worker.result() {
                client.model(id, result)?;
            }
            client.flush()?;
            std::thread::sleep(Duration::from_millis(25));
        }
        Ok(())
    })();
    client.clear();
    // Disable PTT in Lua and retire all pending commands even on error.
    Channel::new(&new_session()).write(&client.root.join(IPC))?;
    result
}

#[cfg(test)]
mod probe_tests {
    use super::*;
    #[test]
    fn single_audio_prefix_preserves_text_and_rejects_short_reads() {
        let mut data = &b"\x00\x80\xff\x7fhello\n"[..];
        assert_eq!(read_probe(&mut data, 2).unwrap(), [-32768, 32767]);
        assert_eq!(data, b"hello\n");
        assert!(read_probe(&mut &b"abc"[..], 2).is_err());
    }
    #[test]
    fn synthetic_input_is_bounded_and_exclusive() {
        let sample = "--pcm-once=16000";
        assert_eq!(probe_size(&[sample.into()]).unwrap(), Some(16000));
        assert_eq!(probe_size(&[]).unwrap(), None);
        for arg in ["--mic", "--mic-once", "--allow-follow", sample] {
            assert!(probe_size(&[sample.into(), arg.into()]).is_err());
        }
        for arg in ["--pcm-once=0", "--pcm-once=480001", "--pcm-once=-1"] {
            assert!(probe_size(&[arg.into()]).is_err());
        }
    }
}
