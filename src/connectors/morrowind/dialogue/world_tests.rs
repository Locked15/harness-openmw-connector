//! Native dialogue mailbox, real Rust adapter, simulated OpenMW and mock provider.
//! Wire fixtures intentionally use C++ field names independently of Rust structs.
use super::*;
use serde_json::{Value, json};
use std::fmt::Write;

fn hex(s: &str) -> String {
    let mut result = String::new();
    for byte in s.bytes() {
        write!(result, "{byte:02x}").unwrap();
    }
    result
}

const ASK: &str = "[Я хватаю топор, который валяется рядом и со всего размаху бью им по кузнецу]";
const ROOM: &str = "Balmora, Meldor: Armorer";
const ID: &str = "101-1";

fn axe() -> Value {
    json!({"uid":"7--1","recordId":"iron war axe","name":"Iron War Axe","position":[75,5,50],
        "owner":"meldor","allowed":false,"weight":24,"canTake":true,"canThrow":false,"canStrike":true})
}

fn cup() -> Value {
    json!({"uid":"8-0","recordId":"misc_com_wood_cup_01","name":"Cup","position":[42,3,51],
        "owner":"","allowed":true,"weight":0.5,"canTake":true,"canThrow":true,"canStrike":false})
}

fn request(id: &str, query: &str, items: &[Value]) -> String {
    let scene = json!({"version":"v1","id":id,"cell":ROOM,"player":[0,0,0],
        "target":{"uid":"42-0","recordId":"meldor","position":[130,0,0],"hp":10},"items":items});
    // An equipped axe or a mention in dialogue history cannot become a loose prop.
    format!(
        "{id}\nask\n{}\n{}\n\n{}\nbarter {}\nsocial.v1 {} 30 55 60 0 42 51 -\nequipped.v1 16 70 22 80 {}\nscene.v1 {}\n",
        hex("Meldor"),
        hex(query),
        hex("Iron War Axe"),
        hex("Barter"),
        hex("meldor"),
        hex("steel war axe"),
        hex(&scene.to_string())
    )
}

struct Mailbox {
    dir: tempfile::TempDir,
    adapter: Adapter,
    memory: Memory,
}

impl Mailbox {
    fn new(en: bool) -> Self {
        let mock = Provider::new(Profile::parse(crate::replay::PROFILE).unwrap(), false).unwrap();
        Self {
            dir: tempfile::tempdir().unwrap(),
            memory: Memory::open(":memory:").unwrap(),
            adapter: Adapter::new(mock, en, Some(0)),
        }
    }
    fn send(&self, file: &str, value: &str) {
        publish(&self.dir.path().join(file), value.as_bytes()).unwrap();
    }
    fn read(&self, file: &str) -> String {
        snapshot(&self.dir.path().join(file)).unwrap()
    }
    fn tick(&mut self) {
        self.adapter
            .poll(self.dir.path(), &mut self.memory)
            .unwrap();
    }
    fn ask(&mut self, id: &str, query: &str, items: &[Value]) -> (String, String) {
        self.send("request.txt", &request(id, query, items));
        let start = Instant::now();
        loop {
            self.tick();
            let wire = self.read("response.txt");
            let mut rows = wire.lines();
            if rows.next() == Some(id) {
                assert_eq!(rows.next(), Some("-1"), "{query}");
                let text = decode(rows.next().unwrap(), 2048).unwrap();
                let control = rows.next().unwrap_or("").to_owned();
                assert!(rows.next().is_none());
                return (text, control);
            }
            assert!(start.elapsed() < Duration::from_secs(2), "{query}");
            thread::sleep(Duration::from_millis(1));
        }
    }
    fn approve(&mut self, command: &str) {
        self.send("approve.txt", &format!("{ID}\n"));
        self.tick();
        assert_eq!(
            self.read("response.txt"),
            format!("{ID}\n-1\n\naction.v1 {ID} {command}\n")
        );
        assert!(self.read("world-feedback.txt").is_empty());
    }
    fn receipt(&mut self, data: &Value, key: &str) {
        self.send("world-result.txt", &data.to_string());
        self.tick();
        let text = locale::text(self.adapter.english, key);
        assert!(!text.is_empty());
        assert_eq!(
            self.read("world-feedback.txt"),
            format!("{ID}\n{}\n", hex(text))
        );
    }
}

#[test]
fn bilingual_proposals_warn_about_ownership_and_harm() {
    for (en, query, action, stolen, harm) in [
        (false, ASK, "strike 7--1", true, true),
        (
            false,
            "[Хватаю стакан и бросаю его в кузнеца.]",
            "throw 8-0",
            false,
            true,
        ),
        (
            false,
            "[Я краду железный боевой топор]",
            "take 7--1",
            true,
            false,
        ),
        (false, "[Двигаю кружку]", "move 8-0", false, false),
        (
            true,
            "[I grab the iron war axe and strike the smith.]",
            "strike 7--1",
            true,
            true,
        ),
        (
            true,
            "[I throw the cup at the smith]",
            "throw 8-0",
            false,
            true,
        ),
        (true, "[I steal the axe]", "take 7--1", true, false),
        (true, "[I take a cup]", "take 8-0", false, false),
        (true, "[I take an axe]", "take 7--1", true, false),
        (true, "[I slide the glass]", "move 8-0", false, false),
    ] {
        let mut io = Mailbox::new(en);
        let (prompt, control) = io.ask(ID, query, &[cup(), axe()]);
        assert_eq!(
            control,
            format!("proposal.v1 {ID} {action}"),
            "{query}: {prompt}"
        );
        assert_eq!(prompt.contains(locale::text(en, "world.theft")), stolen);
        assert_eq!(prompt.contains(locale::text(en, "world.harm")), harm);
        assert_eq!(prompt.contains("Meldor"), harm);
        assert!(!prompt.contains(locale::text(en, "world.dead")));
        assert!(io.read("world-feedback.txt").is_empty());
    }
}

#[test]
fn missing_ambiguous_and_unsafe_input_cannot_act() {
    let mut other = axe();
    other["uid"] = json!("99-0");
    let mut blocked = axe();
    blocked["canStrike"] = json!(false);
    for (query, items, key) in [
        (ASK, vec![cup()], "world.missing_axe"),
        ("[I steal the axe]", vec![], "world.missing_axe"),
        ("[Краду стакан]", vec![axe()], "world.missing"),
        (ASK, vec![axe(), other], "world.duplicate"),
        (ASK, vec![blocked], "world.denied"),
        (
            "[I take the cup and axe]",
            vec![axe(), cup()],
            "world.unclear",
        ),
        ("Не бросаю стакан", vec![cup()], "world.uncertain"),
        ("Can I throw the cup?", vec![cup()], "world.uncertain"),
    ] {
        let mut io = Mailbox::new(false);
        let (text, control) = io.ask(ID, query, &items);
        assert_eq!(text, locale::text(false, key), "{query}");
        assert!(control.is_empty());
        io.send("approve.txt", ID);
        io.tick();
        assert!(!io.read("response.txt").contains("action.v1"));
    }
}

#[test]
fn insult_is_distinct_from_a_normal_question_and_replay() {
    for (en, insult, question) in [
        (false, "Ты идиот!", "Как тебя зовут?"),
        (true, "You idiot!", "What's your name?"),
    ] {
        let mut io = Mailbox::new(en);
        let (text, control) = io.ask(ID, insult, &[]);
        assert_eq!(text, locale::text(en, "world.insult"));
        assert_eq!(control, "insult.v1");
        let (text, control) = io.ask("101-2", question, &[]);
        assert_eq!(
            text,
            locale::text(en, "line.name").replace("{name}", locale::npc_name(en, "Meldor"))
        );
        assert!(control.is_empty());
        let ordinary = io.read("response.txt");
        io.send("request.txt", &request(ID, insult, &[]));
        io.tick();
        assert_eq!(io.read("response.txt"), ordinary);
    }
}

fn transfer() -> Value {
    json!({"version":"v1","id":ID,"cell":ROOM,"verb":"take","uid":"7--1","recordId":"iron war axe",
        "status":"taken","reason":"","position":[75,5,50],"theft":true,"removed":true,"sameInstance":false,
        "inventoryDelta":1,"hitUid":"","hpBefore":0,"hpAfter":0,"dead":false,"witnesses":[]})
}

#[test]
fn transfer_requires_consent_disappearance_and_inventory_delta() {
    for (removed, delta, expected) in [
        (true, 1, "world.taken"),
        (false, 1, "world.unverified"),
        (true, 0, "world.unverified"),
    ] {
        let mut io = Mailbox::new(false);
        let (_, control) = io.ask(ID, "[Я краду топор]", &[axe()]);
        assert_eq!(control, "proposal.v1 101-1 take 7--1");
        io.send("approve.txt", "101-0\n");
        io.tick();
        assert!(io.read("response.txt").contains("proposal.v1"));
        io.approve("take 7--1");
        let mut data = transfer();
        data["id"] = json!("101-0");
        io.send("world-result.txt", &data.to_string());
        io.tick();
        assert!(io.read("world-feedback.txt").is_empty());
        data["id"] = json!(ID);
        data["removed"] = json!(removed);
        data["inventoryDelta"] = json!(delta);
        io.receipt(&data, expected);
        // Keep the source files in place. No event may be reissued.
        io.send("response.txt", "consumed");
        io.send("world-feedback.txt", "consumed");
        for _ in 0..3 {
            io.tick();
        }
        assert_eq!(io.read("response.txt"), "consumed");
        assert_eq!(io.read("world-feedback.txt"), "consumed");
    }
}

#[test]
fn approval_cannot_be_applied_to_replaced_request() {
    let mut io = Mailbox::new(false);
    let (_, control) = io.ask(ID, ASK, &[axe()]);
    assert_eq!(control, "proposal.v1 101-1 strike 7--1");
    let mut changed = axe();
    changed["allowed"] = json!(true);
    io.send("request.txt", &request(ID, ASK, &[changed]));
    io.send("approve.txt", ID);
    io.tick();
    assert!(!io.read("response.txt").contains("action.v1"));
    assert!(io.read("world-feedback.txt").is_empty());
}

#[test]
fn throw_feedback_and_acoustic_witness_keep_distinct_evidence() {
    use crate::services::social::{Content, Sense};
    let mut io = Mailbox::new(true);
    io.ask(ID, "[I throw the cup at the smith]", &[cup()]);
    io.approve("throw 8-0");
    let report = json!({"version":"v1","id":ID,"verb":"throw","uid":"8-0","recordId":"misc_com_wood_cup_01",
    "cell":ROOM,"status":"hit","reason":"","position":[125,0,1],"theft":false,"removed":false,
    "sameInstance":true,"inventoryDelta":0,"hitUid":"42-0","hpBefore":10,"hpAfter":8,"dead":false,
    "witnesses":[
        {"uid":"17-0","recordId":"listener","seen":false,"heard":true,"impactSeen":false},
        {"uid":"18-0","recordId":"watcher","seen":false,"heard":false,"impactSeen":true}
    ]});
    io.receipt(&report, "world.hit");
    io.tick();
    let social = io.adapter.world.social(&mut io.memory);
    let heard = social.observations("17-0").unwrap();
    assert_eq!(heard.len(), 1);
    assert_eq!(
        heard[0].content,
        Content::World {
            source: "openmw".into(),
            sense: Sense::Sound,
            fact: json!({"kind":"noise"}).to_string(),
            review: None
        }
    );
    let seen = social.observations("18-0").unwrap();
    assert_eq!(seen.len(), 1);
    let Content::World {
        sense: Sense::Sight,
        fact,
        ..
    } = &seen[0].content
    else {
        panic!()
    };
    let impact: Value = serde_json::from_str(fact).unwrap();
    assert_eq!(impact["target"], "42-0");
    assert_eq!(impact["injured"], true);
    assert!(impact.get("actor").is_none());
    assert!(social.observations("19-0").unwrap().is_empty());
}

#[test]
fn axe_death_requires_consistent_hit_and_partial_take_is_reported() {
    for (status, hp, key) in [
        ("hit", 0, "world.dead"),
        ("hit", 5, "world.unverified"),
        ("denied", 0, "world.partial"),
    ] {
        let mut io = Mailbox::new(false);
        io.ask(ID, ASK, &[axe()]);
        io.approve("strike 7--1");
        let mut data = transfer();
        data["verb"] = json!("strike");
        data["status"] = json!(status);
        if status == "hit" {
            data["dead"] = json!(true);
            data["hpBefore"] = json!(10);
            data["hpAfter"] = json!(hp);
            data["hitUid"] = json!("42-0");
            data["witnesses"] = json!([{"uid":"18-0","recordId":"watcher","seen":false,"heard":false,"impactSeen":true}]);
        } else {
            data["reason"] = json!("equip_failed");
        }
        io.receipt(&data, key);
        let social = io.adapter.world.social(&mut io.memory);
        assert_eq!(
            social.observations("18-0").unwrap().len(),
            usize::from(key == "world.dead")
        );
    }
}

#[test]
fn questions_do_not_grant_an_item_or_expose_other_witnesses() {
    let mut io = Mailbox::new(false);
    for (id, q, expect) in [
        ("201", "Чей это топор?", "world.owned"),
        ("202", "Что случилось?", "world.unknown"),
    ] {
        let (text, control) = io.ask(id, q, &[axe()]);
        assert!(control.is_empty());
        assert_eq!(text, locale::text(false, expect));
    }
    use crate::services::social::{Content, EventV1, Sense, Version};
    for (key, npc, kind, answer) in [
        ("other", "18-0", "impact", "world.unknown"),
        ("hear", "42-0", "noise", "world.heard"),
        ("observe", "42-0", "impact", "world.saw_impact"),
    ] {
        let mut social = io.adapter.world.social(&mut io.memory);
        social
            .record(EventV1 {
                version: Version::V1,
                branch: "session".into(),
                key: format!("environment.{key}.fact"),
                time_ms: 1,
                witnesses: vec![npc.into()],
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
            .unwrap();
        let id = match key {
            "other" => "203",
            "hear" => "204",
            _ => "205",
        };
        let (text, control) = io.ask(id, "Кто первым ударил кузнеца?", &[]);
        assert!(control.is_empty());
        assert_eq!(text, locale::text(false, answer));
    }
}

#[test]
fn only_a_whole_action_can_reach_the_confirmation_prompt() {
    for query in [
        "Хватаю топор и бью кузнеца",
        "Я краду топор.",
        "I move the cup",
        "I throw the cup at the smith",
        "[Я краду топор",
        "Я краду топор]",
        "[[Я краду топор]]",
        "[Я краду [топор]]",
        "[Я краду топор] [Двигаю стакан]",
        "Привет! [Я краду топор]",
        "[Я краду топор] Travel",
        "[Я краду топор, следуй за мной]",
        "[I take a cup and stop following me]",
        "[Хватаю топор, ты идиот]",
        "[Ты идиот!]",
        "[дурак]",
        "[Travel]",
        "[Barter]",
        "[Да]",
        "[следуй за мной]",
        "[/stop]",
        "[]",
        "[  ]",
    ] {
        let mut io = Mailbox::new(false);
        let wire = request(ID, query, &[axe(), cup()]);
        io.send("request.txt", &wire);
        io.tick();
        let response = io.read("response.txt");
        assert_eq!(
            response,
            format!(
                "{ID}\n-1\n{}\n",
                hex(locale::text(
                    false,
                    if query.contains(['[', ']']) {
                        "world.syntax"
                    } else {
                        "world.words"
                    }
                ))
            ),
            "{query}"
        );
        assert!(io.adapter.pending.is_none(), "{query}");
        io.send("approve.txt", ID);
        io.tick();
        assert_eq!(io.read("response.txt"), response, "{query}");
    }
}

#[test]
fn brackets_never_answer_a_quest_or_open_a_topic() {
    for query in [
        "[Да]",
        "Да]",
        "[1]",
        "[Travel]",
        "[Я краду топор]",
        "Хватаю топор и бью кузнеца",
    ] {
        let mut io = Mailbox::new(false);
        let wire = request(ID, query, &[axe()]) + "choice 596573\nchoice 4e6f\n";
        io.send("request.txt", &wire);
        io.tick();
        assert_eq!(
            io.read("response.txt"),
            format!(
                "{ID}\n-1\n{}\n",
                hex(locale::text(
                    false,
                    if query.contains(['[', ']']) {
                        "world.syntax"
                    } else {
                        "world.words"
                    }
                ))
            ),
            "{query}"
        );
        assert!(io.adapter.pending.is_none());
    }
}

#[test]
fn production_action_fixtures_use_brackets_and_still_require_approval() {
    for en in [false, true] {
        for (verb, uid) in [("take", "7--1"), ("throw", "8-0"), ("strike", "7--1")] {
            let input = locale::text(en, &format!("world_test.{verb}"));
            let mut io = Mailbox::new(en);
            let (_, control) = io.ask(ID, &format!("  {input}  "), &[axe(), cup()]);
            assert_eq!(control, format!("proposal.v1 {ID} {verb} {uid}"));
            io.tick();
            assert!(io.read("response.txt").contains("proposal.v1"));
            io.approve(&format!("{verb} {uid}"));
        }
    }
}

#[test]
fn threats_are_spoken_and_cannot_be_confirmed_as_attacks() {
    for (en, query) in [(false, "Я ударю тебя!"), (true, "I will hit you!")] {
        let mut io = Mailbox::new(en);
        let (text, control) = io.ask(ID, query, &[axe()]);
        assert_eq!(text, locale::text(en, "voice.refusal.unsafe"));
        assert!(control.is_empty());
        io.send("approve.txt", ID);
        io.tick();
        assert!(!io.read("response.txt").contains("action.v1"));
    }
}

#[test]
fn a_negated_throw_cannot_be_proposed_or_confirmed() {
    for query in [
        "[I grab the cup but I won't throw it at the smith]",
        "[I grab the cup but I won’t throw it at the smith]",
        "[I grab the cup and say 'throw it at the smith']",
    ] {
        let mut io = Mailbox::new(true);
        let (text, control) = io.ask(ID, query, &[cup()]);
        assert_eq!(text, locale::text(true, "world.syntax"), "{query}");
        assert!(control.is_empty());
        io.send("approve.txt", ID);
        io.tick();
        assert!(!io.read("response.txt").contains("action.v1"));
    }
}

#[test]
fn a_load_retires_confirmations_and_restores_only_that_slots_witnesses() {
    use crate::services::social::{Content, EventV1, Sense, Version};
    let mut io = Mailbox::new(false);
    io.memory.save("early").unwrap();
    io.adapter
        .world
        .social(&mut io.memory)
        .record(EventV1 {
            version: Version::V1,
            branch: "session".into(),
            key: "environment.8.hit".into(),
            time_ms: 1,
            witnesses: vec!["42-0".into()],
            content: Content::World {
                source: "openmw".into(),
                fact: json!({"kind":"impact"}).to_string(),
                sense: Sense::Sight,
                review: None,
            },
        })
        .unwrap();
    io.memory.save("late").unwrap();
    assert_eq!(
        io.ask("88-1", "Что случилось?", &[]).0,
        locale::text(false, "world.saw_impact")
    );
    assert!(io.ask(ID, ASK, &[axe()]).1.starts_with("proposal.v1"));
    io.memory.load_checkpoint(Some("early")).unwrap();
    io.adapter.reset(io.dir.path(), "h1-early").unwrap();
    io.send("approve.txt", ID);
    io.tick();
    assert!(!io.read("response.txt").contains("action.v1"));
    assert_eq!(
        io.ask("88-2", "Что случилось?", &[]).0,
        locale::text(false, "world.unknown")
    );
    io.memory.load_checkpoint(Some("late")).unwrap();
    io.adapter.reset(io.dir.path(), "h1-late").unwrap();
    assert_eq!(
        io.ask("88-3", "Что случилось?", &[]).0,
        locale::text(false, "world.saw_impact")
    );
}
