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
}

fn parse(body: &str) -> Option<Envelope<'_>> {
    let Some((before, hex)) = body.rsplit_once("\noptions.v1 ") else {
        return Some(Envelope {
            request: Request::parse(body)?,
            settings: None,
            identity: None,
            receipt: None,
        });
    };
    let raw = decode(hex.strip_suffix('\n').unwrap_or(hex), 2700)?;
    let (raw, details) = if raw.split('|').count() == 21 {
        let (raw, last) = raw.rsplit_once('|')?;
        (raw, Some(last))
    } else {
        (raw.as_str(), None)
    };
    let (base, identity) = if raw.split('|').count() == 20 {
        let (base, field) = raw.rsplit_once('|')?;
        (base, Some(Identity::parse(field)?))
    } else {
        (raw, None)
    };
    let mut settings = Settings::parse(base)?;
    let (rows, receipt) = if let Some((rows, id)) = before.rsplit_once("\nreceipt.v1 ") {
        if identity.is_none() || !valid_id(id) {
            return None;
        }
        (rows, Some(id))
    } else {
        (before, None)
    };
    // Preserve the last newline even with an empty context and no topic rows.
    let mut request = Request::parse(&body[..rows.len() + 1])?;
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
            if identity.sequence > self.highest {
                self.highest = identity.sequence;
                self.active = Some(Session {
                    key,
                    epoch: memory.epoch(),
                    pending: None,
                });
            } else if let Some(active) = self.active.as_mut() {
                if active.key != key || active.epoch != memory.epoch() {
                    self.clear();
                } else if let Some(published) = active.pending.take()
                    && input.receipt == Some(published.id.as_str())
                {
                    memory.remember_turn(&active.key, &published.question, &published.reply)?;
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
