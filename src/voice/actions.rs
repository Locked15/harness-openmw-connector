//! Action authority comes only from a direct player command and an explicit opt-in.
use super::{Client, Job, RPC_LIMIT, Waiting, worker::Candidate};
use crate::{
    director::{Actor, Decision, Intent, Observation, Pending, decide},
    ipc::Message,
    replay::Result,
};
use serde_json::json;
use std::time::Instant;

#[derive(Debug, PartialEq)]
pub(super) enum Command {
    Dialogue,
    Ambiguous,
    Request(Intent, String),
}

pub(super) fn parse(text: &str, people: &[Candidate], aim: Option<&str>) -> Command {
    let normalized = text
        .trim()
        .trim_end_matches(['.', '!'])
        .trim()
        .to_lowercase();
    let (name, verb) = normalized
        .split_once(',')
        .map_or((None, normalized.as_str()), |(n, v)| {
            (Some(n.trim()), v.trim())
        });
    let intent = match verb {
        "/follow" | "follow me" | "следуй за мной" | "иди за мной" => {
            Intent::Follow
        }
        "/stop"
        | "stop following me"
        | "прекрати следовать за мной"
        | "перестань идти за мной"
        | "остановись" => Intent::Stop,
        _ => return Command::Dialogue,
    };
    let mut matched = people.iter().filter(|(id, label, _)| match name {
        None => aim == Some(id.as_str()),
        Some(n) => {
            !n.is_empty()
                && (label.to_lowercase() == n
                    || (id.eq_ignore_ascii_case("arrille") && matches!(n, "аррилл" | "арилл")))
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
            },
        )
}

impl Client {
    pub(super) fn request_action(&mut self, intent: Intent, id: String) -> Result<()> {
        if !self.allow_follow {
            self.cancel()?;
            return self.status("Следование отключено");
        }
        let turn = self.turn.as_mut().unwrap();
        turn.npc = id;
        turn.mark(1);
        let id = self.request_snapshot()?;
        self.waiting = Some(Waiting::ActionCheck(id, intent));
        Ok(())
    }

    pub(super) fn dispatch_action(
        &mut self,
        snapshot: u64,
        intent: Intent,
        people: Vec<Candidate>,
    ) -> Result<()> {
        if Instant::now() >= self.deadline {
            return self.cancel();
        }
        let turn = self.turn.as_ref().unwrap();
        let Some((id, label, distance)) = people.iter().find(|c| c.0 == turn.npc) else {
            return self.cancel();
        };
        if !turn.candidates.iter().any(|c| &c.0 == id && &c.1 == label) || turn.aim != self.aim {
            return self.cancel();
        }
        let actor = Actor {
            character_id: id.clone(),
            distance_meters: *distance,
        };
        let Decision::Probe(kind) = decide(intent, self.allow_follow, &actor) else {
            return self.cancel();
        };
        let id = self.send(
            kind,
            json!({"npcId":id,"snapshotId":snapshot,"sessionId":self.channel.session_id()}),
        )?;
        self.waiting = Some(Waiting::ActionResult(id, intent, self.memory.epoch()));
        self.deadline = Instant::now() + RPC_LIMIT;
        self.status("Проверяю движение…")
    }

    pub(super) fn action_result(
        &mut self,
        msg: &Message,
        id: u64,
        intent: Intent,
        epoch: u64,
    ) -> Result<()> {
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
        let reply = match (success, intent, self.language) {
            (true, Intent::Follow, "en") => "I'm following you.",
            (true, Intent::Stop, "en") => "I've stopped following you.",
            (false, _, "en") => "I can't confirm that.",
            (true, Intent::Follow, _) => "Я иду за тобой.",
            (true, Intent::Stop, _) => "Я остановился.",
            _ => "Не могу этого подтвердить.",
        };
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
}
