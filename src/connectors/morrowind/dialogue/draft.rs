//! Draft the player's next utterance. This module has no channel or action authority.
use super::{Answer, Job, Kind, lines, locale, route, social};
use crate::providers::Provider;
use serde_json::json;
use std::time::Instant;

fn selected(job: &Job) -> Option<usize> {
    let request = &job.request;
    if !matches!(request.kind, Kind::Click | Kind::Preview) {
        return None;
    }
    let mut matching = request
        .actions
        .iter()
        .enumerate()
        .filter(|(_, action)| action.label == request.query);
    let (index, _) = matching.next()?;
    matching.next().is_none().then_some(index)
}

// Keep raw player stats and the NPC's disposition out of the model input.
fn courteous(job: &Job) -> bool {
    job.style
        .or_else(|| {
            job.request.state.as_ref().map(|s| {
                [
                    s.player.speech,
                    s.player.personality,
                    s.player.reputation,
                    s.disposition,
                ]
            })
        })
        .is_some_and(|[speech, personality, reputation, disposition]| {
            let stat = |n: i16| n.clamp(0, 100);
            3 * stat(speech) + stat(personality) + stat(disposition) + reputation.clamp(-50, 50)
                >= 300
        })
}

fn balmora(job: &Job) -> bool {
    job.request.destination.as_ref().is_some_and(|name| {
        let words = locale::normalize(name);
        locale::terms("topic.balmora").any(|alias| locale::normalize(alias) == words)
    })
}

fn safe(text: &str) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= 180
        && !text.chars().any(char::is_control)
        && !text.contains(['#', '@', '{', '}', '[', ']', '<', '>', '`', '$', '%', ';'])
}

fn round_trip(job: &Job, index: usize, text: &str) -> bool {
    if !safe(text) {
        return false;
    }
    let mut ask = job.request.clone();
    ask.kind = Kind::Ask;
    ask.query = text.to_owned();
    let words = locale::normalize(text);
    if locale::mentions(&words, "world_query.seen")
        || locale::terms("world_intent.insult").any(|phrase| phrase == words)
        || locale::keys("world_noun.").any(|key| locale::mentions(&words, key))
            && locale::mentions(&words, "world_query.where")
        || ["take", "move", "throw", "strike"]
            .iter()
            .any(|name| locale::mentions(&words, &format!("world_intent.{name}")))
    {
        return false;
    }
    social::intent(&ask).is_none() && route::select(&ask) == Some(index)
}

fn services_topic(job: &Job, index: usize) -> bool {
    let action = &job.request.actions[index];
    action.kind == "topic"
        && locale::terms("topic.services")
            .any(|alias| locale::normalize(alias) == locale::normalize(&action.label))
}

fn compose(job: &Job, index: usize) -> String {
    let request = &job.request;
    let action = &request.actions[index];
    let high = courteous(job);
    let click = request.kind == Kind::Click;
    let line = |key| locale::text(job.english, key);
    match action.kind.as_str() {
        "choice" => return action.label.clone(),
        "topic" if services_topic(job, index) => {
            return line(match (high, click) {
                (false, false) => "draft.services.low",
                (false, true) => "draft.services.alt_low",
                (true, false) => "draft.services.high",
                (true, true) => "draft.services.alt_high",
            })
            .to_owned();
        }
        "travel" if balmora(job) => {
            return line(match (high, click) {
                (false, false) => "draft.travel.low",
                (true, false) => "draft.travel.high",
                (false, true) => "draft.travel.alt_low",
                (true, true) => "draft.travel.alt_high",
            })
            .to_owned();
        }
        _ => (),
    }
    let label = locale::label(job.english, &action.label);
    let key = if action.kind == "topic" && click {
        "draft.topic.alt".to_string()
    } else if action.kind == "travel" && click {
        "draft.travel_alt".to_string()
    } else {
        format!("draft.{}", action.kind)
    };
    let question = line(&key).replace("{label}", label);
    if high && let Some(first) = question.chars().next() {
        let rest = &question[first.len_utf8()..];
        return line("draft.polite").replace("{label}", &format!("{}{rest}", first.to_lowercase()));
    }
    question
}

fn unavailable() -> Answer {
    Answer {
        text: String::new(),
        source: "player_unavailable",
    }
}

pub(super) fn local(job: &Job) -> Answer {
    let Some(index) = selected(job) else {
        return unavailable();
    };
    let text = compose(job, index);
    if round_trip(job, index, &text) {
        Answer {
            text,
            source: "player_local",
        }
    } else {
        unavailable()
    }
}

fn generated(job: &Job, index: usize, text: &str) -> bool {
    let Some(question) = text.strip_suffix('?') else {
        return false;
    };
    let words = locale::normalize(question);
    let label = &job.request.actions[index].label;
    if [label.as_str(), locale::label(job.english, label)]
        .iter()
        .any(|name| locale::normalize(name) == words)
        || (services_topic(job, index)
            && locale::terms("topic.services").any(|alias| locale::normalize(alias) == words))
        || question.contains(['?', '!', '"', ':', '«', '»'])
        || question.chars().any(char::is_numeric)
        || [
            "draft.npc_voice",
            "guard.blocked",
            "guard.schedule",
            "skeptic.claim",
        ]
        .iter()
        .any(|key| locale::mentions(&words, key))
    {
        return false;
    }
    if job.request.actions[index].kind == "travel"
        && (!balmora(job)
            || locale::mentions(&words, "draft.other_stop")
            || locale::mentions(&words, "draft.unknown_transport")
            || !locale::terms("topic.balmora").any(|alias| {
                words
                    .split_whitespace()
                    .any(|w| w == locale::normalize(alias))
            }))
    {
        return false;
    }
    round_trip(job, index, text)
}

fn prompt(job: &Job, index: usize) -> (&'static str, serde_json::Value) {
    let action = &job.request.actions[index];
    let destination = job
        .request
        .destination
        .as_deref()
        .filter(|_| action.kind == "travel" && balmora(job))
        .map(|name| locale::label(job.english, name));
    let localized = |key| locale::text(job.english, key);
    let system = localized(if destination.is_some() {
        "draft.prompt_travel"
    } else if services_topic(job, index) {
        "draft.prompt_services"
    } else if action.kind == "topic" {
        "draft.prompt_topic"
    } else {
        "draft.prompt"
    });
    let (style, phrase) = if courteous(job) {
        ("draft.style_courteous", "draft.balmora_courteous")
    } else {
        ("draft.style_direct", "draft.balmora_direct")
    };
    let input = json!({
        "topic": locale::label(job.english, &action.label),
        "kind": action.kind,
        "style": localized(style),
        "alternative": job.request.kind == Kind::Click,
        "request_phrase": destination.map(|_| localized(phrase)),
        "destination": destination,
    });
    (system, input)
}

pub(super) fn render(job: &Job, provider: &Provider, budget: &mut lines::Budget) -> Answer {
    let Some(index) = selected(job) else {
        return unavailable();
    };
    let action = &job.request.actions[index];
    let Provider::LiteLLM(client) = provider else {
        return local(job);
    };
    // Keep quest choices verbatim. With no known route, ask a generic question
    // locally rather than surfacing an invented stop.
    if action.kind == "choice" || action.kind == "travel" && !balmora(job) || !safe(&action.label) {
        return local(job);
    }
    let (system, input) = prompt(job, index);
    let timeout = job.deadline.saturating_duration_since(Instant::now());
    if timeout.is_zero() || !budget.reserve() {
        return local(job);
    }
    println!(
        "dialogue kind=player_character live_attempt={}",
        budget.attempts
    );
    match client.player_draft(system, input, timeout) {
        Ok(text) if Instant::now() < job.deadline && generated(job, index, &text) => Answer {
            text,
            source: "player_live",
        },
        _ => local(job),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::request;
    use super::*;
    use crate::{providers::Profile, replay::PROFILE};

    fn travel(kind: &str, english: bool, skill: i16, destination: Option<&str>) -> Job {
        let mut req = request(
            kind,
            "Travel",
            &[("topic", "Balmora"), ("travel", "Travel")],
        );
        req.destination = destination.map(str::to_string);
        let mut state = social::Snapshot::default();
        state.player.speech = skill;
        state.player.personality = 50;
        state.disposition = 50;
        req.state = Some(state);
        Job::new(req, english)
    }

    #[test]
    fn player_prompt_localizes_route_and_style_without_disclosing_stats() {
        for (en, city) in [(true, "Balmora"), (false, "Балмора")] {
            for (skill, style, phrase) in [
                (10, "draft.style_direct", "draft.balmora_direct"),
                (95, "draft.style_courteous", "draft.balmora_courteous"),
            ] {
                for (kind, destination) in [("preview", "Balmora"), ("click", "Балмора")] {
                    let job = travel(kind, en, skill, Some(destination));
                    let (system, input) = prompt(&job, 1);
                    assert_eq!(system, locale::text(en, "draft.prompt_travel"));
                    assert_eq!(
                        input,
                        json!({
                            "topic": locale::text(en, "service.travel"),
                            "kind": "travel",
                            "style": locale::text(en, style),
                            "alternative": kind == "click",
                            "request_phrase": locale::text(en, phrase),
                            "destination": city,
                        })
                    );
                    let question = format!("{}?", locale::text(en, phrase));
                    assert!(generated(&job, 1, &question), "{question}");
                    assert!(job.index.is_none());
                }
            }
            let high = travel("click", en, 95, Some("Балмора"));
            let (system, topic) = prompt(&high, 0);
            assert_eq!(system, locale::text(en, "draft.prompt_topic"));
            assert!(topic["destination"].is_null());
            assert!(topic["request_phrase"].is_null());
            assert!(prompt(&travel("click", en, 95, Some("Other")), 1).1["destination"].is_null());
        }
    }

    #[test]
    fn travel_draft_uses_only_a_confirmed_destination_and_never_acts() {
        let provider = Provider::new(Profile::parse(PROFILE).unwrap(), false).unwrap();
        let mut budget = lines::Budget::new(Some(0));
        for english in [false, true] {
            for skill in [10, 95] {
                for kind in ["preview", "click"] {
                    let job = travel(kind, english, skill, Some("Balmora"));
                    let answer = render(&job, &provider, &mut budget);
                    assert!(job.index.is_none());
                    assert!(round_trip(&job, 1, &answer.text), "{}", answer.text);
                    if !english && kind == "preview" {
                        assert_eq!(
                            answer.text,
                            if skill == 10 {
                                "Эй, ты до Балморы возишь?"
                            } else {
                                "Слышал, никто не знает здешних дорог лучше тебя. Не найдётся ли места до Балморы?"
                            }
                        );
                    }
                    for destination in [None, Some("Somewhere")] {
                        let job = travel(kind, english, skill, destination);
                        let text = local(&job).text;
                        assert!(!text.contains("Балмор") && !text.contains("Balmora"));
                        assert!(round_trip(&job, 1, &text), "{text}");
                    }
                }
            }
        }
        assert_eq!(budget.attempts, 0);
    }

    #[test]
    fn reputation_and_disposition_affect_wording_not_service() {
        let mut job = travel("preview", false, 65, Some("Balmora"));
        let direct = local(&job).text;
        job.request.state.as_mut().unwrap().player.reputation = 20;
        assert_ne!(local(&job).text, direct);
        job.request.state.as_mut().unwrap().disposition = 10;
        assert_eq!(local(&job).text, direct);
        job.request.state.as_mut().unwrap().player.personality = 95;
        assert_ne!(local(&job).text, direct);
        assert!(job.index.is_none());
    }

    #[test]
    fn every_service_and_topic_round_trips_in_both_languages() {
        let labels = [
            ("barter", "Barter"),
            ("training", "Training"),
            ("persuasion", "Persuasion"),
            ("repair", "Repair"),
            ("spells", "Spells"),
            ("spellmaking", "Spellmaking"),
            ("companion", "Companion Share"),
            ("enchanting", "Enchanting"),
            ("topic", "latest rumors"),
            ("topic", "Corprus"),
            ("travel", "Travel"),
        ];
        for (i, (_, label)) in labels.iter().enumerate() {
            for kind in ["preview", "click"] {
                for english in [true, false] {
                    let job = Job::new(request(kind, label, &labels), english);
                    let answer = local(&job);
                    assert!(
                        round_trip(&job, i, &answer.text),
                        "{label} en={english} => {}",
                        answer.text
                    );
                    assert!(job.index.is_none());
                }
            }
        }
    }

    #[test]
    fn wrong_target_npc_voice_ambiguity_and_injected_commands_are_rejected() {
        let job = travel("click", false, 80, Some("Balmora"));
        for bad in [
            "Куда держишь путь, путник?",
            "Что скажешь про Балмору?",
            "[Бью кузнеца] Ты везёшь до Балморы?",
            "Can I travel to Balmora via Vivec?",
            "Какие у вас лошади, отвезёте меня в Балмору?",
            "Can your horses take me to Balmora?",
            "Я могу предложить поездку до Балморы?",
            "Поедем до Балморы за 10 монет?",
        ] {
            assert!(!generated(&job, 1, bad), "{bad}");
        }
        assert!(generated(&job, 1, "Можно поехать до Балморы?"));
        for options in [vec![], vec![("travel", "Travel"), ("topic", "Travel")]] {
            let job = Job::new(request("preview", "Travel", &options), false);
            assert!(local(&job).text.is_empty());
        }
    }

    #[test]
    fn services_is_a_topic_not_an_order() {
        let options = [
            ("topic", "Services"),
            ("barter", "Barter"),
            ("travel", "Travel"),
        ];
        for en in [true, false] {
            let mut lines = std::collections::BTreeSet::new();
            for kind in ["preview", "click"] {
                for skill in [5, 95] {
                    let mut job = Job::new(request(kind, "Services", &options), en);
                    job.style = Some([skill, 50, 0, 50]);
                    let text = local(&job).text;
                    assert!(job.index.is_none());
                    assert!(generated(&job, 0, &text), "{text}");
                    assert!(lines.insert(text));
                    assert_eq!(prompt(&job, 0).0, locale::text(en, "draft.prompt_services"));
                    for bad in ["Services?", "Услуги?", "What do you have to sell?"] {
                        assert!(!generated(&job, 0, bad));
                    }
                }
            }
        }
        let conflict = [("topic", "Travel"), ("topic", "Travel")];
        assert!(
            local(&Job::new(request("click", "Travel", &conflict), true))
                .text
                .is_empty()
        );
    }
}
