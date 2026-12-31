//! Only a direct request backed by a current speaker snapshot can start a short escort.
use super::{Kind, Request, exact_command, locale, respond_control};
use crate::connectors::morrowind::willingness::{self, FollowFacts};
use std::path::Path;

pub(super) fn parse(line: &str) -> Option<[bool; 6]> {
    let flag = |s| match s {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    };
    let mut fields = line.split(' ');
    let result = [
        flag(fields.next()?)?,
        flag(fields.next()?)?,
        flag(fields.next()?)?,
        flag(fields.next()?)?,
        flag(fields.next()?)?,
        flag(fields.next()?)?,
    ];
    fields.next().is_none().then_some(result)
}

pub(super) fn handle(dir: &Path, request: &Request, en: bool) -> std::io::Result<bool> {
    if request.kind != Kind::Ask || request.actions.iter().any(|a| a.kind == "choice") {
        return Ok(false);
    }
    let input = request
        .query
        .trim()
        .trim_end_matches(['.', '!'])
        .trim()
        .to_lowercase();
    let phrase = if let Some((name, rest)) = input.split_once(',')
        && super::matches_name(
            request
                .state
                .as_ref()
                .map(|s| s.actor.as_str())
                .unwrap_or(""),
            &request.npc,
            |n| n.to_lowercase() == name.trim(),
        ) {
        rest.trim()
    } else {
        input.as_str()
    };
    let reply = |key: &str, command: &str| {
        respond_control(dir, &request.id, None, locale::text(en, key), command)
    };
    if phrase == "/stop" || exact_command("voice.command.stop", phrase) {
        if request.flags.is_some() {
            reply("voice.action.stop", "companion.v1 stop")?;
        } else {
            reply("voice.refusal.no_agreement", "")?;
        }
        return Ok(true);
    }
    if phrase != "/follow"
        && !exact_command("voice.command.follow", phrase)
        && !willingness::requested(phrase)
    {
        return Ok(false);
    }
    let facts = request.state.as_ref().zip(request.flags).map(
        |(
            s,
            [
                busy,
                duty,
                has_motive,
                repeated_theft,
                observed_danger,
                observed_problem,
            ],
        )| FollowFacts {
            busy,
            duty,
            has_motive,
            repeated_theft,
            observed_danger,
            observed_problem,
            disposition: s.disposition,
            speech: s.player.speech,
            personality: s.player.personality,
            intelligence: s.player.intelligence,
            reputation: s.player.reputation,
            resistance: s.resistance,
        },
    );
    match willingness::assess(facts.as_ref(), phrase) {
        Ok(reason) => {
            let reason = serde_json::to_value(reason)?;
            reply(
                if matches!(
                    reason.as_str(),
                    Some("known_theft" | "known_problem" | "known_danger" | "inspect")
                ) {
                    "line.follow_check"
                } else {
                    "line.follow_agree"
                },
                &format!("companion.v1 {}", reason.as_str().unwrap()),
            )?
        }
        Err(refusal) => {
            let code = serde_json::to_value(refusal)?;
            reply(&format!("voice.refusal.{}", code.as_str().unwrap()), "")?
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::super::tests::request;
    use super::*;

    #[test]
    fn only_a_sent_request_with_a_verified_motive_can_start_an_escort() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = request(
            "ask",
            "Тебя опять обкрадывают. Я хочу помочь, пойдём со мной!",
            &[],
        );
        r.npc = "Fargoth".into();
        r.state = super::super::social::Snapshot::parse("666172676f7468 35 40 40 0 50 40 -");
        for (input, accepted) in [
            ("0 0 0 0 0 0", false),
            ("1 0 0 1 0 0", false),
            ("0 1 0 1 0 0", false),
            ("0 0 0 1 0 0", true),
        ] {
            r.flags = parse(input);
            assert!(handle(dir.path(), &r, false).unwrap());
            let reply = std::fs::read_to_string(dir.path().join("response.txt")).unwrap();
            assert_eq!(
                reply.contains("companion.v1 known_theft"),
                accepted,
                "{input}"
            );
        }
        for kind in [Kind::Preview, Kind::Click] {
            r.kind = kind;
            assert!(!handle(dir.path(), &r, false).unwrap());
        }
    }
}
