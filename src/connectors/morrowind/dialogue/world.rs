//! Only player input can propose an action. A separate native confirmation authorizes it.
use super::{Kind, Request, locale, respond_control, snapshot};
use crate::{
    connectors::morrowind::environment::{self, Intent, Plan, Receipt, Snapshot, Status, Verb},
    memory::Memory,
    replay::Result,
    services::social::{Content, EventV1, Social, Version},
};
use std::{
    path::Path,
    time::{Duration, Instant},
};

// Lua supplies ESM::FormId::toString(), while native receipts use index-file.
// A generated reference has a separate namespace and a negative file number.
fn witness_uid(instance: &str) -> Option<String> {
    let (dynamic, raw) = match instance.strip_prefix('@') {
        Some(id) => (true, id),
        None => (false, instance),
    };
    let digits = raw.strip_prefix("0x")?;
    let value = u64::from_str_radix(digits, 16).ok()?;
    if value == 0 || digits != format!("{value:x}") {
        return None;
    }
    let (index, file) = if dynamic {
        let group = i32::try_from(value >> 32).ok()?;
        (value & 0xffff_ffff, -1 - group)
    } else {
        (value & 0xff_ffff, i32::try_from(value >> 24).ok()?)
    };
    Some(format!("{index}-{file}"))
}

pub(crate) fn witness_answer(
    memory: &mut Memory,
    branch: &str,
    instance: Option<&str>,
    question: &str,
    english: bool,
) -> Result<Option<&'static str>> {
    if super::route::quoted(question)
        || question.contains(['[', ']'])
        || !locale::mentions(&locale::normalize(question), "world_query.seen")
    {
        return Ok(None);
    }
    let key = match instance.and_then(witness_uid) {
        Some(uid) => incident(&Social::new(memory, branch), &uid)?,
        None => "world.unknown",
    };
    Ok(Some(locale::text(english, key)))
}

fn incident(social: &Social<'_>, uid: &str) -> Result<&'static str> {
    use crate::services::social::{Perception, Sense};
    let observations = social.observations(uid)?;
    let mut incident = None;
    let mut answer = "world.unknown";
    for o in observations.iter().rev() {
        let Perception::Direct { sense } = o.perception else {
            continue;
        };
        let Content::World {
            source,
            fact,
            sense: recorded,
            ..
        } = &o.content
        else {
            continue;
        };
        if sense != *recorded || source != "openmw" || !o.event.key.starts_with("environment.") {
            continue;
        }
        let Some((id, _)) = o.event.key.rsplit_once('.') else {
            continue;
        };
        if *incident.get_or_insert(id) != id {
            break;
        }
        let fact: serde_json::Value = serde_json::from_str(fact)?;
        match (sense, fact["kind"].as_str()) {
            (Sense::Sight, Some("impact")) => return Ok("world.saw_impact"),
            (Sense::Sight, Some("item_handled")) => answer = "world.saw_handling",
            (Sense::Sound, Some("noise")) if answer == "world.unknown" => answer = "world.heard",
            _ => {}
        }
    }
    Ok(answer)
}

enum Decision {
    Say(&'static str),
    Insult,
    Recall,
    Locate,
    Act(Verb),
}

// Mentioning a verb anywhere in a warning is not an instruction. Require a
// direct step at the start, even in bracketed descriptions of the scene.
pub(super) fn player_action(words: &str) -> bool {
    let action = locale::terms("world_intent.player")
        .find_map(|s| words.strip_prefix(s)?.strip_prefix(' '))
        .unwrap_or(words);
    ["take", "move", "throw", "strike"].iter().any(|kind| {
        locale::terms(&format!("world_intent.{kind}")).any(|term| {
            if let Some(stem) = term.strip_suffix('*') {
                action.starts_with(stem)
            } else {
                action
                    .strip_prefix(term)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
            }
        })
    })
}

// Keep speech and physical input separate before normalization strips brackets.
// Any malformed bracket anywhere consumes the whole line locally.
fn classify(request: &Request) -> Option<Decision> {
    if request.kind != Kind::Ask {
        return None;
    }
    let raw = request.query.trim();
    let choice = request.actions.iter().any(|a| a.kind == "choice");
    let marked = raw.contains(['[', ']']);
    if marked {
        let body = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']'));
        if choice
            || body.is_none_or(|s| {
                s.trim().is_empty() || s.contains(['[', ']', '\n', '\r']) || super::route::quoted(s)
            })
        {
            return Some(Decision::Say("world.syntax"));
        }
    }
    let q = locale::normalize(raw);
    let matches = |word: &str| locale::mentions(&q, &format!("world_intent.{word}"));
    let strike = matches("strike");
    let throw = matches("throw");
    let take = matches("take");
    let moving = matches("move");
    let named = locale::keys("world_noun.").any(|k| locale::mentions(&q, k));
    let physical = take || throw || strike || moving;
    if !marked {
        if super::route::quoted(raw) {
            return None;
        }
        if choice {
            return player_action(&q).then_some(Decision::Say("world.words"));
        }
        if locale::mentions(&q, "world_query.seen") {
            return Some(Decision::Recall);
        }
        if locale::mentions(&q, "skeptic.report") {
            return None;
        }
        if named && locale::mentions(&q, "world_query.where") {
            return Some(Decision::Locate);
        }
        if take && !named && !strike && !throw && !moving && locale::mentions(&q, "intent.travel") {
            return None;
        }
        if matches("question") || raw.contains('?') {
            return (named && physical).then_some(Decision::Say("world.uncertain"));
        }
        if locale::mentions(&q, "intent.negative") || matches("uncertain") {
            return physical.then_some(Decision::Say("world.uncertain"));
        }
        if player_action(&q) {
            return Some(Decision::Say("world.words"));
        }
        if physical {
            return Some(Decision::Say("voice.refusal.need_details"));
        }
        if locale::terms("world_intent.insult").any(|phrase| q == phrase) {
            return Some(Decision::Insult);
        }
        return None;
    }

    if !player_action(&q)
        || !physical
        || raw.contains(['?', '？'])
        || matches("question")
        || matches("uncertain")
        || locale::mentions(&q, "intent.negative")
        || locale::mentions(&q, "skeptic.report")
        || locale::mentions(&q, "skeptic.theft_report")
        || matches("insult")
        || [
            "voice.command.follow",
            "voice.command.stop",
            "intent.travel",
            "intent.barter",
        ]
        .iter()
        .any(|key| locale::mentions(&q, key))
    {
        return Some(Decision::Say("world.syntax"));
    }
    if [strike, throw, moving].into_iter().filter(|v| *v).count() > 1 {
        return Some(Decision::Say("world.unclear"));
    }
    Some(Decision::Act(if strike {
        Verb::Strike
    } else if throw {
        Verb::Throw
    } else if moving {
        Verb::Move
    } else {
        Verb::Take
    }))
}

pub(super) fn effort(r: &Request) -> Option<&'static str> {
    match classify(r)? {
        Decision::Act(Verb::Take) => Some("theft_or_pickup"),
        Decision::Act(verb) => Some(verb.as_str()),
        _ => None,
    }
}

fn locate(request: &Request) -> std::result::Result<&environment::Item, &'static str> {
    let q = locale::normalize(&request.query);
    let noun = locale::keys("world_noun.")
        .filter(|k| locale::mentions(&q, k))
        .collect::<Vec<_>>();
    if noun.len() > 1 {
        return Err("world.unclear");
    }
    let missing = if noun.first() == Some(&"world_noun.axe") {
        "world.missing_axe"
    } else {
        "world.missing"
    };
    let scene = request.scene.as_ref().ok_or("world.denied")?;
    let mut candidates = scene
        .items
        .iter()
        .filter(|item| {
            let name = locale::normalize(&item.name);
            let id = locale::normalize(&item.record_id);
            (!name.is_empty() && format!(" {q} ").contains(&format!(" {name} ")))
                || noun
                    .iter()
                    .any(|key| locale::mentions(&name, key) || locale::mentions(&id, key))
        })
        .collect::<Vec<_>>();
    if candidates.len() > 1 {
        let exact: Vec<_> = candidates
            .iter()
            .copied()
            .filter(|i| {
                !i.name.is_empty()
                    && format!(" {q} ").contains(&format!(" {} ", locale::normalize(&i.name)))
            })
            .collect();
        if exact.len() != 1 {
            return Err("world.duplicate");
        }
        candidates = exact;
    }
    let item = candidates.first().ok_or(missing)?;
    if item.name.contains(['#', '\n', '\r']) || item.name.trim().is_empty() {
        return Err("world.denied");
    }
    Ok(*item)
}

// A throw or strike in the dialogue adapter can only target the current NPC.
// The open window alone is not evidence that the player meant to hit them.
fn addressed_target(request: &Request, scene: &Snapshot) -> bool {
    let words = locale::normalize(&request.query);
    let actor = scene.target.record_id.to_lowercase().replace(' ', "_");
    if locale::mentions(&words, "skeptic.other_target") {
        return false;
    }
    let named = |id: &str| {
        super::mentions_npc(id, "", &words)
            || locale::mentions(&words, &format!("alias.{id}"))
            || locale::mentions(&words, &format!("skeptic.target.{id}"))
    };
    if locale::keys("name.")
        .filter_map(|k| k.strip_prefix("name."))
        .any(|id| id != actor && named(id))
    {
        return false;
    }
    if locale::mentions(&words, "skeptic.smith") {
        return request.profession.as_deref().map_or_else(
            || locale::terms("skeptic.smith_records").any(|id| id == actor),
            |id| id.eq_ignore_ascii_case("smith"),
        );
    }
    named(&actor)
        || super::mentions_npc(&actor, &request.npc, &words)
        || locale::mentions(&words, "skeptic.direct_target")
}

fn resolve(
    request: &Request,
    verb: Verb,
    grade: i16,
    roll: u8,
) -> std::result::Result<(Plan, String), &'static str> {
    let item = locate(request)?;
    let scene = request.scene.as_ref().ok_or("world.denied")?;
    if matches!(verb, Verb::Throw | Verb::Strike) && !addressed_target(request, scene) {
        return Err("world.target_unclear");
    }
    let intent = Intent {
        uid: item.uid.clone(),
        verb,
    };
    let plan = environment::plan(scene, intent).map_err(|_| "world.denied")?;
    {
        // Only check preparation. We know the reach, load and (sometimes)
        // planning ability, not the native combat or detection rolls.
        let distance = |position: [f64; 3]| {
            scene
                .player
                .into_iter()
                .zip(position)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>()
                .sqrt()
        };
        let planning = request
            .state
            .as_ref()
            .map_or(0, |s| (s.player.intelligence.clamp(0, 100) - 50) / 5);
        let reach = (distance(item.position) / 12.) as i16;
        let load = item.weight.min(15.) as i16;
        let aim = match verb {
            Verb::Throw => (distance(scene.target.position) / 70.) as i16,
            Verb::Strike => (distance(scene.target.position) / 14.) as i16,
            Verb::Move | Verb::Take => 0,
        };
        let base = (65 + planning - reach - load - aim).clamp(20, 80);
        if !crate::connectors::morrowind::quality::resolve(base, grade, roll).success {
            return Err("check.failed");
        }
    }
    Ok((plan, item.name.clone()))
}

struct Offer {
    request: String,
    started: Instant,
    scene: Snapshot,
    plan: Plan,
    issued: bool,
}
#[derive(Default)]
pub(super) struct World {
    offer: Option<Offer>,
    pub(super) branch: Option<String>,
    start: Option<Instant>,
}

impl World {
    fn time(&mut self) -> u64 {
        self.start
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_millis() as u64
    }
    fn branch(&self) -> &str {
        self.branch.as_deref().unwrap_or("session")
    }

    pub(super) fn social<'a>(&self, memory: &'a mut Memory) -> Social<'a> {
        Social::new(memory, self.branch())
    }

    pub(super) fn observe(&mut self, r: &Request, memory: &mut Memory) -> Result<i16> {
        let Some(state) = &r.state else { return Ok(0) };
        if r.kind != Kind::Ask {
            return Ok(0);
        }
        let actor = r
            .scene
            .as_ref()
            .map(|s| &s.target.uid)
            .or(r.instance.as_ref())
            .unwrap_or(&state.actor);
        let now = self.time();
        let mut social = self.social(memory);
        let authority = locale::mentions(&locale::normalize(&r.query), "social_intent.authority")
            .then(|| "unspecified".to_string());
        social.record(EventV1 {
            version: Version::V1,
            branch: self.branch().into(),
            key: r.id.clone(),
            time_ms: now,
            witnesses: vec![actor.clone()],
            content: Content::Said {
                speaker: "player".into(),
                text: r.query.clone(),
                authority,
            },
        })?;
        Ok(social.trust(actor, "player")?)
    }
    fn recall(&self, r: &Request, memory: &mut Memory) -> Result<&'static str> {
        let Some(scene) = r.scene.as_ref() else {
            return Ok("world.unknown");
        };
        incident(&self.social(memory), &scene.target.uid)
    }

    #[allow(dead_code)]
    pub(super) fn receive(
        &mut self,
        r: &mut Request,
        dir: &Path,
        en: bool,
        memory: &mut Memory,
    ) -> Result<bool> {
        self.receive_graded(r, dir, en, memory, 0, 1)
    }

    pub(super) fn receive_graded(
        &mut self,
        r: &mut Request,
        dir: &Path,
        en: bool,
        memory: &mut Memory,
        grade: i16,
        roll: u8,
    ) -> Result<bool> {
        if self.offer.as_ref().is_some_and(|o| !o.issued) {
            self.offer = None;
        }
        let Some(decision) = classify(r) else {
            return Ok(false);
        };
        let line = |key| locale::text(en, key);
        let reply =
            |message: &str, control: &str| respond_control(dir, &r.id, None, message, control);
        match decision {
            Decision::Recall => reply(line(self.recall(r, memory)?), "")?,
            Decision::Locate => {
                let key = match locate(r) {
                    Ok(item)
                        if !item.owner.is_empty()
                            && r.scene.as_ref().is_some_and(|s| {
                                s.target.record_id.eq_ignore_ascii_case(&item.owner)
                            }) =>
                    {
                        "world.owned"
                    }
                    Ok(item) if !item.allowed => "world.other_owner",
                    Ok(_) => "world.nearby",
                    Err("world.duplicate") => "world.duplicate",
                    Err(_) => "world.not_visible",
                };
                reply(line(key), "")?
            }
            Decision::Say(key) => reply(line(key), "")?,
            Decision::Insult => reply(
                line("world.insult"),
                if r.state.is_some() { "insult.v1" } else { "" },
            )?,
            Decision::Act(verb) => {
                if self.offer.is_some() {
                    reply(line("world.denied"), "")?;
                    return Ok(true);
                }
                match resolve(r, verb, grade, roll) {
                    Err(reason) => reply(line(reason), "")?,
                    Ok((plan, name)) => {
                        let input = plan.call().input;
                        let mut prompt = format!(
                            "{} · {name}",
                            locale::text(en, &format!("environment.{}", verb.as_str()))
                        );
                        if input["theft"] == true {
                            prompt.push(' ');
                            prompt.push_str(line("world.theft"));
                        }
                        if matches!(verb, Verb::Strike | Verb::Throw) {
                            prompt.push_str(&format!(" → {}. {}", r.npc, line("world.harm")));
                        }
                        let request = snapshot(&dir.join("request.txt"))?;
                        if request.lines().next() != Some(r.id.as_str()) {
                            return Ok(true);
                        }
                        let scene = r.scene.take().unwrap();
                        let control = format!(
                            "proposal.v1 {} {} {}",
                            r.id,
                            verb.as_str(),
                            input["uid"].as_str().unwrap()
                        );
                        reply(&prompt, &control)?;
                        self.offer = Some(Offer {
                            request,
                            started: Instant::now(),
                            scene,
                            plan,
                            issued: false,
                        });
                    }
                }
            }
        }
        Ok(true)
    }
    pub(super) fn poll(&mut self, dir: &Path, en: bool, memory: &mut Memory) -> Result<()> {
        let Some(offer) = &mut self.offer else {
            return Ok(());
        };
        if offer.started.elapsed() >= Duration::from_secs(15) {
            self.offer = None;
            return Ok(());
        }
        if !offer.issued {
            if snapshot(&dir.join("approve.txt"))?.trim() != offer.scene.id {
                return Ok(());
            }
            if snapshot(&dir.join("request.txt"))? != offer.request {
                self.offer = None;
                return Ok(());
            }
            let mut scope = offer.plan.scope();
            scope.approve(&offer.plan.call());
            let command = offer.plan.issue(&offer.scene, &scope)?;
            offer.issued = true;
            respond_control(dir, &offer.scene.id, None, "", &command)?;
            return Ok(());
        }
        let Ok(report) = Receipt::parse(&snapshot(&dir.join("world-result.txt"))?) else {
            return Ok(());
        };
        if report.id != offer.scene.id {
            return Ok(());
        }
        let result = offer.plan.verify(&report);
        self.offer = None;
        let key = match result {
            Ok(confirmed) => {
                let now = self.time();
                confirmed.record(&mut self.social(memory), self.branch(), now)?;
                println!(
                    "world verified status={:?} theft={} damage={} killed={}",
                    confirmed.status, confirmed.theft, confirmed.damage, confirmed.killed
                );
                match confirmed.status {
                    Status::Taken if report.verb == Verb::Strike => "world.partial",
                    Status::Taken => "world.taken",
                    Status::Moved => "world.moved",
                    Status::Hit if confirmed.killed => "world.dead",
                    Status::Hit => "world.hit",
                    Status::Miss => "world.miss",
                    Status::Denied => "world.denied",
                }
            }
            Err(crate::services::tools::Error::Denied) => "world.denied",
            Err(_) => "world.unverified",
        };
        use std::fmt::Write;
        let mut feedback = format!("{}\n", report.id);
        for b in locale::text(en, key).as_bytes() {
            write!(feedback, "{b:02x}").unwrap();
        }
        feedback.push('\n');
        crate::ipc::publish(&dir.join("world-feedback.txt"), feedback.as_bytes())?;
        Ok(())
    }
}

#[cfg(test)]
mod report_tests {
    use super::super::tests::request;
    use super::*;

    #[test]
    fn quality_gates_proposal_only_after_world_validation() {
        let mut r = request("ask", "[I steal the cup.]", &[]);
        r.scene=Some(Snapshot::parse(&serde_json::json!({
            "version":"v1","id":r.id,"cell":"shop","player":[0,0,0],
            "target":{"uid":"42-0","recordId":"darvame hleran","position":[130,0,0],"hp":10},
            "items":[{"uid":"8-0","recordId":"misc_com_wood_cup_01","name":"Cup",
            "position":[42,3,51],"owner":"darvame hleran","allowed":false,"weight":0.5,
            "canTake":true,"canThrow":true}]
        }).to_string()).unwrap());
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("request.txt"), format!("{}\n", r.id)).unwrap();
        let mut world = World::default();
        let mut memory = Memory::open(":memory:").unwrap();
        assert!(
            world
                .receive_graded(&mut r, dir.path(), true, &mut memory, -5, 1)
                .unwrap()
        );
        assert!(r.scene.is_some() && world.offer.is_none());
        let response = || std::fs::read_to_string(dir.path().join("response.txt")).unwrap();
        assert!(!response().contains("proposal.v1"));
        assert_eq!(
            super::super::decode(response().lines().nth(2).unwrap(), 2048).unwrap(),
            locale::text(true, "check.failed")
        );
        r.scene.as_mut().unwrap().items[0].can_take = false;
        assert!(matches!(resolve(&r, Verb::Take, 5, 1), Err("world.denied")));
        r.scene.as_mut().unwrap().items[0].can_take = true;
        assert!(
            world
                .receive_graded(&mut r, dir.path(), true, &mut memory, 5, 100)
                .unwrap()
        );
        assert!(response().contains("proposal.v1 123-1 take 8-0"));
        assert!(!world.offer.unwrap().issued);
    }

    #[test]
    fn reported_theft_and_violence_are_not_player_commands() {
        for phrase in [
            "A thief is stealing your cup.",
            "A burglar steals the cup.",
            "[A thief is stealing your cup]",
            "The guard grabs the axe and strikes the smith.",
            "Вор смог украсть стакан.",
            "Разбойник ударил кузнеца топором.",
            "Я видел, как вор пытался украсть стакан.",
        ] {
            assert!(
                !matches!(
                    classify(&request("ask", phrase, &[])),
                    Some(Decision::Act(_))
                ),
                "{phrase}"
            );
        }
        for phrase in [
            "[Я краду стакан.]",
            "[I steal the cup.]",
            "[I grab the cup]",
            "[Беру стакан]",
        ] {
            assert!(
                matches!(
                    classify(&request("ask", phrase, &[])),
                    Some(Decision::Act(Verb::Take))
                ),
                "{phrase}"
            );
        }
    }
}

#[cfg(test)]
mod witness_identity_tests {
    use super::*;
    #[test]
    fn asking_a_guard_in_either_language_selects_only_the_named_actor() {
        for input in [
            "Стражник Хлаалу, что здесь случилось?",
            "Hlaalu Guard, what happened?",
        ] {
            assert!(super::super::mentions_npc(
                "hlaalu guard",
                "Hlaalu Guard",
                input
            ));
            assert!(!super::super::mentions_npc("meldor", "Meldor", input));
            assert!(locale::mentions(
                &locale::normalize(input),
                "world_query.seen"
            ));
        }
    }

    #[test]
    fn lua_form_ids_map_to_distinct_native_witnesses() {
        for (lua, native) in [
            ("0x105ef89", "389001-1"),
            ("0x100a2f8", "41720-1"),
            ("0x1", "1-0"),
            ("@0x1", "1--1"),
            ("@0x100000001", "1--2"),
            ("0x100000001", "1-256"),
            ("@0x16", "22--1"),
        ] {
            assert_eq!(witness_uid(lua).as_deref(), Some(native));
        }
        for bad in [
            "",
            "0x0",
            "@0x0",
            "0x01",
            "0X1",
            "0xA",
            "0x+1",
            "0x-1",
            "0x80000000000000",
            "@0x8000000000000000",
            "389001-1",
            "0x10000000000000000",
        ] {
            assert!(witness_uid(bad).is_none(), "{bad}");
        }
    }
}
