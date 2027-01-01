//! Action authority comes only from a direct player command and an explicit opt-in.
use super::{Client, Job, RPC_LIMIT, Waiting, target::snapshot, worker::Candidate};
use crate::{
    connectors::morrowind::{
        quality,
        willingness::{self, FollowFacts, assess_graded},
    },
    dialogue::exact_command,
    director::{Actor, Decision, Intent, Observation, Pending, decide},
    ipc::Message,
    replay::Result,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq)]
pub(super) enum Command {
    Dialogue,
    Ambiguous,
    Request(Intent, String),
}

fn normalized(text: &str) -> String {
    text.trim()
        .trim_end_matches(['.', '!'])
        .trim()
        .to_lowercase()
}

fn exact_intent(phrase: &str) -> Option<Intent> {
    if phrase == "/follow"
        || exact_command("voice.command.follow", phrase)
        || willingness::request(phrase).is_some()
    {
        Some(Intent::Follow)
    } else if phrase == "/stop" || exact_command("voice.command.stop", phrase) {
        Some(Intent::Stop)
    } else {
        None
    }
}

fn instruction(text: &str) -> Option<(Option<&str>, Intent, &str)> {
    if crate::dialogue::spoken::quoted(text) {
        return None;
    }
    // Fixed phrases include commas. For natural requests the explicit
    // addressee must be resolved before considering the aimed NPC.
    if let Some(action) = exact_intent(text) {
        return Some((None, action, text));
    }
    if let Some((name, request)) = text.split_once([',', '!', '.', '?']) {
        let phrase = request.trim();
        if let Some(action) = exact_intent(phrase)
            .or_else(|| willingness::requested(phrase).then_some(Intent::Follow))
        {
            return Some((Some(name.trim()), action, phrase));
        }
    }
    willingness::requested(text).then_some((None, Intent::Follow, text))
}

pub(super) fn parse(text: &str, people: &[Candidate], aim: Option<&str>) -> Command {
    let normalized = normalized(text);
    let Some((name, intent, _)) = instruction(&normalized) else {
        return Command::Dialogue;
    };
    let mut matched = people.iter().filter(|(id, label, _)| match name {
        None => aim == Some(id.as_str()),
        Some(n) => {
            !n.is_empty()
                && crate::dialogue::matches_name(id, label, |candidate| {
                    candidate.to_lowercase() == n
                })
        }
    });
    let Some((id, _, _)) = matched.next() else {
        return Command::Ambiguous;
    };
    if matched.next().is_some() {
        return Command::Ambiguous;
    }
    Command::Request(intent, id.clone())
}

fn follow_facts(data: &Value, npc: &str) -> Option<FollowFacts> {
    let mut matched = data["characters"]
        .as_array()?
        .iter()
        .filter(|row| row["characterId"] == npc);
    let facts = matched.next()?.get("followFacts")?;
    if matched.next().is_some() {
        return None;
    }
    serde_json::from_value(facts.clone()).ok()
}

fn confirmed(
    msg: &Message,
    session: &str,
    pending: Pending<'_>,
    epoch: u64,
    now: std::time::Duration,
) -> bool {
    let data = &msg.data;
    let (Some(id), Some(npc), Some(follows_player), Some(displacement)) = (
        msg.response_to,
        data["npcId"].as_str(),
        data["followsPlayer"].as_bool(),
        data["displacementMeters"].as_f64(),
    ) else {
        return false;
    };
    msg.kind == "HarnessActionResult"
        && data["sessionId"] == session
        && data.get("error").is_none()
        && pending.confirm(
            now,
            Observation {
                npc,
                id,
                epoch,
                follows_player,
                displacement,
                stop_evidence: data
                    .get("stopEvidence")
                    .and_then(|v| serde_json::from_value(v.clone()).ok()),
            },
        )
}

impl Client {
    pub(super) fn request_action(&mut self, intent: Intent, id: String) -> Result<()> {
        if !self.allow_follow {
            self.cancel()?;
            return self.status("voice.status.disabled");
        }
        let turn = self.turn.as_mut().unwrap();
        turn.npc = id;
        turn.mark(1);
        self.action_snapshot(intent, None)
    }

    pub(super) fn action_snapshot(&mut self, intent: Intent, grade: Option<i16>) -> Result<()> {
        let turn = self.turn.as_ref().unwrap();
        let id = if intent == Intent::Follow {
            let mut request =
                json!({"characterId":self.player,"maxDistanceMeters":15,"followNpcId":turn.npc});
            turn.bind(&mut request);
            self.deadline = Instant::now() + Duration::from_secs(2);
            self.send("HarnessSnapshot", request)?
        } else {
            self.request_snapshot()?
        };
        self.waiting = Some(Waiting::ActionCheck(id, intent, grade));
        Ok(())
    }

    pub(super) fn dispatch_action(
        &mut self,
        snapshot_id: u64,
        intent: Intent,
        data: &Value,
        grade: Option<i16>,
    ) -> Result<()> {
        if Instant::now() >= self.deadline {
            if intent == Intent::Follow {
                return self.refuse_follow("missing_facts");
            }
            return self.cancel();
        }
        let view = snapshot(data);
        let people = &view.people;
        let turn = self.turn.as_ref().unwrap();
        if !turn.still_present(&view) {
            return self.cancel();
        }
        let Some((id, label, distance)) = people.iter().find(|c| c.0 == turn.npc) else {
            return self.cancel();
        };
        if !turn.candidates.iter().any(|c| &c.0 == id && &c.1 == label)
            || turn.aim != self.aim
            || parse(&turn.question, people, turn.aim.as_deref())
                != Command::Request(intent, id.clone())
        {
            return self.cancel();
        }
        let actor = Actor {
            character_id: id.clone(),
            distance_meters: *distance,
        };
        let Decision::Probe(kind) = decide(intent, self.allow_follow, &actor) else {
            return self.cancel();
        };
        let mut payload =
            json!({"npcId":id,"snapshotId":snapshot_id,"sessionId":self.channel.session_id()});
        turn.bind(&mut payload);
        if intent == Intent::Follow {
            let phrase = normalized(&turn.question);
            let Some((_, Intent::Follow, request)) = instruction(&phrase) else {
                return self.cancel();
            };
            let facts = follow_facts(data, id);
            let roll = if grade.is_some() {
                quality::roll(turn.instance().unwrap_or(id), "follow")
            } else {
                1
            };
            let reason =
                match assess_graded(facts.as_ref(), request, grade.unwrap_or_default(), roll) {
                    Ok(reason) => reason,
                    Err(refusal) => {
                        let code = serde_json::to_value(refusal)?;
                        return self.refuse_follow(code.as_str().ok_or("invalid refusal")?);
                    }
                };
            // A neutral score is still a completed assessment. Do not retry
            // on a second snapshot or grade a request that failed a hard gate.
            if self.live && grade.is_none() {
                return self.submit(Job::GradeFollow {
                    attempt: turn.question.clone(),
                    name: label.clone(),
                });
            }
            payload["agreement"] = json!({"reason":reason,"npcId":id,"sessionId":self.channel.session_id(),"snapshotId":snapshot_id});
        }
        let id = self.send(kind, payload)?;
        self.waiting = Some(Waiting::ActionResult(id, intent, self.memory.epoch()));
        self.deadline = Instant::now() + RPC_LIMIT;
        self.status("voice.status.movement")
    }

    pub(super) fn action_result(
        &mut self,
        msg: &Message,
        id: u64,
        intent: Intent,
        epoch: u64,
    ) -> Result<()> {
        if !super::target::same_instance(&msg.data, self.turn.as_ref().unwrap().instance()) {
            return self.cancel();
        }
        if intent == Intent::Follow
            && msg.data["sessionId"] == self.channel.session_id()
            && msg.data["npcId"] == self.turn.as_ref().unwrap().npc
            && epoch == self.memory.epoch()
            && Instant::now() < self.deadline
            && let Some(
                code @ ("facts_changed" | "no_agreement" | "unwilling" | "unavailable" | "busy"),
            ) = msg.data["error"].as_str()
        {
            return self.refuse_follow(code);
        }
        let turn = self.turn.as_mut().unwrap();
        let pending = Pending {
            npc: &turn.npc,
            id,
            intent,
            epoch,
            deadline: self.deadline.duration_since(self.origin),
        };
        let success = confirmed(
            msg,
            self.channel.session_id(),
            pending,
            self.memory.epoch(),
            self.origin.elapsed(),
        );
        println!("action={intent:?} confirmed={success}");
        let key = match (success, intent) {
            (true, Intent::Follow) => "voice.action.follow",
            (true, Intent::Stop) => "voice.action.stop",
            _ => "voice.action.unconfirmed",
        };
        self.action_reply(key)
    }

    pub(super) fn refuse_follow(&mut self, code: &str) -> Result<()> {
        println!("action=Follow refused={code}");
        self.action_reply(&format!("voice.refusal.{code}"))
    }

    fn action_reply(&mut self, key: &str) -> Result<()> {
        let turn = self.turn.as_mut().unwrap();
        let reply = crate::dialogue::voice_text(self.language == "en", key);
        turn.answer = reply.to_string();
        turn.mark(2);
        self.submit(Job::Speak(reply.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn localized_commands_require_a_single_direct_addressee() {
        let mut people = vec![
            ("arrille".into(), "Arrille".into(), 2.0),
            ("fargoth".into(), "Fargoth".into(), 1.0),
        ];
        assert_eq!(
            parse("Фаргот, остановись!", &people, Some("arrille")),
            Command::Request(Intent::Stop, "fargoth".into())
        );
        assert_eq!(
            parse("Арилл, follow me", &people, None),
            Command::Request(Intent::Follow, "arrille".into())
        );
        assert_eq!(
            parse("Арриллу, следуй за мной", &people, None),
            Command::Ambiguous
        );
        assert_eq!(
            parse("Аррилл, иди за мной?", &people, None),
            Command::Dialogue
        );
        people.push(("other".into(), "Фаргот".into(), 3.0));
        assert_eq!(
            parse("Фаргот, /follow", &people, Some("fargoth")),
            Command::Ambiguous
        );
    }

    #[test]
    fn a_report_without_a_name_is_addressed_to_the_aimed_npc() {
        let people = vec![
            ("eldafire".into(), "Eldafire".into(), 2.0),
            ("fargoth".into(), "Fargoth".into(), 3.0),
        ];
        for phrase in [
            "The pump is broken by the well. Come with me to check it.",
            "They are robbing you again. I can help, come with me!",
            "Тебя опять обкрадывают. Я хочу помочь, пойдём со мной!",
        ] {
            assert_eq!(
                parse(phrase, &people, Some("fargoth")),
                Command::Request(Intent::Follow, "fargoth".into()),
                "{phrase}"
            );
            assert_eq!(parse(phrase, &people, None), Command::Ambiguous);
        }
    }

    #[test]
    fn a_vocative_overrides_aim_even_when_transcribed_as_a_sentence() {
        let people = vec![
            ("eldafire".into(), "Eldafire".into(), 2.0),
            ("fargoth".into(), "Fargoth".into(), 3.0),
        ];
        for phrase in [
            "Fargoth! The pump is broken by the well. Come with me to check it.",
            "Фаргот! У колодца сломан насос. Пойдём со мной, проверим.",
        ] {
            assert_eq!(
                parse(phrase, &people, Some("eldafire")),
                Command::Request(Intent::Follow, "fargoth".into())
            );
            assert_eq!(
                parse(phrase, &people[..1], Some("eldafire")),
                Command::Ambiguous
            );
        }
        for phrase in [
            "Fargoth, 'stop following me.'",
            "Fargoth! 'The pump is broken by the well. Come with me to check it.'",
            "Fargoth! The pump is broken by the well. Don't come with me.",
        ] {
            assert_eq!(parse(phrase, &people, Some("eldafire")), Command::Dialogue);
        }
    }

    #[test]
    fn only_direct_address_and_exact_commands() {
        let people = vec![
            ("arrille".into(), "Arrille".into(), 2.0),
            ("guard".into(), "Guard".into(), 1.0),
        ];
        assert_eq!(
            parse("Аррилл, следуй за мной!", &people, None),
            Command::Request(Intent::Follow, "arrille".into())
        );
        assert_eq!(
            parse("stop following me.", &people, Some("guard")),
            Command::Request(Intent::Stop, "guard".into())
        );
        assert_eq!(parse("/follow", &people, None), Command::Ambiguous);
        for words in [
            "не следуй за мной",
            "follow me?",
            "he said follow me",
            "kill guard",
            "Take me to the silt strider",
            "/follow; attack",
        ] {
            assert_eq!(parse(words, &people, Some("guard")), Command::Dialogue);
        }
    }

    #[test]
    fn receipt_requires_matching_id_world_time_movement_and_target() {
        let pending = || Pending {
            npc: "npc",
            id: 9,
            intent: Intent::Follow,
            epoch: 1,
            deadline: Duration::from_secs(3),
        };
        let mut m = Message {
            id: 10,
            kind: "HarnessActionResult".into(),
            response_to: Some(9),
            data: json!({"npcId":"npc","sessionId":"h1-live","followsPlayer":true,"displacementMeters":0.5}),
        };
        let now = Duration::from_secs(2);
        assert!(confirmed(&m, "h1-live", pending(), 1, now));
        assert!(!confirmed(&m, "old", pending(), 1, now));
        assert!(!confirmed(&m, "h1-live", pending(), 2, now));
        assert!(!confirmed(&m, "h1-live", pending(), 1, now + now));
        for (field, v) in [
            ("npcId", json!("stranger")),
            ("followsPlayer", json!(false)),
            ("displacementMeters", json!(0.0)),
            ("error", json!("refused")),
        ] {
            let mut bad = m.clone();
            bad.data[field] = v;
            assert!(!confirmed(&bad, "h1-live", pending(), 1, now));
        }
        m.response_to = Some(6);
        assert!(!confirmed(&m, "h1-live", pending(), 1, now));
    }

    #[test]
    fn stop_requires_a_verified_return_to_the_previous_activity() {
        let accepts = |data| {
            let msg = Message {
                id: 21,
                kind: "HarnessActionResult".into(),
                response_to: Some(19),
                data,
            };
            let pending = Pending {
                npc: "npc",
                id: 19,
                intent: Intent::Stop,
                epoch: 1,
                deadline: Duration::from_secs(4),
            };
            confirmed(&msg, "h1-live", pending, 1, Duration::from_secs(1))
        };
        let mut data = json!({
            "sessionId":"h1-live", "npcId":"npc",
            "followsPlayer":false, "displacementMeters":0.0
        });
        assert!(!accepts(data.clone()));
        data["displacementMeters"] = json!(0.48);
        data["stopEvidence"] = json!({
            "previousPackage":"Follow", "resumePackage":"Wander", "activePackage":"Wander",
            "followAbsent":true, "observedSeconds":0.41
        });
        assert!(accepts(data.clone()));
        for (field, value) in [
            ("previousPackage", json!("Idle")),
            ("resumePackage", json!("Idle")),
            ("activePackage", json!("Follow")),
            ("activePackage", json!("Combat")),
            ("followAbsent", json!(false)),
            ("observedSeconds", json!(0.39)),
            ("observedSeconds", json!(4.0)),
        ] {
            let mut bad = data.clone();
            bad["stopEvidence"][field] = value;
            assert!(!accepts(bad));
        }
        data["stopEvidence"]["resumePackage"] = json!("Idle");
        data["stopEvidence"]["activePackage"] = json!("Idle");
        assert!(!accepts(data.clone()));
        data["displacementMeters"] = json!(0.02);
        assert!(accepts(data));
    }
}

#[cfg(test)]
mod agreement_tests {
    use super::*;
    use crate::{
        director::Slots,
        ipc::{Channel, Event},
        memory::Memory,
        providers::{Profile, Provider},
        voice::worker::Worker,
    };

    const HELP: &str = "Fargoth, please come with me for a moment, I need your help.";
    const FAVOR: &str = "Фаргот, я тебе помог, пожалуйста, пойдём со мной.";

    fn facts() -> Value {
        json!({"disposition":90,"speech":70,"personality":65,"intelligence":50,"reputation":0,
            "resistance":50,"busy":false,"duty":false,"hasMotive":false})
    }

    fn scene(facts: Value) -> Value {
        json!({"characters":[
            {"characterId":"guard","name":"Guard","distanceMeters":1,"followFacts":self::facts()},
            {"characterId":"fargoth","name":"Fargoth","distanceMeters":2,"followFacts":facts}
        ]})
    }

    fn reply(client: &mut Client, kind: &str, id: u64, data: Value) {
        client
            .response(&Message {
                id: 10,
                kind: kind.into(),
                response_to: Some(id),
                data,
            })
            .unwrap();
    }

    // Exercise the real channel and turn state machine without a game, audio or network.
    fn test_client(lang: &'static str) -> Client {
        let session = "h1-test";
        let mut channel = Channel::new(session);
        channel
            .receive(Event::Message(Message {
                id: 1,
                kind: "StartSessionAck".into(),
                response_to: None,
                data: json!({"sessionId":session}),
            }))
            .unwrap();
        let profile = Profile::parse(crate::replay::PROFILE).unwrap();
        Client {
            root: Default::default(),
            channel,
            worker: Worker::spawn(Provider::new(profile, false).unwrap(), lang),
            memory: Memory::open(":memory:").unwrap(),
            slots: Slots::default(),
            origin: Instant::now(),
            player: Some("player".into()),
            aim: Some("fargoth".into()),
            last: None,
            hold: None,
            turn: None,
            waiting: None,
            deadline: Instant::now(),
            connected: true,
            dirty: false,
            microphone: false,
            mic_once: false,
            live: false,
            profile_speech: true,
            game_speech: true,
            allow_follow: true,
            barter_dir: None,
            language: lang,
        }
    }

    fn request(text: &str, lang: &'static str) -> (Client, u64) {
        let mut client = test_client(lang);
        client.begin(Instant::now(), None, text.into()).unwrap();
        let first = client.channel.queue.back().unwrap();
        assert_eq!(first.kind, "GetCharactersWhoHear");
        assert!(first.data.get("followNpcId").is_none());
        let id = first.id;
        // First-snapshot facts are deliberately attractive. Only the second may authorize.
        reply(&mut client, "GetCharactersWhoHear", id, scene(facts()));
        let snapshot = client.channel.queue.back().unwrap().id;
        (client, snapshot)
    }

    #[test]
    fn disabling_speech_bypasses_the_worker_but_preserves_the_receipt_gate() {
        let (mut client, _) = request(HELP, "en");
        let setting = |id, session, enabled| {
            Event::Message(Message {
                id,
                kind: "HarnessSpeechSetting".into(),
                response_to: None,
                data: json!({"sessionId":session,"enabled":enabled}),
            })
        };
        client.event(setting(2, "stale", json!(false))).unwrap();
        client.event(setting(3, "h1-test", json!("false"))).unwrap();
        assert!(client.game_speech);
        client.event(setting(4, "h1-test", json!(false))).unwrap();
        assert!(!client.game_speech);
        client.action_reply("voice.refusal.busy").unwrap();
        assert!(matches!(client.waiting, Some(Waiting::Validate(_))));
        let turn = client.turn.as_ref().unwrap();
        assert!(!turn.answer.is_empty() && turn.clip.is_none());
        assert!(client.memory.last_turn("fargoth").unwrap().is_none());
        client.profile_speech = false;
        client.event(setting(5, "h1-test", json!(true))).unwrap();
        client.action_reply("voice.refusal.busy").unwrap();
        assert!(matches!(client.waiting, Some(Waiting::Validate(_))));
    }

    #[test]
    fn late_synthesis_cannot_undo_a_mute() {
        let (mut client, _) = request(HELP, "en");
        client.action_reply("voice.refusal.busy").unwrap();
        let old = client.turn.as_ref().unwrap().id;
        client.set_game_speech(false).unwrap();
        client.set_game_speech(true).unwrap();
        client
            .model(
                old,
                Ok(crate::voice::worker::Output::Clip(Some((vec![42], 1.0)))),
            )
            .unwrap();
        assert!(matches!(client.waiting, Some(Waiting::Validate(_))));
        assert!(client.turn.as_ref().unwrap().clip.is_none());
    }

    fn actions(client: &Client) -> Vec<&Message> {
        client
            .channel
            .queue
            .iter()
            .filter(|m| matches!(m.kind.as_str(), "HarnessFollow" | "HarnessStop"))
            .collect()
    }

    fn with_instance(id: &str) -> Value {
        let mut view = scene(facts());
        view["characters"][1]["instanceId"] = json!(id);
        view
    }

    const WITNESS: &str = "0x105ef89";
    const UID: &str = "389001-1";

    fn witnessed(client: &mut Client, uid: &str, kind: &str) -> i64 {
        use crate::services::social::{Content, EventV1, Sense, Social, Version};
        Social::new(&mut client.memory, "h1-test")
            .record(EventV1 {
                version: Version::V1,
                branch: "h1-test".into(),
                key: format!("environment.trial.{kind}"),
                time_ms: 1,
                witnesses: vec![uid.into()],
                content: Content::World {
                    source: "openmw".into(),
                    fact: json!({"kind":kind}).to_string(),
                    sense: if kind == "noise" {
                        Sense::Sound
                    } else {
                        Sense::Sight
                    },
                    review: None,
                },
            })
            .unwrap()
    }

    fn ask_witness(client: &mut Client, view: Value, expected: &str) -> u64 {
        let english = client.language == "en";
        let question = if english {
            "Fargoth, what happened?"
        } else {
            "Фаргот, что случилось?"
        };
        client.profile_speech = false;
        client.aim = None;
        client.begin(Instant::now(), None, question.into()).unwrap();
        let id = client.channel.queue.back().unwrap().id;
        reply(client, "GetCharactersWhoHear", id, view);
        // No worker completion or model-generated text may be needed here.
        let turn = client.turn.as_ref().unwrap();
        assert_eq!(turn.npc, "fargoth");
        let answer = crate::dialogue::voice_text(english, expected);
        assert!(!answer.is_empty());
        assert_eq!(turn.answer, answer);
        assert!(turn.clip.is_none());
        let check = client.channel.queue.back().unwrap();
        assert_eq!(check.kind, "GetCharactersWhoHear");
        assert_ne!(check.id, id);
        assert!(matches!(client.waiting, Some(Waiting::Validate(next)) if next == check.id));
        check.id
    }

    #[test]
    fn witness_replies_are_local_and_bound_to_the_observing_instance() {
        for language in ["en", "ru"] {
            for (instance, uid) in [(WITNESS, UID), ("@0x1", "1--1")] {
                for (fact, expected) in [
                    ("impact", "world.saw_impact"),
                    ("item_handled", "world.saw_handling"),
                    ("noise", "world.heard"),
                ] {
                    let mut client = test_client(language);
                    witnessed(&mut client, uid, fact);
                    ask_witness(&mut client, with_instance(instance), expected);
                }
            }
        }
    }

    #[test]
    fn witness_recall_excludes_other_copies_rumours_and_future_events() {
        use crate::services::social::Social;
        for language in ["en", "ru"] {
            let mut client = test_client(language);
            client.memory.save("before").unwrap();
            let event = witnessed(&mut client, UID, "impact");
            ask_witness(&mut client, with_instance("0x205ef89"), "world.unknown");
            ask_witness(&mut client, scene(facts()), "world.unknown");
            let mut social = Social::new(&mut client.memory, "h1-test");
            social.retell(UID, "1--1", event).unwrap();
            assert_eq!(social.observations("1--1").unwrap().len(), 1);
            ask_witness(&mut client, with_instance("@0x1"), "world.unknown");
            ask_witness(&mut client, with_instance(WITNESS), "world.saw_impact");
            client.memory.load_checkpoint(Some("before")).unwrap();
            ask_witness(&mut client, with_instance(WITNESS), "world.unknown");
        }
    }

    #[test]
    fn missing_witness_cannot_delegate_a_reply_to_a_bystander() {
        let mut client = test_client("en");
        client.profile_speech = false;
        witnessed(&mut client, UID, "impact");
        client
            .begin(Instant::now(), None, "Fargoth, what happened?".into())
            .unwrap();
        let id = client.channel.queue.back().unwrap().id;
        let mut view = with_instance(WITNESS);
        view["characters"].as_array_mut().unwrap().pop();
        reply(&mut client, "GetCharactersWhoHear", id, view);
        assert!(client.turn.is_none() && client.waiting.is_none());
    }

    #[test]
    fn witness_subtitle_requires_the_same_instance_at_delivery_and_receipt() {
        use crate::connectors::morrowind::memory_key;
        let dir = tempfile::tempdir().unwrap();
        let key = memory_key("fargoth", Some(WITNESS));
        for current in [
            with_instance("0x105ef88"),
            scene(facts()),
            json!({"characters":[]}),
        ] {
            let mut client = test_client("ru");
            client.root = dir.path().to_owned();
            witnessed(&mut client, UID, "impact");
            let id = ask_witness(&mut client, with_instance(WITNESS), "world.saw_impact");
            reply(&mut client, "GetCharactersWhoHear", id, current);
            assert!(client.turn.is_none());
            assert!(
                client
                    .channel
                    .queue
                    .iter()
                    .all(|m| !matches!(m.kind.as_str(), "HarnessSubtitle" | "SayMp3File"))
            );
            assert!(client.memory.last_turn(&key).unwrap().is_none());
        }
        let mut client = test_client("en");
        client.root = dir.path().to_owned();
        witnessed(&mut client, UID, "noise");
        let id = ask_witness(&mut client, with_instance(WITNESS), "world.heard");
        reply(
            &mut client,
            "GetCharactersWhoHear",
            id,
            with_instance(WITNESS),
        );
        let subtitle = client.channel.queue.back().unwrap();
        assert_eq!(subtitle.kind, "HarnessSubtitle");
        assert_eq!(subtitle.data["instanceId"], WITNESS);
        assert_eq!(subtitle.data["npcId"], "fargoth");
        let expected = crate::dialogue::voice_text(true, "world.heard");
        assert_eq!(subtitle.data["text"], expected);
        assert!(client.memory.last_turn(&key).unwrap().is_none());
        let id = subtitle.id;
        reply(
            &mut client,
            "HarnessReceipt",
            id,
            json!({"npcId":"fargoth","instanceId":WITNESS}),
        );
        assert_eq!(client.memory.last_turn(&key).unwrap().unwrap().1, expected);
    }

    #[test]
    fn replacement_is_rejected_at_selection_revalidation_and_dispatch() {
        let (mut client, _) = request(HELP, "en");
        let aim = json!({"npcId":"fargoth","instanceId":"0x1"});
        for initial in [with_instance("0x2"), scene(facts())] {
            client
                .begin_aimed(Instant::now(), None, HELP.into(), &aim)
                .unwrap();
            let id = client.channel.queue.back().unwrap().id;
            reply(&mut client, "GetCharactersWhoHear", id, initial);
            assert!(client.turn.is_none());
        }
        for kind in ["HarnessSnapshot", "GetCharactersWhoHear"] {
            client
                .begin_aimed(Instant::now(), None, HELP.into(), &aim)
                .unwrap();
            let id = client.channel.queue.back().unwrap().id;
            reply(
                &mut client,
                "GetCharactersWhoHear",
                id,
                with_instance("0x1"),
            );
            let request = client.channel.queue.back().unwrap();
            assert_eq!(request.data["instanceId"], "0x1");
            let id = request.id;
            if kind == "GetCharactersWhoHear" {
                client.waiting = Some(Waiting::Validate(id));
            }
            reply(&mut client, kind, id, with_instance("0x2"));
            assert!(client.turn.is_none() && actions(&client).is_empty());
        }
    }

    #[test]
    fn only_a_matching_receipt_can_attach_a_turn_to_one_instance() {
        use crate::connectors::morrowind::memory_key;
        let (mut client, _) = request(HELP, "en");
        let key = memory_key("fargoth", Some("@0x1"));
        for instance in [None, Some("@0x2"), Some("@0x1")] {
            client.begin(Instant::now(), None, HELP.into()).unwrap();
            let id = client.channel.queue.back().unwrap().id;
            reply(
                &mut client,
                "GetCharactersWhoHear",
                id,
                with_instance("@0x1"),
            );
            let turn = client.turn.as_mut().unwrap();
            turn.answer = "OK".into();
            let mut data = json!({"npcId":"fargoth"});
            turn.bind(&mut data);
            assert_eq!(data["instanceId"], "@0x1");
            client.waiting = Some(Waiting::Receipt(id));
            match instance {
                Some(id) => data["instanceId"] = json!(id),
                None => {
                    data.as_object_mut().unwrap().remove("instanceId");
                }
            }
            reply(&mut client, "HarnessReceipt", id, data);
            let accepted = instance == Some("@0x1");
            assert_eq!(client.memory.last_turn(&key).unwrap().is_some(), accepted);
            assert!(client.memory.last_turn("fargoth").unwrap().is_none());
            assert!(
                client
                    .memory
                    .last_turn(&memory_key("fargoth", Some("@0x2")))
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[test]
    fn one_worker_grade_requires_a_new_snapshot_even_when_neutral() {
        for case in ["available", "busy", "replacement", "cancel"] {
            let (mut client, id) = request(HELP, "en");
            // Exercise live routing with the offline worker and no external I/O.
            client.live = true;
            reply(&mut client, "HarnessSnapshot", id, scene(facts()));
            assert!(matches!(client.waiting, Some(Waiting::GradingFollow)));
            assert!(actions(&client).is_empty());
            let start = Instant::now();
            let (generation, grade) = loop {
                if let Some(result) = client.worker.result() {
                    break result;
                }
                assert!(start.elapsed() < Duration::from_secs(2));
                std::thread::sleep(Duration::from_millis(1));
            };
            assert!(matches!(
                grade,
                Ok(crate::voice::worker::Output::FollowGrade(0))
            ));
            if case == "cancel" {
                client.cancel().unwrap();
            }
            client.model(generation, grade).unwrap();
            if case == "cancel" {
                assert!(client.turn.is_none() && actions(&client).is_empty());
                continue;
            }
            let check = client.channel.queue.back().unwrap();
            assert_eq!(check.kind, "HarnessSnapshot");
            let fresh = check.id;
            assert_ne!(fresh, id);
            reply(&mut client, "HarnessSnapshot", id, scene(facts()));
            assert!(actions(&client).is_empty());
            let mut view = scene(facts());
            if case == "available" {
                // A fresh snapshot with a guaranteed neutral pass keeps this test independent of the session roll.
                view["characters"][1]["followFacts"]["speech"] = json!(100);
            }
            if case == "busy" {
                view["characters"][1]["followFacts"]["busy"] = json!(true);
            }
            if case == "replacement" {
                view = with_instance("0x2");
            }
            reply(&mut client, "HarnessSnapshot", fresh, view);
            assert!(!matches!(client.waiting, Some(Waiting::GradingFollow)));
            let commands = actions(&client);
            if case == "available" {
                assert_eq!(commands.len(), 1);
                assert_eq!(commands[0].data["agreement"]["snapshotId"], fresh);
            } else {
                assert!(commands.is_empty());
            }
        }
    }

    #[test]
    fn only_a_fresh_addressed_snapshot_can_authorize_once() {
        for (text, reason) in [
            (HELP, "brief_help"),
            (
                "Пожалуйста, пойдём со мной ненадолго, мне нужна твоя помощь.",
                "brief_help",
            ),
            (FAVOR, "favor"),
            ("I helped you, please come with me.", "favor"),
        ] {
            let (mut client, id) = request(text, "ru");
            let second = client.channel.queue.back().unwrap();
            assert_eq!(second.kind, "HarnessSnapshot");
            assert_eq!(second.data["followNpcId"], "fargoth");
            let mut good = facts();
            good["hasMotive"] = json!(true);
            reply(&mut client, "GetCharactersWhoHear", id, scene(good.clone()));
            reply(&mut client, "HarnessSnapshot", id - 1, scene(good.clone()));
            assert!(actions(&client).is_empty());
            reply(&mut client, "HarnessSnapshot", id, scene(good.clone()));
            reply(&mut client, "HarnessSnapshot", id, scene(good));
            let commands = actions(&client);
            assert_eq!(commands.len(), 1);
            assert_eq!(commands[0].kind, "HarnessFollow");
            assert_eq!(
                commands[0].data,
                json!({"npcId":"fargoth","snapshotId":id,"sessionId":"h1-test",
                "agreement":{"reason":reason,"npcId":"fargoth","snapshotId":id,"sessionId":"h1-test"}})
            );
            assert!(client.turn.as_ref().unwrap().answer.is_empty());
            let command_id = commands[0].id;
            reply(
                &mut client,
                "HarnessActionResult",
                command_id,
                json!({"sessionId":"h1-test","npcId":"fargoth","error":"facts_changed"}),
            );
            assert_eq!(
                client.turn.as_ref().unwrap().answer,
                crate::dialogue::voice_text(false, "voice.refusal.facts_changed")
            );
        }
    }

    #[test]
    fn refusal_speaks_without_dispatch_or_borrowing_another_actors_facts() {
        for (text, lang, evidence, code) in [
            ("/follow", "en", facts(), "no_request"),
            ("Фаргот, иди за мной!", "ru", facts(), "no_request"),
            (FAVOR, "ru", facts(), "no_motive"),
            (
                "Фаргот, тебя опять обкрадывают. Пойдём со мной.",
                "ru",
                facts(),
                "need_details",
            ),
            (
                "Fargoth, they are robbing you again. I can help, come with me.",
                "en",
                facts(),
                "distrust",
            ),
            ("Fargoth, follow me or else!", "en", facts(), "unsafe"),
            (HELP, "en", Value::Null, "missing_facts"),
            (HELP, "ru", json!({"disposition":100}), "missing_facts"),
            (
                HELP,
                "en",
                {
                    let mut f = facts();
                    f["busy"] = json!(true);
                    f
                },
                "busy",
            ),
            (
                HELP,
                "ru",
                {
                    let mut f = facts();
                    f["duty"] = json!(true);
                    f
                },
                "duty",
            ),
            (
                HELP,
                "en",
                {
                    let mut f = facts();
                    f["disposition"] = json!(10);
                    f
                },
                "unpersuaded",
            ),
        ] {
            let (mut client, id) = request(text, lang);
            reply(&mut client, "HarnessSnapshot", id, scene(evidence));
            assert!(actions(&client).is_empty());
            let answer = &client.turn.as_ref().unwrap().answer;
            assert!(!answer.is_empty());
            assert_eq!(
                answer,
                crate::dialogue::voice_text(lang == "en", &format!("voice.refusal.{code}"))
            );
            assert!(matches!(client.waiting, Some(Waiting::Model)));
        }
    }

    #[test]
    fn fresh_personal_evidence_can_lower_the_follow_threshold() {
        for (phrase, flag, reason) in [
            (
                "Фаргот, тебя опять обкрадывают. Я хочу помочь, пойдём со мной!",
                "repeatedTheft",
                "known_theft",
            ),
            (
                "Fargoth, someone was just hit nearby! Come with me to safety.",
                "observedDanger",
                "known_danger",
            ),
            (
                "There was a noise here just now. Come with me to check it.",
                "observedProblem",
                "known_problem",
            ),
        ] {
            for witnessed in [false, true] {
                let (mut client, id) = request(phrase, "ru");
                let mut f = facts();
                f["disposition"] = json!(45);
                f[flag] = json!(witnessed);
                let mut current = scene(f);
                current["characters"][0]["followFacts"][flag] = json!(true);
                reply(&mut client, "HarnessSnapshot", id, current);
                let sent = actions(&client);
                if witnessed {
                    assert_eq!(sent.len(), 1, "{phrase}");
                    assert_eq!(sent[0].data["npcId"], "fargoth");
                    assert_eq!(sent[0].data["agreement"]["reason"], reason);
                } else {
                    assert!(sent.is_empty(), "{phrase}");
                    assert!(!client.turn.as_ref().unwrap().answer.is_empty());
                }
            }
        }
    }

    #[test]
    fn changed_or_expired_target_cannot_move_and_stop_needs_no_agreement() {
        let (mut client, id) = request(HELP, "en");
        let mut collision = scene(facts());
        collision["characters"][0]["name"] = json!("Fargoth");
        reply(&mut client, "HarnessSnapshot", id, collision);
        assert!(actions(&client).is_empty());
        let (mut client, id) = request(HELP, "en");
        client.deadline = Instant::now();
        reply(&mut client, "HarnessSnapshot", id, scene(facts()));
        assert!(actions(&client).is_empty());
        assert_eq!(
            client.turn.as_ref().unwrap().answer,
            crate::dialogue::voice_text(true, "voice.refusal.missing_facts")
        );
        let (mut client, id) = request("/stop", "en");
        assert_eq!(
            client.channel.queue.back().unwrap().kind,
            "GetCharactersWhoHear"
        );
        reply(&mut client, "GetCharactersWhoHear", id, scene(Value::Null));
        let commands = actions(&client);
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].kind, "HarnessStop");
        assert!(commands[0].data.get("agreement").is_none());
    }
}
