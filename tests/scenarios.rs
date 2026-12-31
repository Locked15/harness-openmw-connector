use harness::{
    director::*,
    ipc::{Event, Lines, Message, Tail, publish},
    providers::{Mock, Profile},
    replay::{self, LOG, PROFILE},
};
use serde_json::Value;
use std::{fs, time::Duration};

fn simulate(log: &str, pcm: &[i16]) -> replay::Report {
    let dir = tempfile::tempdir().unwrap();
    replay::run(
        dir.path(),
        log.as_bytes(),
        Profile::parse(PROFILE).unwrap(),
        pcm,
    )
    .unwrap()
}
fn log() -> String {
    String::from_utf8(LOG.into()).unwrap()
}
fn actors() -> Vec<Actor> {
    vec![
        Actor {
            character_id: "demo_merchant".into(),
            distance_meters: 2.5,
        },
        Actor {
            character_id: "guard".into(),
            distance_meters: 7.5,
        },
    ]
}

#[test]
fn explicit_target() {
    let result = simulate(&log(), &[1]);
    let expected: Vec<Message> = include_str!("fixtures/zdorpgai_to_mod.txt")
        .lines()
        .skip(1)
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(result.messages, expected);
    assert!(result.audio_acked);
    assert_eq!((result.pending, result.calls, result.malformed), (0, 3, 0));
    assert_eq!(
        select(&actors(), None, Some("demo_merchant"), None, || panic!()),
        Some("demo_merchant")
    );
}
#[test]
fn no_target() {
    let nearby = actors();
    let question = "Торговец, ты здесь?";
    assert_eq!(
        select(&nearby, None, None, None, || question
            .contains("Торговец")
            .then(|| "demo_merchant".into())),
        Some("demo_merchant")
    );
    assert_eq!(
        select(
            &nearby,
            Some("guard"),
            Some("demo_merchant"),
            None,
            || panic!()
        ),
        Some("guard")
    );
}
#[test]
fn invalid_target() {
    assert_eq!(
        select(&actors(), None, None, None, || Some("stranger".into())),
        None
    );
    for broken in [
        log().replace("\"objectId\"", "\"missing\""),
        log().replace("\"objectId\":\"demo_merchant\"", "\"error\":\"not_found\""),
        log().replace("responseTo\":2", "responseTo\":10"),
        log().replace("ab12cd34", "old"),
    ] {
        assert_eq!(simulate(&broken, &[1]).calls, 0);
    }
}
#[test]
fn no_actor() {
    assert_eq!(select(&[], None, None, None, || panic!()), None);
    for empty in ["{}", "[]"] {
        let mut lines = log().lines().map(str::to_string).collect::<Vec<_>>();
        let msg = lines[6].split_once("[ZDORPG_MSG]").unwrap().1;
        let mut m: Message = serde_json::from_str(msg).unwrap();
        m.data["characters"] = serde_json::from_str(empty).unwrap();
        lines[6] = format!("[ZDORPG_MSG]{}", serde_json::to_string(&m).unwrap());
        assert_eq!(simulate(&lines.join("\n"), &[1]).calls, 0);
    }
}
#[test]
fn duplicate() {
    let input = log().replace('\n', "\r\n");
    let mut lines = Lines::default();
    let mut events = vec![];
    for b in input.bytes() {
        lines.feed(&[b], |e| events.push(e));
    }
    let Event::Message(m) = &events[4] else {
        panic!()
    };
    assert_eq!(m.data["name"], "Торговец");
    let run = simulate(&format!("[ZDORPG_MSG]bad\n{input}{input}"), &[2]);
    assert_eq!(
        (run.messages.len(), run.calls, run.pending, run.malformed),
        (3, 3, 0, 1)
    );
}
#[test]
fn rotation_and_truncation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("openmw.log");
    fs::write(&path, LOG).unwrap();
    let mut tail = Tail::attach(&path).unwrap();
    tail.poll(&path, |_| panic!()).unwrap();
    let mut out = vec![];
    fs::write(&path, b"[ZDORPG_MSG]partial").unwrap();
    tail.poll(&path, |e| out.push(e)).unwrap();
    publish(&path, b"prefix [ZDORPG_ACK]12\r\n").unwrap();
    tail.poll(&path, |e| out.push(e)).unwrap();
    assert_eq!(out, [Event::Reset, Event::Reset, Event::Ack(12)]);
}
#[test]
fn travel() {
    assert_eq!(decide(Intent::Travel, true, &actors()[0]), Decision::Deny);
}
#[test]
fn peace() {
    assert_eq!(decide(Intent::Talk, true, &actors()[0]), Decision::Dialogue);
    assert!(
        simulate(&log(), &[2])
            .messages
            .iter()
            .all(|m| !m.kind.contains("Attack"))
    );
}
#[test]
fn follow() {
    let npc = &actors()[0];
    let now = Duration::from_secs(2);
    for (intent, kind, on, distance) in [
        (Intent::Follow, "HarnessFollow", true, 1.2),
        (Intent::Stop, "HarnessStop", false, 0.),
    ] {
        assert_eq!(decide(intent, false, npc), Decision::Deny);
        assert_eq!(decide(intent, true, npc), Decision::Probe(kind));
        let pending = || Pending {
            npc: &npc.character_id,
            epoch: 3,
            id: 7,
            intent,
            deadline: Duration::from_secs(3),
        };
        let snapshot = |epoch, displacement| Observation {
            npc: &npc.character_id,
            epoch,
            id: 7,
            follows_player: on,
            displacement,
            stop_evidence: (!on).then_some(StopEvidence {
                previous_package: Package::Follow,
                resume_package: Package::Idle,
                active_package: Package::Idle,
                follow_absent: true,
                observed_seconds: 0.4,
            }),
        };
        assert!(!pending().confirm(now, snapshot(2, distance)));
        assert!(!pending().confirm(now, snapshot(3, 1.2 - distance)));
        assert!(!pending().confirm(now + now, snapshot(3, distance)));
        assert!(pending().confirm(now, snapshot(3, distance)));
        if intent == Intent::Stop {
            assert!(!pending().confirm(now, snapshot(3, 0.021)));
            let mut walking = snapshot(3, 0.52);
            let proof = walking.stop_evidence.as_mut().unwrap();
            proof.resume_package = Package::Wander;
            proof.active_package = Package::Wander;
            assert!(pending().confirm(now, walking));
        }
    }
}
#[test]
fn combat_off() {
    assert_eq!(decide(Intent::Attack, true, &actors()[0]), Decision::Deny);
}
#[test]
fn transfer() {
    assert_eq!(decide(Intent::Transfer, true, &actors()[0]), Decision::Deny);
}
#[test]
fn silence() {
    for pcm in [&[][..], &[0, 0][..]] {
        assert_eq!(simulate(&log(), pcm).calls, 0);
    }
    let mut mock = Mock::new(Profile::parse(PROFILE).unwrap()).unwrap();
    assert!(mock.chat("demo_merchant", " ", None).is_err());
    assert!(mock.requests.is_empty());
}
#[test]
fn interrupt() {
    for change in ["CellChange", "TargetChanged", "GameSaveLoad"] {
        let interrupted = log().replace(
            "\"type\":\"GetCharactersWhoHear\"",
            &format!("\"type\":\"{change}\","),
        );
        let r = simulate(&interrupted, &[1]);
        assert_eq!((r.calls, r.pending), (0, 0));
    }
}
#[test]
fn load_clears_unacknowledged_audio() {
    let r = simulate(
        &log()
            .replace(
                "[ZDORPG_ACK]2",
                "[ZDORPG_MSG]{\"id\":2,\"type\":\"GameSaveLoad\"}",
            )
            .replace("[ZDORPG_ACK]3", ""),
        &[1],
    );
    assert_eq!((r.messages.len(), r.pending), (3, 0));
    assert!(!r.audio_acked);
}
#[test]
fn background() {
    let mut a = Ambient::default();
    a.begin();
    assert!(a.take_line());
    a.player_start();
    a.begin();
    assert!(!a.take_line());
    a.player_stop();
    assert!(!a.take_line());
    a.begin();
    assert!(a.take_line());
    assert!(a.take_line());
    assert!(!a.take_line());
}
#[test]
fn slots() {
    let mut slots = Slots::default();
    let mut files = std::collections::HashMap::new();
    for i in 1..=10 {
        let name = slots
            .reserve(Duration::ZERO, Duration::from_secs(i))
            .unwrap();
        assert!(files.insert(name, i).is_none());
    }
    assert!(
        slots
            .reserve(Duration::ZERO, Duration::from_secs(1))
            .is_none()
    );
    let name = slots
        .reserve(Duration::from_secs(1), Duration::from_secs(3))
        .unwrap();
    assert_eq!(files.insert(name, 11), Some(1));
    assert_eq!(files["voice_001.mp3"], 11);
    assert_eq!(files["voice_002.mp3"], 2);
}
#[test]
fn handoff_catalog() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/cases.json")).unwrap();
    let sources = [
        include_str!("scenarios.rs"),
        include_str!("../src/memory.rs"),
        include_str!("../src/providers.rs"),
    ]
    .join("\n");
    assert_eq!(cases.len(), 20);
    for case in cases {
        assert!(sources.contains(&format!("fn {}(", case["id"].as_str().unwrap())));
    }
}

#[test]
fn live_file_probe() {
    use std::{io::Write, thread, time::Instant};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    replay::prepare(dir, "old").unwrap();
    fs::write(dir.join("zdorpgai.omwscripts"), "").unwrap();
    let path = dir.join("openmw.log");
    fs::write(&path, LOG).unwrap();
    let commands = dir.join("zdorpgai_to_mod.txt");
    let game = thread::spawn(move || {
        let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
        let wait = |pattern: &str| {
            let start = Instant::now();
            loop {
                let s = fs::read_to_string(&commands).unwrap();
                if s.contains(pattern) && !s.starts_with("session:old") {
                    break s;
                }
                assert!(start.elapsed() < Duration::from_secs(5));
                thread::sleep(Duration::from_millis(10));
            }
        };
        let header = wait("session:");
        let source = log().replace("ab12cd34", header.trim().strip_prefix("session:").unwrap());
        let mut input = source.lines();
        for line in input.by_ref().take(4) {
            writeln!(file, "{line}").unwrap();
        }
        assert_eq!(wait("GetCharactersWhoHear").lines().count(), 3);
        for line in input.by_ref().take(4) {
            writeln!(file, "{line}").unwrap();
        }
        let out = wait("SayMp3File");
        assert!(out.contains("Да, я здесь"));
        writeln!(file, "{}", input.next().unwrap()).unwrap();
    });
    let r = replay::probe(dir, &dir.join("openmw.log")).unwrap();
    game.join().unwrap();
    assert_eq!(r.messages.len(), 3);
    assert_eq!(
        fs::read_to_string(dir.join("zdorpgai_to_mod.txt"))
            .unwrap()
            .lines()
            .count(),
        1
    );
}
