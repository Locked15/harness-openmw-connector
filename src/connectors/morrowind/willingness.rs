//! A deterministic decision based on a direct request and a trusted, current NPC snapshot.
use super::{
    motives::{self, Knowledge, Reaction},
    negotiation::Speaker,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FollowFacts {
    pub disposition: i16,
    pub speech: i16,
    pub personality: i16,
    pub intelligence: i16,
    pub reputation: i16,
    pub resistance: i16,
    pub busy: bool,
    pub duty: bool,
    pub has_motive: bool,
    #[serde(default)]
    pub repeated_theft: bool,
    #[serde(default)]
    pub observed_danger: bool,
    #[serde(default)]
    pub observed_problem: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Favor,
    BriefHelp,
    KnownTheft,
    KnownDanger,
    KnownProblem,
    Inspect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    MissingFacts,
    Busy,
    Duty,
    NoRequest,
    NoMotive,
    Unpersuaded,
    NeedDetails,
    Distrust,
    Unsafe,
}

/// Detect a request before fetching facts, never imply that the NPC agreed.
pub fn requested(phrase: &str) -> bool {
    request(phrase).is_some()
        || motives::evaluate(phrase, Knowledge::default()).is_some_and(|a| a.requested)
}

fn reason(facts: &FollowFacts, phrase: &str) -> Result<Reason, Refusal> {
    if let Some(reason) = request(phrase) {
        return Ok(reason);
    }
    let knowledge = Knowledge {
        repeated_theft: facts.repeated_theft,
        observed_danger: facts.observed_danger,
        observed_problem: facts.observed_problem,
    };
    let assessment = motives::evaluate(phrase, knowledge)
        .filter(|a| a.requested)
        .ok_or(Refusal::NoRequest)?;
    match assessment.reaction {
        Reaction::Refuse => Err(Refusal::Unsafe),
        Reaction::Distrust => Err(Refusal::Distrust),
        Reaction::Clarify => Err(Refusal::NeedDetails),
        Reaction::Verify => match assessment.reason() {
            Some("known_theft") if facts.repeated_theft => Ok(Reason::KnownTheft),
            Some("known_danger") if facts.observed_danger => Ok(Reason::KnownDanger),
            Some("known_problem") if facts.observed_problem => Ok(Reason::KnownProblem),
            Some("inspect") => Ok(Reason::Inspect),
            _ => Err(Refusal::NeedDetails),
        },
    }
}

/// The caller binds the addressee and removes the direct form of address.
pub fn request(phrase: &str) -> Option<Reason> {
    let phrase = phrase.trim().trim_end_matches(['.', '!']).to_lowercase();
    if crate::dialogue::exact_command("voice.command.favor", &phrase) {
        Some(Reason::Favor)
    } else if crate::dialogue::exact_command("voice.command.brief_help", &phrase) {
        Some(Reason::BriefHelp)
    } else {
        None
    }
}

/// Lua repeats these gates immediately before changing the AI package.
/// Only an observed favor can support a claim of prior help.
pub fn assess(facts: Option<&FollowFacts>, phrase: &str) -> Result<Reason, Refusal> {
    assess_graded(facts, phrase, 0, 1)
}

/// Legacy escorts still require the engine's exact stat minimum. A good
/// approach cannot authorize a command that the receiving engine would reject.
pub fn assess_graded(
    facts: Option<&FollowFacts>,
    phrase: &str,
    grade: i16,
    roll: u8,
) -> Result<Reason, Refusal> {
    let (reason, base) = eligible(facts.ok_or(Refusal::MissingFacts)?, phrase)?;
    if base < 50 || !super::quality::resolve(base, grade, roll).success {
        return Err(Refusal::Unpersuaded);
    }
    Ok(reason)
}

/// Return a chance only after verifying motive, availability and minimum trust.
/// The caller must still resolve the check and revalidate the actor on execution.
pub fn eligible(facts: &FollowFacts, phrase: &str) -> Result<(Reason, i16), Refusal> {
    if facts.busy {
        return Err(Refusal::Busy);
    }
    if facts.duty {
        return Err(Refusal::Duty);
    }
    let reason = reason(facts, phrase)?;
    let (min_disposition, min_score) = match reason {
        Reason::Favor if !facts.has_motive => return Err(Refusal::NoMotive),
        Reason::Favor => (40, 35),
        Reason::BriefHelp => (80, 45),
        Reason::KnownTheft | Reason::KnownDanger | Reason::KnownProblem => (40, 25),
        Reason::Inspect => (60, 40),
    };
    let speaker = Speaker {
        speech: facts.speech,
        personality: facts.personality,
        intelligence: facts.intelligence,
        reputation: facts.reputation,
        appearance: 0,
    };
    if facts.disposition < min_disposition {
        return Err(Refusal::Unpersuaded);
    }
    let score = speaker.opposed_score(facts.disposition, facts.resistance);
    Ok((reason, (50 + score - min_score).clamp(0, 100)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const BRIEF: &str = "Please come with me for a moment, I need your help.";
    const FAVOR: &str = "I helped you, please come with me.";

    fn facts() -> FollowFacts {
        FollowFacts {
            disposition: 80,
            speech: 30,
            personality: 30,
            intelligence: 30,
            reputation: 0,
            resistance: 50,
            busy: false,
            duty: false,
            has_motive: false,
            repeated_theft: false,
            observed_danger: false,
            observed_problem: false,
        }
    }

    #[test]
    fn exact_request_in_either_language_not_a_command() {
        let trusted = FollowFacts {
            disposition: 100,
            speech: 100,
            has_motive: true,
            ..facts()
        };
        for text in [
            "",
            "/follow",
            "follow me",
            "Иди за мной!",
            "I said follow me",
            "If I helped you, please come with me.",
            "Please come with me for a moment, I need your help?",
        ] {
            assert_eq!(assess(Some(&trusted), text), Err(Refusal::NoRequest));
        }
        for text in [
            BRIEF,
            "Пожалуйста, пойдём со мной ненадолго, мне нужна твоя помощь.",
        ] {
            assert_eq!(assess(Some(&trusted), text), Ok(Reason::BriefHelp));
        }
        for text in [FAVOR, "Я тебе помог, пожалуйста, пойдём со мной."]
        {
            assert_eq!(assess(Some(&trusted), text), Ok(Reason::Favor));
        }
    }

    #[test]
    fn no_missing_facts_or_override_of_duties() {
        assert_eq!(assess(None, BRIEF), Err(Refusal::MissingFacts));
        let input = serde_json::to_value(facts()).unwrap();
        assert_eq!(input["hasMotive"], false);
        for key in input.as_object().unwrap().keys() {
            let mut incomplete = input.clone();
            incomplete.as_object_mut().unwrap().remove(key);
            let decoded = serde_json::from_value::<FollowFacts>(incomplete);
            if matches!(
                key.as_str(),
                "repeatedTheft" | "observedDanger" | "observedProblem"
            ) {
                assert_eq!(decoded.unwrap(), facts());
            } else {
                assert!(decoded.is_err());
            }
        }
        assert_eq!(
            serde_json::to_value(Reason::BriefHelp).unwrap(),
            json!("brief_help")
        );
        assert_eq!(serde_json::to_value(Reason::Favor).unwrap(), json!("favor"));
        for phrase in [BRIEF, FAVOR] {
            let busy = FollowFacts {
                busy: true,
                has_motive: true,
                ..facts()
            };
            let duty = FollowFacts {
                duty: true,
                has_motive: true,
                ..facts()
            };
            assert_eq!(assess(Some(&busy), phrase), Err(Refusal::Busy));
            assert_eq!(assess(Some(&duty), phrase), Err(Refusal::Duty));
        }
    }

    #[test]
    fn a_claim_of_help_is_not_evidence() {
        let mut f = FollowFacts {
            disposition: 100,
            speech: 100,
            ..facts()
        };
        assert_eq!(assess(Some(&f), FAVOR), Err(Refusal::NoMotive));
        f.has_motive = true;
        f.disposition = 39;
        assert_eq!(assess(Some(&f), FAVOR), Err(Refusal::Unpersuaded));
        f.disposition = 40;
        f.speech = 47; // (3*47+30+30)/5 - 5 = 35
        assert_eq!(assess(Some(&f), FAVOR), Ok(Reason::Favor));
        f.speech = 46;
        assert_eq!(assess(Some(&f), FAVOR), Err(Refusal::Unpersuaded));
    }

    #[test]
    fn opposed_score_and_disposition_are_separate_and_repeatable() {
        let mut f = facts();
        assert_eq!(assess(Some(&f), BRIEF), Ok(Reason::BriefHelp));
        f.resistance = 52;
        for _ in 0..10 {
            assert_eq!(assess(Some(&f), BRIEF), Err(Refusal::Unpersuaded));
        }
        f.reputation = 5;
        assert_eq!(assess(Some(&f), BRIEF), Ok(Reason::BriefHelp));
        f.disposition = 79;
        f.speech = 100;
        assert_eq!(assess(Some(&f), BRIEF), Err(Refusal::Unpersuaded));
        let ordinary = FollowFacts {
            disposition: 95,
            speech: 5,
            personality: 40,
            intelligence: 40,
            resistance: 35,
            ..facts()
        };
        assert_eq!(assess(Some(&ordinary), BRIEF), Ok(Reason::BriefHelp));
    }

    #[test]
    fn a_matching_observation_can_justify_investigation_without_a_prior_favor() {
        let theft = "Тебя опять обкрадывают. Я хочу помочь, пойдём со мной!";
        let impact = "Someone was just hit nearby! Come with me to safety.";
        let noise = "Здесь только что раздался шум. Пойдём со мной, проверим.";
        let base = FollowFacts {
            disposition: 40,
            ..facts()
        };
        for (text, known, why) in [
            (
                theft,
                FollowFacts {
                    repeated_theft: true,
                    ..base
                },
                Reason::KnownTheft,
            ),
            (
                impact,
                FollowFacts {
                    observed_danger: true,
                    ..base
                },
                Reason::KnownDanger,
            ),
            (
                noise,
                FollowFacts {
                    observed_problem: true,
                    ..base
                },
                Reason::KnownProblem,
            ),
        ] {
            assert!(requested(text), "{text}");
            assert_eq!(assess(Some(&known), text), Ok(why), "{text}");
            assert!(assess(Some(&base), text).is_err());
            assert_eq!(
                assess(
                    Some(&FollowFacts {
                        duty: true,
                        ..known
                    }),
                    text
                ),
                Err(Refusal::Duty)
            );
            assert_eq!(
                assess(
                    Some(&FollowFacts {
                        busy: true,
                        ..known
                    }),
                    text
                ),
                Err(Refusal::Busy)
            );
            assert_eq!(
                assess(
                    Some(&FollowFacts {
                        disposition: 39,
                        ..known
                    }),
                    text
                ),
                Err(Refusal::Unpersuaded)
            );
            assert_eq!(
                assess(
                    Some(&FollowFacts {
                        speech: 29,
                        ..known
                    }),
                    text
                ),
                Err(Refusal::Unpersuaded)
            );
        }
        let unrelated = FollowFacts {
            has_motive: true,
            observed_problem: true,
            ..base
        };
        assert!(assess(Some(&unrelated), theft).is_err());
        assert!(assess(Some(&unrelated), impact).is_err());
    }

    #[test]
    fn inspection_is_a_higher_bar_than_checking_a_known_problem() {
        let pump = "The pump is broken by the well. Come with me to check it.";
        let f = FollowFacts {
            disposition: 60,
            speech: 39,
            observed_danger: true,
            observed_problem: true,
            ..facts()
        };
        for warning in [
            "Не стой здесь, пожар! Пойдём со мной в укрытие.",
            "Don't stay here, fire! Come with me to safety.",
            "У колодца сломан насос. Пойдём со мной, проверим.",
        ] {
            assert_eq!(assess(Some(&f), warning), Ok(Reason::Inspect));
            let low = FollowFacts {
                disposition: 45,
                ..f
            };
            assert_eq!(assess(Some(&low), warning), Err(Refusal::Unpersuaded));
        }
        assert_eq!(assess(Some(&f), pump), Ok(Reason::Inspect));
        assert_eq!(
            assess(
                Some(&FollowFacts {
                    disposition: 59,
                    ..f
                }),
                pump
            ),
            Err(Refusal::Unpersuaded)
        );
        assert_eq!(
            assess(Some(&FollowFacts { speech: 38, ..f }), pump),
            Err(Refusal::Unpersuaded)
        );
    }

    #[test]
    fn grades_never_override_escort_requirements() {
        let mut f = facts();
        assert_eq!(eligible(&f, BRIEF), Ok((Reason::BriefHelp, 50)));
        assert_eq!(
            assess_graded(Some(&f), BRIEF, 0, 50),
            assess(Some(&f), BRIEF)
        );
        assert_eq!(
            assess_graded(Some(&f), BRIEF, 0, 51),
            Err(Refusal::Unpersuaded)
        );
        assert_eq!(
            assess_graded(Some(&f), BRIEF, -5, 1),
            Err(Refusal::Unpersuaded)
        );
        assert_eq!(
            assess_graded(Some(&f), BRIEF, 5, 100),
            Ok(Reason::BriefHelp)
        );
        assert_eq!(assess_graded(Some(&f), FAVOR, 5, 1), Err(Refusal::NoMotive));
        f.resistance = 52;
        assert_eq!(eligible(&f, BRIEF), Ok((Reason::BriefHelp, 49)));
        assert_eq!(
            assess_graded(Some(&f), BRIEF, 5, 1),
            Err(Refusal::Unpersuaded)
        );
        f.disposition = 79;
        assert_eq!(eligible(&f, BRIEF), Err(Refusal::Unpersuaded));
        f.duty = true;
        assert_eq!(assess_graded(Some(&f), BRIEF, 5, 1), Err(Refusal::Duty));
    }
}
