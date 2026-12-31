//! Single synthetic PTT exchange. Fixture timing supplies the key press and release.
use crate::{
    director::{Actor, Slots, select},
    ipc::{Channel, Event, Lines, Message, Tail, publish},
    memory::Memory,
    providers::{Mock, Profile, silent_mp3},
};
use serde_json::json;
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const COMMANDS: &str = "zdorpgai_to_mod.txt";
pub const LOG: &[u8] = include_bytes!("../tests/fixtures/openmw.synthetic.log.txt");
pub const PROFILE: &str = include_str!("../profiles/offline.toml");

pub struct Report {
    pub messages: Vec<Message>,
    pub calls: usize,
    pub pending: usize,
    pub audio_acked: bool,
    pub malformed: u64,
    pub stages_us: Option<[u128; 5]>,
}

pub fn prepare(dir: &Path, session: &str) -> Result<()> {
    let audio = dir.join("Sound/zdorpgai_mp3");
    fs::create_dir_all(&audio)?;
    for i in 1..=10 {
        publish(&audio.join(format!("voice_{i:03}.mp3")), &silent_mp3())?;
    }
    Channel::new(session).write(&dir.join(COMMANDS))?;
    Ok(())
}

pub fn run(dir: &Path, log: &[u8], profile: Profile, pcm: &[i16]) -> Result<Report> {
    prepare(dir, "ab12cd34")?;
    let mut chunks = log.chunks(37);
    let mut lines = Lines::default();
    let mut report = exchange(dir, "ab12cd34", profile, pcm, |events| {
        let Some(bytes) = chunks.next() else {
            return Ok(false);
        };
        lines.feed(bytes, |e| events.push(e));
        Ok(true)
    })?;
    report.malformed = lines.malformed;
    Ok(report)
}

pub fn new_session() -> String {
    format!(
        "{:x}-{:x}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    )
}

/// Attach to an already running game with an explicitly prepared test profile.
pub fn probe(dir: &Path, log: &Path) -> Result<Report> {
    if !dir.join("zdorpgai.omwscripts").is_file()
        || !dir.join(COMMANDS).is_file()
        || !dir.join("Sound/zdorpgai_mp3/voice_010.mp3").is_file()
    {
        return Err("unprepared profile".into());
    }
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(dir.join(".harness.lock"))?;
    lock.try_lock()?;
    let mut tail = Tail::attach(log)?;
    let start = Instant::now();
    let session = new_session();
    let result = exchange(
        dir,
        &session,
        Profile::parse(PROFILE)?,
        &[1; 1600],
        |events| {
            if start.elapsed() >= Duration::from_secs(90) {
                return Err("probe timed out".into());
            }
            std::thread::sleep(Duration::from_millis(50));
            tail.poll(log, |e| events.push(e))?;
            Ok(true)
        },
    );
    Channel::new(&session).write(&dir.join(COMMANDS))?;
    let report = result?;
    if !report.audio_acked || report.pending != 0 {
        return Err("probe cancelled".into());
    }
    Ok(report)
}

fn exchange(
    dir: &Path,
    session: &str,
    profile: Profile,
    pcm: &[i16],
    mut next: impl FnMut(&mut Vec<Event>) -> Result<bool>,
) -> Result<Report> {
    let mut provider = Mock::new(profile)?;
    let mut memory = Memory::open(":memory:")?;
    let mut channel = Channel::new(session);
    let mut slots = Slots::default();

    let mut history = Vec::new();
    let path = dir.join(COMMANDS);
    channel.write(&path)?;
    let mut player = None;
    let mut target = None;
    let mut verified = false;
    let mut listeners = None;
    let mut started = false;
    let mut finished = false;
    let mut stages_us = None;
    let mut audio_acked = false;

    let mut events = Vec::new();
    while next(&mut events)? {
        for event in events.drain(..) {
            if matches!(event, Event::Reset) {
                return Err("log replaced".into());
            }

            let before = channel.queue.len();
            let awaiting_audio = channel.queue.back().is_some_and(|m| m.kind == "SayMp3File");
            let ack = matches!(event, Event::Ack(_));
            let Some(m) = channel.receive(event) else {
                if ack && awaiting_audio && channel.queue.is_empty() {
                    audio_acked = true;
                }
                if channel.queue.len() != before {
                    channel.write(&path)?;
                }
                continue;
            };
            let data = &m.data;
            match m.kind.as_str() {
                "PlayerAdded" => player = data["playerId"].as_str().map(String::from),
                "GameSaveLoad" | "CellChange" => {
                    if started {
                        channel.queue.clear();
                        channel.write(&path)?;
                        finished = true;
                    }
                    target = None;
                }
                "TargetChanged"
                    if player.is_some() && data["playerId"].as_str() == player.as_deref() =>
                {
                    let aim = data["npcId"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(String::from);
                    if started && aim != target {
                        finished = true;
                        channel.queue.clear();
                        channel.write(&path)?;
                    }
                    if !started && let Some(npc) = &aim {
                        started = true;
                        target = aim.clone();
                        channel.send("GetNpcInfo", json!({"npcId":npc}))?;
                        channel.send(
                            "GetCharactersWhoHear",
                            json!({"characterId":player,"maxDistanceMeters":15}),
                        )?;
                        history.extend(channel.queue.iter().cloned());
                        channel.write(&path)?;
                    }
                }
                "GetNpcInfo" if started && m.response_to == Some(1) => {
                    verified = data.get("error").is_none()
                        && data["objectId"].as_str() == target.as_deref()
                        && data["name"].as_str().is_some_and(|s| !s.trim().is_empty());
                    if !verified {
                        finished = true;
                    }
                }
                "GetCharactersWhoHear" if started && m.response_to == Some(2) => {
                    let actors = serde_json::from_value::<Vec<Actor>>(data["characters"].clone())
                        .unwrap_or_default();
                    if data.get("error").is_some() || actors.is_empty() || actors.len() > 128 {
                        finished = true;
                    }
                    listeners = Some(actors);
                }
                _ => {}
            }
            if finished || !verified {
                continue;
            }
            let Some(actors) = listeners.as_deref() else {
                continue;
            };
            finished = true;
            if pcm.is_empty() || pcm.iter().all(|&x| x == 0) {
                continue;
            }
            let t0 = Instant::now();
            let question = provider.transcribe(pcm, Some("ru"))?;
            let stt = t0.elapsed().as_micros();
            if question.trim().is_empty() {
                continue;
            }
            let Some(npc) = select(actors, None, target.as_deref(), None, || None) else {
                continue;
            };
            let address = t0.elapsed().as_micros();
            let past = memory.last_turn(npc)?;
            let reply = provider.chat(
                npc,
                &question,
                past.as_ref().map(|(q, a)| (q.as_str(), a.as_str())),
            )?;
            let chat = t0.elapsed().as_micros();
            let duration = provider.synthesize(&reply)?;
            let name = slots
                .reserve(Duration::ZERO, Duration::from_secs_f64(duration))
                .ok_or("slots full")?;
            publish(&dir.join("Sound/zdorpgai_mp3").join(&name), &silent_mp3())?;
            let audio = t0.elapsed().as_micros();
            channel.send(
                "SayMp3File",
                json!({"npcId":npc,"mp3Name":name,"text":reply,"durationSec":duration}),
            )?;
            channel.write(&path)?;
            stages_us = Some([stt, address, chat, audio, t0.elapsed().as_micros()]);
            history.push(channel.queue.back().unwrap().clone());
            memory.remember_turn(npc, &question, &reply)?;
        }
        if finished && channel.queue.is_empty() {
            break;
        }
    }
    Ok(Report {
        messages: history,
        calls: provider.requests.len(),
        pending: channel.queue.len(),
        audio_acked,
        malformed: 0,
        stages_us,
    })
}
