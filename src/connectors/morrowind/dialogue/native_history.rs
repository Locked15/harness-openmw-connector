//! Native acknowledgements travel with the next request, including previews.
//! An answer sent to the mailbox is only a candidate, never proof of display.
use super::{Memory, Request, Result, Settings, decode, valid_id};

#[derive(Default)]
pub(super) struct History {
    highest: u64,
    active: Option<Session>,
}

struct Session {
    epoch: u64,
    key: String,
    pending: Option<Published>,
    // The UI can repeat the same snapshot with every hover. Never replay it.
    validated_export: Option<String>,
    observations: Option<super::witness::Observations>,
    field: bool,
}

struct Published {
    id: String,
    question: String,
    reply: String,
}

struct Identity {
    sequence: u64,
    instance: String,
}

impl Identity {
    fn parse(value: &str) -> Option<Self> {
        let (serial, hex) = value.split_once(':')?;
        let sequence = serial.parse::<u64>().ok()?;
        if sequence == 0
            || sequence.to_string() != serial
            || hex.bytes().any(|b| b.is_ascii_uppercase())
        {
            return None;
        }
        let instance = decode(hex, 128)?;
        if instance.trim().is_empty() || instance.chars().any(char::is_control) {
            return None;
        }
        Some(Self { sequence, instance })
    }
}

struct Envelope<'a> {
    request: Request,
    settings: Option<Settings>,
    identity: Option<Identity>,
    receipt: Option<&'a str>,
    export: Option<String>,
}

// Decode the whole batch before committing even the first pair to memory.
fn saved_turns(payload: &str) -> Option<Vec<(String, String)>> {
    let field = |hex: &str, limit| {
        if hex.bytes().any(|b| b.is_ascii_uppercase()) {
            return None;
        }
        decode(hex, limit).filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
    };
    let mut turns = Vec::new();
    let mut bytes = 0;
    if !payload.is_empty() {
        for pair in payload.split(';') {
            if turns.len() == 6 {
                return None;
            }
            let (q, a) = pair.split_once(',')?;
            let (question, answer) = (field(q, 4096)?, field(a, 2048)?);
            bytes += question.len() + answer.len();
            if bytes > 6144 {
                return None;
            }
            turns.push((question, answer));
        }
    }
    Some(turns)
}

fn parse(body: &str) -> Option<Envelope<'_>> {
    let Some((before, hex)) = body.rsplit_once("\noptions.v1 ") else {
        return Some(Envelope {
            request: Request::parse(body)?,
            settings: None,
            identity: None,
            receipt: None,
            export: None,
        });
    };
    let raw = decode(hex.strip_suffix('\n').unwrap_or(hex), 16000)?;
    let (raw, observations) = match raw.split('|').count() {
        23 => {
            let (prefix, last) = raw.rsplit_once('|')?;
            let scope = prefix.split('|').nth(19)?;
            (
                prefix,
                Some(super::witness::Observations::parse(scope, last)?),
            )
        }
        _ => (raw.as_str(), None),
    };
    let (raw, saved) = match raw.split('|').count() {
        22 => {
            let (base, last) = raw.rsplit_once('|')?;
            (base, Some(last))
        }
        0..=21 => (raw, None),
        _ => return None,
    };
    if raw.len() > 2700 {
        return None;
    }
    let (raw, details) = if raw.split('|').count() == 21 {
        let (raw, last) = raw.rsplit_once('|')?;
        (raw, (!last.is_empty() || saved.is_none()).then_some(last))
    } else {
        (raw, None)
    };
    let (base, identity, export) = if raw.split('|').count() == 20 {
        let (base, field) = raw.rsplit_once('|')?;
        let identity = Identity::parse(field)?;
        let payload = match saved {
            Some(data) => Some(
                data.strip_prefix("v1:")?
                    .strip_prefix(field)?
                    .strip_prefix(':')?
                    .to_owned(),
            ),
            None => None,
        };
        (base, Some(identity), payload)
    } else {
        (raw, None, None)
    };
    let mut settings = Settings::parse(base)?;
    settings.observations = observations;
    let (rows, receipt) = if let Some((rows, id)) = before.rsplit_once("\nreceipt.v1 ") {
        if identity.is_none() || !valid_id(id) {
            return None;
        }
        (rows, Some(id))
    } else {
        (before, None)
    };
    // Preserve the last newline even with an empty context and no topic rows.
    let raw_request = &body[..rows.len() + 1];
    let (ticket, tail) = raw_request.split_once('\n')?;
    let mut request = if let Some(fields) = tail.strip_prefix("field\n") {
        // Field exchanges carry no native buttons. The scope comes solely
        // from the active actor and must not reuse a dialogue receipt.
        let parsed = Request::parse(&format!("{ticket}\nask\n{fields}"))?;
        if receipt.is_some()
            || identity.is_none()
            || fields.lines().count() != 4
            || !parsed.actions.is_empty()
            || parsed.query.len() > 1024
            || parsed.query.chars().any(char::is_control)
            || !parsed.context.is_empty()
        {
            return None;
        }
        settings.field = true;
        parsed
    } else {
        Request::parse(raw_request)?
    };
    if let Some(details) = details {
        let mut parts = details.split(',');
        let mut field = || decode(parts.next()?, 128).filter(|s| !s.chars().any(char::is_control));
        // Keep parsing the existing wire format. A class ID may reveal a
        // covert occupation. Neither the character nor the GM needs it.
        let (cell, _class, race) = (field()?, field()?, field()?);
        settings.axes = Some(match parts.next()? {
            "0" => 0,
            "1" => 1,
            "2" => 2,
            _ => return None,
        });
        let gear = parts.next()?;
        if parts.next().is_some() || gear.len() > 1250 {
            return None;
        }
        settings.outfit = (!gear.is_empty()).then(|| gear.to_owned());
        request.context = serde_json::json!({"location":cell,"race":race}).to_string();
    }
    if let Some(identity) = &identity {
        if request
            .instance
            .as_ref()
            .is_some_and(|id| id != &identity.instance)
        {
            return None;
        }
        request.instance = Some(identity.instance.clone());
    }
    Some(Envelope {
        request,
        settings: Some(settings),
        identity,
        receipt,
        export,
    })
}

impl History {
    pub(super) fn clear(&mut self) {
        // Retired sequences cannot be resurrected by a late request.
        self.active = None;
    }

    pub(super) fn begin(
        &mut self,
        body: &str,
        memory: &mut Memory,
    ) -> Result<Option<(Request, Option<Settings>)>> {
        let Some(input) = parse(body) else {
            self.clear();
            return Ok(None);
        };
        if let Some(identity) = input.identity {
            // GameSession sequence is independent of the save slot. Native
            // conversations have their own namespace, even for the same object.
            let key = format!("\u{1e}native:{}:{}", identity.sequence, identity.instance);
            let field = input.settings.as_ref().is_some_and(|s| s.field);
            let observations = input.settings.as_ref().and_then(|s| s.observations.clone());
            if identity.sequence <= self.highest
                && (field || self.active.as_ref().is_some_and(|s| s.field))
            {
                return Ok(None);
            }
            if identity.sequence <= self.highest
                && observations.is_some()
                && !self.active.as_ref().is_some_and(|session| {
                    session.key == key
                        && session.epoch == memory.epoch()
                        && session.observations == observations
                })
            {
                return Ok(None);
            }
            let mut turns = Vec::new();
            if let Some(payload) = input.export.as_deref()
                && !self
                    .active
                    .as_ref()
                    .is_some_and(|s| s.key == key && s.validated_export.as_deref() == Some(payload))
            {
                let Some(decoded) = saved_turns(payload) else {
                    self.clear();
                    return Ok(None);
                };
                turns = decoded;
            }
            if identity.sequence > self.highest {
                self.highest = identity.sequence;
                self.clear();
                for (question, reply) in turns {
                    memory.remember_turn(&key, &question, &reply)?;
                }
                self.active = Some(Session {
                    key,
                    epoch: memory.epoch(),
                    pending: None,
                    validated_export: input.export,
                    observations,
                    field,
                });
            } else if let Some(active) = self.active.as_mut() {
                if active.key != key || active.epoch != memory.epoch() {
                    self.clear();
                } else {
                    // A changed export cannot authorize a live answer; only
                    // the UI receipt for this exact publication can do so.
                    active.validated_export = input.export;
                    if let Some(published) = active.pending.take()
                        && input.receipt == Some(published.id.as_str())
                    {
                        memory.remember_turn(&active.key, &published.question, &published.reply)?;
                    }
                }
            }
        } else {
            self.clear();
        }
        Ok(Some((input.request, input.settings)))
    }

    pub(super) fn recent(&self, memory: &Memory) -> Result<Vec<(String, String)>> {
        if let Some(active) = &self.active
            && active.epoch == memory.epoch()
        {
            return Ok(memory.recent_turns(&active.key)?);
        }
        Ok(Vec::new())
    }

    pub(super) fn published(&mut self, request: &Request, reply: &str) {
        if let Some(active) = &mut self.active {
            active.pending = Some(Published {
                id: request.id.clone(),
                question: request.query.clone(),
                reply: reply.to_owned(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Adapter, Provider, snapshot};
    use super::*;
    use crate::{providers::Profile, replay::PROFILE};
    use std::{
        fmt::Write as _,
        fs,
        time::{Duration, Instant},
    };

    fn hex(value: &str) -> String {
        let mut s = String::new();
        for b in value.bytes() {
            write!(s, "{b:02x}").unwrap();
        }
        s
    }

    fn wire(id: u64, kind: &str, question: &str, scope: &str, ack: Option<u64>) -> String {
        let config = "offline||en||||||||||||||35,40,0,50|0|".to_owned();
        let fields = if scope.is_empty() {
            config
        } else {
            format!("{config}|{scope}")
        };
        let receipt = ack.map_or_else(String::new, |id| format!("receipt.v1 {id}\n"));
        format!(
            "{id}\n{kind}\n{}\n{}\n\n\ntopic {}\n{receipt}options.v1 {}\n",
            hex("Hlaalu Guard"),
            hex(question),
            hex("Services"),
            hex(&fields)
        )
    }

    fn saved(scope: &str, pairs: &[(&str, &str)]) -> String {
        let payload = pairs
            .iter()
            .map(|(q, a)| format!("{},{}", hex(q), hex(a)))
            .collect::<Vec<_>>()
            .join(";");
        format!("{scope}||v1:{scope}:{payload}")
    }

    #[test]
    fn observations_are_frozen_across_one_conversation_and_retired_on_reload() -> Result<()> {
        let mut history = History::default();
        let mut memory = Memory::open(":memory:")?;
        let frame = |id, serial, what| {
            wire(
                id,
                "ask",
                "What did you see?",
                &format!(
                    "{}|w1:{serial}:31:{what}",
                    saved(&format!("{serial}:31"), &[])
                ),
                None,
            )
        };
        let first = frame(1, 1, "1,hit,heard");
        let (_, prefs) = history.begin(&first, &mut memory)?.unwrap();
        assert_eq!(
            prefs.unwrap().observations.unwrap().context(true),
            [super::super::locale::text(true, "evidence.heard")]
        );
        assert!(
            history
                .begin(&frame(2, 1, "1,hit,seen"), &mut memory)?
                .is_none()
        );
        assert!(history.begin(&frame(3, 2, ""), &mut memory)?.is_some());
        assert!(history.begin(&first, &mut memory)?.is_none());
        Ok(())
    }

    #[test]
    fn direct_observations_never_call_a_model_or_dispatch_an_action() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let mut adapter = Adapter::new(Provider::new(Profile::parse(PROFILE)?, false)?, true, None);
        adapter.library = true;
        let mut memory = Memory::open(":memory:")?;
        for (i, (fact, question, en, key)) in [
            (
                "1,hit,seen",
                "Call me Rain. Did you see the fight?",
                true,
                "evidence.seen",
            ),
            ("1,hit,heard", "Кто нанёс удар?", false, "evidence.heard"),
            ("", "Who struck the blow?", true, "evidence.unknown"),
            (
                "1,hit,glimpse",
                "Did you see the fight?",
                true,
                "evidence.glimpse",
            ),
            ("1,take,seen", "Who stole it?", true, "evidence.pickup"),
            ("1,hit,victim", "Who hit you?", true, "evidence.victim"),
            ("1,hit,hurt", "Кто тебя ударил?", false, "evidence.hurt"),
        ]
        .into_iter()
        .enumerate()
        {
            let id = i as u64 + 1;
            let scope = format!("{id}:31");
            let payload = format!("{}|w1:{scope}:{fact}", saved(&scope, &[]));
            fs::write(
                dir.join("request.txt"),
                wire(id, "ask", question, &payload, None),
            )?;
            adapter.poll(dir, &mut memory)?;
            assert!(adapter.pending.is_none());
            let response = snapshot(&dir.join("response.txt"))?;
            let mut rows = response.lines();
            assert_eq!(rows.next().unwrap(), id.to_string());
            assert_eq!(rows.next(), Some("-1"));
            assert_eq!(
                decode(rows.next().unwrap(), 2048).unwrap(),
                super::super::locale::text(en, key)
            );
            assert!(rows.all(|row| row.is_empty()));
        }
        Ok(())
    }

    #[test]
    fn field_exchange_is_actor_bound_once_and_never_selects_an_index() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let mut adapter = Adapter::new(Provider::new(Profile::parse(PROFILE)?, false)?, true, None);
        adapter.library = true;
        let mut memory = Memory::open(":memory:")?;
        let message = |id, scope, q| {
            wire(id, "field", q, scope, None).replace(&format!("topic {}\n", hex("Services")), "")
        };
        let body = message(7, "1:31", "Show me your wares.");
        assert!(super::parse(&body).unwrap().settings.unwrap().field);
        assert!(super::parse(&message(8, "", "Show me your wares.")).is_none());
        assert!(super::parse(&wire(8, "field", "Travel", "2:31", None)).is_none());
        assert!(super::parse(&body.replace("options.v1", "receipt.v1 1\noptions.v1")).is_none());
        fs::write(dir.join("request.txt"), &body)?;
        adapter.poll_snapshot(dir, &mut memory, body, super::super::respond_control)?;
        assert!(adapter.pending.is_none());
        let reply = snapshot(&dir.join("response.txt"))?;
        assert!(reply.starts_with("7\n-1\n"));
        assert!(reply.ends_with("result.v1 offer barter\n"), "{reply}");
        assert!(
            adapter
                .native_history
                .begin(&message(8, "1:31", "Hello."), &mut memory)?
                .is_none()
        );
        assert!(
            adapter
                .native_history
                .begin(&message(9, "2:31", "Hello."), &mut memory)?
                .is_some()
        );
        Ok(())
    }

    #[test]
    fn reloading_the_same_actor_imports_only_the_selected_save() -> Result<()> {
        let mut history = History::default();
        let mut memory = Memory::open(":memory:")?;
        memory.save("harbor")?;
        memory.save("market")?;
        for (sequence, slot, answer) in [
            (1, "harbor", "На пристани."),
            (2, "market", "На рынке."),
            (3, "harbor", "На пристани."),
        ] {
            memory.load_checkpoint(Some(slot))?;
            let scope = saved(&format!("{sequence}:30783130"), &[("Где мы?", answer)]);
            let body = wire(
                sequence,
                "ask",
                "What did you say?",
                &scope,
                Some(sequence - 1),
            );
            let (request, _) = history.begin(&body, &mut memory)?.unwrap();
            assert_eq!(
                history.recent(&memory)?,
                [("Где мы?".into(), answer.into())]
            );
            history.published(&request, "Unconfirmed answer from the previous load");
        }
        let other = saved("4:30783131", &[]);
        let (request, _) = history
            .begin(&wire(4, "ask", "Hello", &other, Some(3)), &mut memory)?
            .unwrap();
        assert_eq!(request.npc, "Hlaalu Guard");
        assert!(history.recent(&memory)?.is_empty());
        Ok(())
    }

    #[test]
    fn preview_can_seed_history_but_only_a_receipt_can_extend_it() -> Result<()> {
        let mut history = History::default();
        let mut memory = Memory::open(":memory:")?;
        let scope = saved("1:31", &[("First", "One"), ("Second", "Two")]);
        let with_details = scope.replace("||", "|61,62,63,0,-|");
        let (_, prefs) = history
            .begin(
                &wire(1, "preview", "Services", &with_details, None),
                &mut memory,
            )?
            .unwrap();
        assert_eq!(prefs.unwrap().outfit.as_deref(), Some("-"));
        let (ask, _) = history
            .begin(&wire(2, "ask", "Third", &scope, None), &mut memory)?
            .unwrap();
        assert_eq!(history.recent(&memory)?.len(), 2);
        history.published(&ask, "Three");
        let updated = saved("1:31", &[("Third", "Three")]);
        history.begin(
            &wire(3, "click", "Services", &updated, Some(2)),
            &mut memory,
        )?;
        history.begin(&wire(4, "ask", "Next", &updated, Some(2)), &mut memory)?;
        assert_eq!(
            history.recent(&memory)?,
            [
                ("First".into(), "One".into()),
                ("Second".into(), "Two".into()),
                ("Third".into(), "Three".into())
            ]
        );
        let late = saved("1:31", &[("Unconfirmed", "Never shown")]);
        history.begin(&wire(5, "ask", "Next", &late, None), &mut memory)?;
        assert_eq!(history.recent(&memory)?.len(), 3);
        Ok(())
    }

    #[test]
    fn corrupt_exports_are_rejected_as_a_whole() -> Result<()> {
        let mut history = History::default();
        let mut memory = Memory::open(":memory:")?;
        for export in [
            "",
            "v2:1:31:",
            "v1:2:31:61,62",
            "v1:1:32:61,62",
            "v1:1:3131:61,62",
            "v1:1:31:,61",
            "v1:1:31:61,",
            "v1:1:31:61,62;",
            "v1:1:31:61,62;;61,62",
            "v1:1:31:61,62,63",
            "v1:1:31:61,62;61",
            "v1:1:31:61,62;61,ff",
            "v1:1:31:61,6A",
            "v1:1:31:6,62",
            "v1:1:31:00,62",
            "v1:1:31:c285,62",
            "v1:1:31:61,0a",
            "v1:1:31:61,62|",
        ] {
            let body = wire(1, "ask", "Hello", &format!("1:31||{export}"), None);
            assert!(history.begin(&body, &mut memory)?.is_none(), "{export}");
        }
        assert!(memory.recent_turns("\u{1e}native:1:1")?.is_empty());
        assert!(
            history
                .begin(
                    &wire(2, "ask", "Hello", &saved("1:31", &[]), None),
                    &mut memory
                )?
                .is_some()
        );
        Ok(())
    }

    #[test]
    fn export_limits_count_decoded_bytes_not_characters() -> Result<()> {
        let large = "я".repeat(2048);
        let answer = "🪶".repeat(512);
        for (pairs, valid) in [
            (vec![("q", "a"); 6], true),
            (vec![("q", "a"); 7], false),
            (vec![(large.as_str(), answer.as_str())], true),
            (vec![(large.as_str(), answer.as_str()), ("q", "a")], false),
            (vec![(&format!("{large}x"), "a")], false),
            (vec![("q", &format!("{answer}x"))], false),
        ] {
            let mut memory = Memory::open(":memory:")?;
            let mut history = History::default();
            let body = wire(1, "ask", "Hello", &saved("1:31", &pairs), None);
            assert_eq!(history.begin(&body, &mut memory)?.is_some(), valid);
            assert_eq!(
                history.recent(&memory)?.len(),
                if valid { pairs.len() } else { 0 }
            );
        }
        Ok(())
    }

    #[test]
    fn export_cannot_expand_the_settings_budget() {
        let config = format!(
            "offline||en|{}||||35,40,0,50|0||1:31|61,62,63,0,",
            vec!["a".repeat(230); 10].join("|")
        );
        let at_limit = format!("{config}{}", "x".repeat(2700 - config.len()));
        let message = |options: &str| format!("1\nask\n61\n62\n\n\noptions.v1 {}\n", hex(options));
        for suffix in ["", "|v1:1:31:61,62"] {
            assert!(parse(&message(&format!("{at_limit}{suffix}"))).is_some());
            assert!(parse(&message(&format!("{at_limit}x{suffix}"))).is_none());
        }
        let oversized = format!("{}|v1:1:31:{}", at_limit, "a".repeat(16000));
        assert!(parse(&message(&oversized)).is_none());
    }

    #[test]
    fn native_context_removes_hidden_and_custom_classes() {
        for class in ["assassin", "rogue", "mod_secret_42", "merchant"] {
            let scope = format!(
                "1:30783130|{},{},{},0,",
                hex("Balmora"),
                hex(class),
                hex("dark elf")
            );
            let body = wire(1, "ask", "Who are you?", &scope, None);
            let scene = super::parse(&body).unwrap().request.context;
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&scene).unwrap(),
                serde_json::json!({"location":"Balmora","race":"dark elf"})
            );
        }
    }

    #[test]
    fn only_a_displayed_answer_can_reach_the_next_native_job() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let mut adapter = Adapter::new(Provider::new(Profile::parse(PROFILE)?, false)?, true, None);
        adapter.library = true;
        let mut memory = Memory::open(":memory:")?;
        let scope = "1:30783130";
        let mut history = Vec::new();
        for (id, kind, question, receipt) in [
            (1, "ask", "Never displayed.", None),
            (2, "ask", "My ship is called Moonlight.", None),
            (3, "preview", "Services", Some(2)),
            (4, "click", "Services", Some(2)),
            (5, "ask", "Do you remember its name?", Some(4)),
            (6, "ask", "What else?", Some(5)),
        ] {
            fs::write(
                dir.join("request.txt"),
                wire(id, kind, question, scope, receipt),
            )?;
            adapter.poll(dir, &mut memory)?;
            let job = &adapter.pending.as_ref().unwrap().job;
            assert_eq!(job.request.instance.as_deref(), Some("0x10"));
            if kind == "ask" {
                assert_eq!(job.history, history);
            } else {
                assert!(job.history.is_empty());
            }
            let started = Instant::now();
            while adapter.pending.is_some() {
                adapter.poll(dir, &mut memory)?;
                assert!(started.elapsed() < Duration::from_secs(2));
                std::thread::sleep(Duration::from_millis(1));
            }
            let response = snapshot(&dir.join("response.txt"))?;
            assert_eq!(response.lines().next(), Some(id.to_string().as_str()));
            if id == 2 || id == 5 {
                let text = decode(response.lines().nth(2).unwrap(), 2048).unwrap();
                assert!(!text.is_empty());
                history.push((question.to_owned(), text));
            }
            assert!(adapter.awaiting_receipt.is_empty());
        }
        Ok(())
    }

    #[test]
    fn another_instance_load_or_conversation_cannot_recover_the_previous_turn() -> Result<()> {
        for (next, load) in [
            ("1:30783131", false),
            ("2:30783130", false),
            ("1:30783130", true),
            ("", false),
        ] {
            let mut history = History::default();
            let mut memory = Memory::open(":memory:")?;
            let scope = "1:30783130";
            let first = history
                .begin(&wire(1, "ask", "private", scope, None), &mut memory)?
                .unwrap()
                .0;
            history.published(&first, "old reply");
            let second = history
                .begin(&wire(2, "ask", "pending", scope, Some(1)), &mut memory)?
                .unwrap()
                .0;
            assert_eq!(history.recent(&memory)?.len(), 1);
            history.published(&second, "not displayed");
            if load {
                memory.save("slot")?;
                memory.load_checkpoint(Some("slot"))?;
            }
            history.begin(
                &wire(3, "ask", "What did I say?", next, Some(2)),
                &mut memory,
            )?;
            assert!(history.recent(&memory)?.is_empty());
            history.begin(&wire(4, "ask", "Replay", scope, Some(2)), &mut memory)?;
            assert!(history.recent(&memory)?.is_empty());
        }
        Ok(())
    }

    #[test]
    fn a_receipt_requires_a_single_canonical_binding() {
        assert!(parse(&wire(1, "ask", "Hello", "", None)).is_some());
        assert!(parse(&wire(2, "ask", "Hello", "", Some(1))).is_none());
        for malformed in [
            "0:31", "01:31", "-1:31", "1:", "1:00", "1:0a", "1:ff", "1:20", "1:3", "1:AB",
            "1:12:34",
        ] {
            assert!(
                parse(&wire(2, "ask", "Hello", malformed, Some(1))).is_none(),
                "{malformed}"
            );
        }
        let valid = wire(2, "ask", "Hello", "1:31", Some(1));
        assert!(parse(&valid).is_some());
        assert!(parse(&valid.replace("receipt.v1 1", "receipt.v1 1\nreceipt.v1 1")).is_none());
    }
}
