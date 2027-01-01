//! Only a direct request backed by a current speaker snapshot can start a short escort.
use super::{Kind, Request, exact_command, locale, respond_control};
use crate::connectors::morrowind::motives::{self, Intent, Knowledge};
use crate::connectors::morrowind::willingness::{self, FollowFacts, Reason, Refusal};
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

#[allow(dead_code)]
pub(super) fn handle(dir: &Path, request: &Request, en: bool) -> std::io::Result<bool> {
    handle_graded(dir, request, en, 0, 1)
}

pub(super) fn handle_graded(
    dir: &Path,
    request: &Request,
    en: bool,
    grade: i16,
    roll: u8,
) -> std::io::Result<bool> {
    if request.kind != Kind::Ask
        || super::route::quoted(&request.query)
        || request.query.contains(['[', ']'])
        || request.actions.iter().any(|a| a.kind == "choice")
    {
        return Ok(false);
    }
    let input = request
        .query
        .trim()
        .trim_end_matches(['.', '!'])
        .trim()
        .to_lowercase();
    let reply = |key: &str, command: &str| {
        respond_control(dir, &request.id, None, locale::text(en, key), command)
    };
    let mut phrase = input.as_str();
    if let Some((name, rest)) = input.split_once([',', '!', '.', '?']) {
        let addressed = |candidate: &str| candidate.to_lowercase() == name.trim();
        if super::matches_name(
            request
                .state
                .as_ref()
                .map(|s| s.actor.as_str())
                .unwrap_or(""),
            &request.npc,
            addressed,
        ) {
            phrase = rest.trim();
        } else if locale::keys("name.").any(|key| super::matches_name(&key[5..], "", addressed))
            || (name.split_whitespace().count() <= 2
                && willingness::request(&input).is_none()
                && motives::evaluate(name, Knowledge::default()).is_none()
                && !locale::mentions(&locale::normalize(name), "warning.intro")
                && willingness::requested(rest.trim()))
        {
            reply("warning.addressee", "")?;
            return Ok(true);
        }
    }
    if phrase == "/stop" || exact_command("voice.command.stop", phrase) {
        if request.flags.is_some() {
            reply("voice.action.stop", "companion.v1 stop")?;
        } else {
            reply("voice.refusal.no_agreement", "")?;
        }
        return Ok(true);
    }
    let words = locale::normalize(phrase);
    let assessment = motives::evaluate(phrase, Knowledge::default());
    let direct = phrase == "/follow"
        || exact_command("voice.command.follow", phrase)
        || willingness::requested(phrase);
    if let Some(a) = assessment {
        let duty = request.flags.is_some_and(|flags| flags[1]);
        let key = match (a.intent, duty) {
            (Intent::Threat, _) => "voice.refusal.unsafe",
            (Intent::Danger, true) => "warning.duty_danger",
            (Intent::Danger, false) => "warning.danger",
            (Intent::Theft, true) => "warning.duty_theft",
            (Intent::Theft, false) => "warning.theft",
            (Intent::Problem, true) => "voice.refusal.duty",
            (Intent::Problem, false) => "voice.refusal.need_details",
        };
        // A report calls for questions or advice. Never confirm the allegation,
        // promise an intervention or infer consent to accompany the speaker.
        if !direct
            && ((a.intent != Intent::Threat && super::world::player_action(&words))
                || locale::mentions(&words, "world_query.seen")
                || locale::mentions(&words, "world_query.where")
                || locale::mentions(&words, "intent.topic")
                || super::route::select(request)
                    .is_some_and(|i| request.actions[i].kind == "topic")
                || phrase.contains('?'))
        {
            return Ok(false);
        }
        if !direct || duty || a.intent == Intent::Threat {
            reply(key, "")?;
            return Ok(true);
        }
    }
    if !direct {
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
    match willingness::assess_graded(facts.as_ref(), phrase, grade, roll) {
        Ok(reason) => {
            let line = match (reason, assessment.map(|a| a.intent)) {
                (_, Some(Intent::Danger)) => "line.follow_safety",
                (Reason::KnownTheft, _) => "line.follow_theft",
                (Reason::KnownProblem, _) => "line.follow_noise",
                (Reason::Favor, _) => "line.follow_favor",
                (Reason::BriefHelp, _) => "line.follow_agree",
                _ => "line.follow_check",
            };
            let reason = serde_json::to_value(reason)?;
            reply(line, &format!("companion.v1 {}", reason.as_str().unwrap()))?
        }
        Err(Refusal::NeedDetails | Refusal::Distrust)
            if assessment.is_some_and(|a| a.intent == Intent::Theft) =>
        {
            reply("warning.theft", "")?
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
        for (grade, roll, accepted) in [(-5, 1, false), (5, 100, true)] {
            assert!(handle_graded(dir.path(), &r, false, grade, roll).unwrap());
            let reply = std::fs::read_to_string(dir.path().join("response.txt")).unwrap();
            assert_eq!(reply.contains("companion.v1 known_theft"), accepted);
        }
        for kind in [Kind::Preview, Kind::Click] {
            r.kind = kind;
            assert!(!handle(dir.path(), &r, false).unwrap());
        }
    }
}

#[cfg(test)]
mod warning_tests {
    use super::super::{decode, tests::request};
    use super::*;

    #[test]
    fn only_the_last_escort_request_can_move_fargoth() {
        let dir = tempfile::tempdir().unwrap();
        let mut controls = Vec::new();
        for (i, text) in include_str!("../../../../tests/escort/requests.txt")
            .lines()
            .enumerate()
        {
            let mut r = request("ask", text, &[]);
            r.id = format!("104-{i}");
            r.npc = "Fargoth".into();
            r.state = super::super::social::Snapshot::parse("666172676f7468 35 40 40 0 50 40 -");
            r.flags = parse("0 0 0 1 0 0");
            assert!(handle(dir.path(), &r, false).unwrap(), "{text}");
            let wire = std::fs::read_to_string(dir.path().join("response.txt")).unwrap();
            let mut rows = wire.lines();
            assert_eq!(rows.next(), Some(r.id.as_str()));
            assert_eq!(rows.next(), Some("-1"));
            assert!(!decode(rows.next().unwrap(), 2048).unwrap().is_empty());
            controls.push(rows.next().unwrap_or("").to_string());
        }
        assert_eq!(controls, ["", "", "companion.v1 known_theft"]);
    }

    #[test]
    fn reports_leave_questions_topics_and_travel_to_their_handlers() {
        let dir = tempfile::tempdir().unwrap();
        let actions = [("topic", "Theft"), ("travel", "Travel")];
        for q in [
            "Theft",
            "Tell me about theft.",
            "Who stole the cup?",
            "Где украденный стакан?",
            "Can I take a ride to Balmora?",
            "Can I take a ride to Balmora",
        ] {
            let mut r = request("ask", q, &actions);
            assert!(!handle(dir.path(), &r, true).unwrap(), "{q}");
            if q.starts_with("Can I") {
                assert!(
                    !super::super::world::World::default()
                        .receive(
                            &mut r,
                            dir.path(),
                            true,
                            &mut crate::memory::Memory::open(":memory:").unwrap()
                        )
                        .unwrap()
                );
                assert_eq!(super::super::route::select(&r), Some(1));
            }
        }
    }

    fn response(en: bool, who: &str, phrase: &str, flags: &str) -> (String, String) {
        let dir = tempfile::tempdir().unwrap();
        let mut r = request("ask", phrase, &[]);
        r.npc = who.into();
        let actor = who.bytes().map(|b| format!("{b:02x}")).collect::<String>();
        r.state = super::super::social::Snapshot::parse(&format!("{actor} 55 55 55 0 70 40 -"));
        r.flags = parse(flags);
        assert!(handle(dir.path(), &r, en).unwrap(), "{phrase}");
        let wire = std::fs::read_to_string(dir.path().join("response.txt")).unwrap();
        let mut rows = wire.lines();
        assert_eq!(rows.next(), Some(r.id.as_str()));
        assert_eq!(rows.next(), Some("-1"));
        let text = decode(rows.next().unwrap(), 2048).unwrap();
        assert!(!text.is_empty());
        (text, rows.next().unwrap_or_default().into())
    }

    #[test]
    fn response_distinguishes_escape_from_investigation() {
        for (en, phrase, flags, line, code) in [
            (
                true,
                "Someone was just hit nearby! Come with me to safety.",
                "0 0 0 0 1 0",
                "line.follow_safety",
                "known_danger",
            ),
            (
                false,
                "Здесь только что раздался шум. Пойдём со мной, проверим.",
                "0 0 0 0 0 1",
                "line.follow_noise",
                "known_problem",
            ),
            (
                false,
                "Не стой здесь, пожар! Пойдём со мной в укрытие.",
                "0 0 0 0 1 0",
                "line.follow_safety",
                "inspect",
            ),
        ] {
            let result = response(en, "Eldafire", phrase, flags);
            assert_eq!(
                result,
                (
                    locale::text(en, line).into(),
                    format!("companion.v1 {code}")
                )
            );
        }
    }

    #[test]
    fn an_unaddressed_report_keeps_its_context_across_sentences() {
        for (en, phrase, reason) in [
            (
                true,
                "The pump is broken by the well. Come with me to check it.",
                "inspect",
            ),
            (
                true,
                "They are robbing you again. I can help, come with me!",
                "known_theft",
            ),
            (
                false,
                "Тебя опять обкрадывают. Я хочу помочь, пойдём со мной!",
                "known_theft",
            ),
        ] {
            let result = response(en, "Fargoth", phrase, "0 0 0 1 0 0");
            assert_eq!(result.1, format!("companion.v1 {reason}"), "{phrase}");
        }
    }

    #[test]
    fn calling_another_actor_cannot_recruit_the_current_interlocutor() {
        for separator in [",", "!", ".", "?"] {
            let text = format!(
                "Fargoth{separator} The pump is broken by the well. Come with me to check it."
            );
            let accepted = response(true, "Fargoth", &text, "0 0 0 0 0 0");
            assert_eq!(accepted.1, "companion.v1 inspect");
            let refused = response(true, "Eldafire", &text, "0 0 0 0 0 0");
            assert_eq!(
                refused,
                (
                    locale::text(true, "warning.addressee").into(),
                    String::new()
                )
            );
        }
        let dir = tempfile::tempdir().unwrap();
        let mut r = request("ask", "Fargoth! 'Stop following me.'", &[]);
        r.npc = "Fargoth".into();
        r.flags = parse("0 0 0 0 0 0");
        assert!(!handle(dir.path(), &r, true).unwrap());
    }

    #[test]
    fn address_is_checked_before_the_reason() {
        for (en, matched, other) in [
            (
                false,
                "Фаргот, тебя снова обкрадывают. Я хочу помочь, пойдём со мной!",
                "Аррилл, тебя снова обкрадывают. Я хочу помочь, пойдём со мной!",
            ),
            (
                true,
                "Fargoth, they are robbing you again. I can help, come with me!",
                "Arrille, they are robbing you again. I can help, come with me!",
            ),
        ] {
            let yes = response(en, "Fargoth", matched, "0 0 0 1 0 0");
            assert_eq!(yes.1, "companion.v1 known_theft");
            let no = response(en, "Fargoth", other, "0 0 0 1 0 0");
            assert_eq!(
                no,
                (locale::text(en, "warning.addressee").into(), String::new())
            );
        }
    }

    #[test]
    fn a_warning_is_not_permission_to_leave_or_take_an_item() {
        for (en, actor, phrase, flags, key) in [
            (
                false,
                "Fargoth",
                "Тебя опять обкрадывают, я хочу помочь.",
                "0 0 0 1 0 0",
                "warning.theft",
            ),
            (
                true,
                "Caius Cosades",
                "A burglar steals the cup.",
                "0 0 0 0 0 0",
                "warning.theft",
            ),
            (
                false,
                "Meldor",
                "У соседа украли топор.",
                "0 1 0 0 0 0",
                "warning.duty_theft",
            ),
            (
                true,
                "Arrille",
                "A thief is stealing your cup.",
                "0 1 0 0 0 0",
                "warning.duty_theft",
            ),
            (
                true,
                "Guard",
                "Fire! Come with me to safety!",
                "0 1 0 0 1 0",
                "warning.duty_danger",
            ),
            (
                false,
                "Guard",
                "Пожар! Пойдём со мной в укрытие!",
                "0 1 0 0 1 0",
                "warning.duty_danger",
            ),
            (
                true,
                "Caius Cosades",
                "Fire in the shop!",
                "0 0 0 0 0 0",
                "warning.danger",
            ),
            (
                false,
                "Meldor",
                "Пойдём со мной или убью.",
                "0 1 0 0 0 0",
                "voice.refusal.unsafe",
            ),
        ] {
            let (line, control) = response(en, actor, phrase, flags);
            assert_eq!(line, locale::text(en, key), "{phrase}");
            assert!(control.is_empty(), "{phrase}");
        }
    }
}
