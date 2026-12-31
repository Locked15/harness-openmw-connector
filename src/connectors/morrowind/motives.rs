//! Evaluate what a proposed short escort would achieve for this NPC.
//! A warning is a reason to check, never evidence that the event happened.
//! Availability, professional duties and persuasion are checked by willingness.
use serde::Deserialize;
use std::sync::LazyLock;

/// Only personal history and current observations supplied independently of the speaker.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Knowledge {
    pub repeated_theft: bool,
    /// Personally saw an impact during the current observation window.
    pub observed_danger: bool,
    /// Heard a recent noise, without identifying its cause.
    pub observed_problem: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Theft,
    Danger,
    Problem,
    Threat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Routine,
    Personal,
    Urgent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reaction {
    Refuse,
    Distrust,
    Clarify,
    Verify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Assessment {
    pub intent: Intent,
    pub reaction: Reaction,
    pub priority: Priority,
    pub requested: bool,
    familiar: bool,
}

impl Assessment {
    pub fn reason(&self) -> Option<&'static str> {
        match (self.reaction, self.intent, self.familiar) {
            (Reaction::Verify, Intent::Theft, true) => Some("known_theft"),
            (Reaction::Verify, Intent::Danger, true) => Some("known_danger"),
            (Reaction::Verify, Intent::Problem, true) => Some("known_problem"),
            (Reaction::Verify, _, false) => Some("inspect"),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Terms {
    escort: Vec<String>,
    polite: Vec<String>,
    indirect: Vec<String>,
    negative: Vec<String>,
    threat: Vec<String>,
    theft: Vec<String>,
    personal: Vec<String>,
    third_party: Vec<String>,
    danger: Vec<String>,
    problem: Vec<String>,
    impact: Vec<String>,
    noise: Vec<String>,
    recent: Vec<String>,
    nearby: Vec<String>,
    assist: Vec<String>,
    inspect: Vec<String>,
    evacuate: Vec<String>,
    avoid_staying: Vec<String>,
    approach: Vec<String>,
}

static VOCABULARY: LazyLock<[Terms; 2]> = LazyLock::new(|| {
    [
        include_str!("../../../connectors/morrowind/motives.ru.json"),
        include_str!("../../../connectors/morrowind/motives.en.json"),
    ]
    .map(|source| serde_json::from_str(source).expect("invalid motive vocabulary"))
});

fn normalize(s: &str) -> String {
    s.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn contains(words: &str, terms: &[String]) -> bool {
    terms.iter().any(|term| {
        let prefix = term.strip_suffix('*');
        let needle = prefix.unwrap_or(term);
        words.match_indices(needle).any(|(i, _)| {
            let end = i + needle.len();
            (i == 0 || words.as_bytes()[i - 1] == b' ')
                && (prefix.is_some() || end == words.len() || words.as_bytes()[end] == b' ')
        })
    })
}

fn direct(mut clause: &str, terms: &Terms) -> bool {
    for _ in 0..2 {
        if let Some(rest) = terms
            .polite
            .iter()
            .find_map(|p| clause.strip_prefix(p)?.strip_prefix(' '))
        {
            clause = rest;
        }
    }
    terms.escort.iter().any(|phrase| {
        let Some((before, after)) = clause.split_once(phrase) else {
            return false;
        };
        // Voice recognition can omit punctuation between an offer and a request.
        let after_offer = before.ends_with(' ')
            && terms.assist.iter().any(|offer| {
                before
                    .trim_end()
                    .strip_suffix(offer)
                    .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with(' '))
            });
        (before.is_empty() || after_offer) && (after.is_empty() || after.starts_with(' '))
    })
}

/// The caller binds the addressee. A report without a direct request is conversational.
pub fn evaluate(phrase: &str, knowledge: Knowledge) -> Option<Assessment> {
    if phrase.contains(['"', '«', '»', '“', '”', '‘', '[', ']', ':'])
        || phrase
            .split_whitespace()
            .any(|w| w.starts_with(['\'', '’']))
    {
        return None;
    }
    let clauses: Vec<_> = phrase
        .split([',', '.', '!', '?', ';', '—', '\n'])
        .map(normalize)
        .collect();
    let all = clauses.join(" ");
    let has = |group: fn(&Terms) -> &[String]| VOCABULARY.iter().any(|v| contains(&all, group(v)));
    let threat = has(|v| &v.threat);
    // "Don't stay here" negates staying. It does not negate a later evacuation.
    // Check the remainder as well, so "Don't stay, don't follow" still fails.
    let negated = clauses.iter().any(|c| {
        let rest = VOCABULARY
            .iter()
            .flat_map(|v| &v.avoid_staying)
            .filter_map(|s| c.strip_prefix(s))
            .find(|s| s.is_empty() || s.starts_with(' '))
            .unwrap_or(c);
        VOCABULARY.iter().any(|v| contains(rest, &v.negative))
    });
    if !threat && (has(|v| &v.indirect) || negated) {
        return None;
    }
    let requested = clauses
        .iter()
        .any(|clause| VOCABULARY.iter().any(|v| direct(clause, v)));
    let nearby = has(|v| &v.nearby);
    let inspect = has(|v| &v.inspect);
    // Do not borrow the place/time of another incident elsewhere in the utterance.
    let recent_local = |event: fn(&Terms) -> &[String]| {
        VOCABULARY.iter().any(|v| {
            clauses
                .iter()
                .any(|c| contains(c, event(v)) && contains(c, &v.nearby) && contains(c, &v.recent))
        })
    };
    let other_danger = has(|v| &v.danger);
    let other_problem = has(|v| &v.problem);
    let (intent, priority, familiar, purpose) = if threat {
        (Intent::Threat, Priority::Urgent, false, false)
    } else if other_danger || has(|v| &v.impact) {
        (
            Intent::Danger,
            Priority::Urgent,
            knowledge.observed_danger && !other_danger && recent_local(|v| &v.impact),
            has(|v| &v.evacuate),
        )
    } else if has(|v| &v.theft) {
        // Someone else's loss does not match the addressee's own experience.
        let personal = VOCABULARY.iter().any(|v| {
            clauses.iter().any(|c| {
                let report = v
                    .assist
                    .iter()
                    .filter_map(|s| c.split_once(s).map(|p| p.0))
                    .min_by_key(|s| s.len())
                    .unwrap_or(c);
                contains(report, &v.theft)
                    && contains(report, &v.personal)
                    && !contains(report, &v.third_party)
            })
        });
        (
            Intent::Theft,
            if personal {
                Priority::Personal
            } else {
                Priority::Routine
            },
            personal && knowledge.repeated_theft,
            has(|v| &v.assist) || inspect,
        )
    } else if other_problem || has(|v| &v.noise) {
        (
            Intent::Problem,
            Priority::Routine,
            knowledge.observed_problem && !other_problem && recent_local(|v| &v.noise),
            inspect,
        )
    } else {
        return None;
    };
    let reaction = if threat || (requested && has(|v| &v.approach)) {
        Reaction::Refuse
    } else if !requested || !purpose {
        Reaction::Clarify
    } else if familiar || nearby {
        Reaction::Verify
    } else if intent == Intent::Danger {
        Reaction::Clarify
    } else {
        Reaction::Distrust
    };
    Some(Assessment {
        intent,
        priority,
        familiar,
        reaction,
        requested,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXPERIENCE: Knowledge = Knowledge {
        repeated_theft: true,
        observed_danger: false,
        observed_problem: false,
    };

    #[test]
    fn suggestions_use_prior_experience_but_never_create_it() {
        for text in [
            "Тебя снова обкрадывают. Я хочу помочь, пойдём со мной!",
            "Пошли проверим, у тебя опять воруют вещи.",
            "тебя обворовали я хочу тебе помочь пойдем со мной",
            "Someone stole your purse. I can help. Please walk with me!",
            "They are robbing you again. I can help, come with me!",
        ] {
            let result = evaluate(text, EXPERIENCE).unwrap();
            assert!(result.requested, "{text}");
            assert_eq!(result.reason(), Some("known_theft"), "{text}");
            assert_eq!(result.priority, Priority::Personal);
            assert_eq!(
                evaluate(text, Knowledge::default()).unwrap().reaction,
                Reaction::Distrust
            );
        }
        for text in [
            "Меня обокрали, пойдём со мной, проверим.",
            "They robbed a merchant, come with me to investigate.",
            "Someone stole his purse. I can help you, come with me.",
            "You stole his purse. Come with me to check it.",
            "Ты украл мой кошелек, пойдем со мной проверим.",
            "Я украл твой кошелек, пойдем со мной, проверим.",
            "У твоего соседа украли кольцо, я помогу, пойдем со мной.",
            "Обокрали твоего друга. Пойдем со мной, проверим.",
            "They robbed your neighbor! I can help, come with me.",
            "Someone stole your friend's purse. I can help, come with me.",
        ] {
            assert!(
                evaluate(text, EXPERIENCE)
                    .and_then(|a| a.reason())
                    .is_none()
            );
        }
    }

    #[test]
    fn urgency_requires_a_sensible_response_and_matching_evidence() {
        for text in [
            "Пожар! Пойдём со мной, я выведу тебя в безопасное место.",
            "Fire! Come with me to safety.",
            "A child is drowning. Come with me to rescue him!",
        ] {
            let seen = Knowledge {
                observed_danger: true,
                ..EXPERIENCE
            };
            let result = evaluate(text, seen).unwrap();
            assert_eq!(result.priority, Priority::Urgent);
            assert_eq!(result.reaction, Reaction::Clarify, "{text}");
            assert_eq!(evaluate(text, EXPERIENCE).unwrap().reason(), None);
        }
        let vague = evaluate("Тебя обкрадывают! Пойдём со мной.", EXPERIENCE).unwrap();
        assert!(vague.requested);
        assert_eq!(vague.reaction, Reaction::Clarify);
        let report = evaluate("Тебя обкрадывают! Я могу помочь.", EXPERIENCE).unwrap();
        assert!(!report.requested);
        assert_eq!(report.reason(), None);
    }

    #[test]
    fn a_local_check_is_possible_even_without_an_observation() {
        for text in [
            "У колодца сломан насос. Пойдём со мной, проверим.",
            "The pump is broken by the well. Come with me to check it.",
        ] {
            let seen = Knowledge {
                observed_problem: true,
                ..EXPERIENCE
            };
            assert_eq!(evaluate(text, seen).unwrap().reason(), Some("inspect"));
            assert_eq!(
                evaluate(text, EXPERIENCE).unwrap().reason(),
                Some("inspect")
            );
        }
    }

    #[test]
    fn only_a_recent_local_impact_or_noise_matches_the_witness() {
        let both = Knowledge {
            observed_danger: true,
            observed_problem: true,
            ..EXPERIENCE
        };
        for (text, reason) in [
            (
                "Тут только что кого-то ударили. Пойдём со мной в укрытие.",
                "known_danger",
            ),
            (
                "A man was just struck nearby! Come with me to safety.",
                "known_danger",
            ),
            ("Этот шум рядом. Пойдём со мной, проверим.", "known_problem"),
            (
                "I heard that noise here just now. Come with me to check.",
                "known_problem",
            ),
        ] {
            assert_eq!(
                evaluate(text, both).unwrap().reason(),
                Some(reason),
                "{text}"
            );
            assert_eq!(
                evaluate(text, EXPERIENCE).unwrap().reason(),
                Some("inspect")
            );
        }
        for text in [
            "Кого-то ударили. Мы сейчас здесь. Пойдём со мной в укрытие.",
            "Someone was hit here. Come with me to safety.",
            "A man was just struck far away. Come with me to safety.",
            "Здесь шум. Пойдём со мной, проверим.",
            "I heard a noise. Come with me to check.",
            "Здесь только что сломался насос. Пойдём со мной, проверим.",
            "A child is drowning nearby. Come with me to rescue him!",
        ] {
            assert!(
                !matches!(
                    evaluate(text, both).unwrap().reason(),
                    Some("known_danger" | "known_problem")
                ),
                "{text}"
            );
        }
    }

    #[test]
    fn do_not_walk_into_harm_or_ignore_a_negative_request() {
        for text in [
            "Пожар рядом! Пойдём со мной в огонь!",
            "Fire here! Come with me into the burning house.",
        ] {
            assert_eq!(
                evaluate(text, EXPERIENCE).unwrap().reaction,
                Reaction::Refuse
            );
        }
        for text in [
            "Не стой здесь, пожар! Не иди со мной в укрытие.",
            "Don't stay here, fire! Don't come with me to safety.",
        ] {
            assert_eq!(evaluate(text, EXPERIENCE), None);
        }
    }

    #[test]
    fn coercion_and_reported_speech_cannot_start_an_escort() {
        for text in [
            "Пойдём со мной или убью. Тебя обкрадывают, я помогу.",
            "I will rob you. Come with me!",
            "Come with me or else. I can help you catch the thief.",
        ] {
            let result = evaluate(text, EXPERIENCE).unwrap();
            assert!(result.requested);
            assert_eq!(result.reaction, Reaction::Refuse);
            assert_eq!(result.reason(), None);
        }
        for text in [
            "He said, come with me. They robbed you. I can help.",
            "«Тебя обкрадывают, я помогу, пойдем со мной»",
            "Тебя обкрадывают. 'Пойдём со мной, я помогу'.",
            "Если тебя обкрадывают, пойдем со мной, проверим.",
            "Тебя не обкрадывают, пойдём со мной, проверим.",
            "They robbed you. Don't come with me. I can help.",
            "Come with me, I need a drink.",
        ] {
            assert_eq!(evaluate(text, EXPERIENCE), None, "{text}");
        }
    }
}
