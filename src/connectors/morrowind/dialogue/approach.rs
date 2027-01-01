//! Only a player submission may request a check. Model output never names an action.
use super::{
    Job, Kind, Request, lines::Budget, locale, route, settings::Settings, social, theft, world,
};
use crate::{
    connectors::morrowind::{
        negotiation::Approach,
        quality,
        willingness::{self, FollowFacts, Reason},
    },
    providers::Provider,
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Check {
    Social(&'static str),   // read-only negotiations
    Physical(&'static str), // legacy two-phase offer
    Taunt,
    Admire,
    Follow,
    Stop,
    Strike,
    Theft(&'static str),
    Unsupported,
}

impl Check {
    pub fn key(self) -> &'static str {
        match self {
            Self::Social(action) | Self::Physical(action) => action,
            Self::Taunt => "taunt",
            Self::Admire => "admire",
            Self::Follow => "follow",
            Self::Stop => "stop",
            Self::Strike => "strike",
            Self::Theft(_) => "theft",
            Self::Unsupported => "refuse",
        }
    }
}

fn phrase<'a>(r: &'a Request, facts: Option<&Settings>) -> &'a str {
    let q = r.query.trim();
    if let Some((name, rest)) = q.split_once([',', '!'])
        && (name.trim().eq_ignore_ascii_case(&r.npc)
            || facts.and_then(|s| s.facts.as_ref()).is_some_and(|s| {
                super::mentions_npc(&s.actor, &r.npc, name.trim())
                    && name.split_whitespace().count() == 1
            }))
    {
        return rest.trim();
    }
    q
}

pub(super) fn classify(r: &Request, native: bool, options: Option<&Settings>) -> Option<Check> {
    if r.kind != Kind::Ask
        || r.actions.iter().any(|a| a.kind == "choice")
        || route::quoted(&r.query)
    {
        return None;
    }
    let q = phrase(r, options);
    let words = locale::normalize(q);
    let has = |k| locale::mentions(&words, k);
    let starts = |key| {
        locale::terms(key).any(|verb| {
            words
                .strip_prefix(verb)
                .is_some_and(|tail| tail.starts_with(' '))
        })
    };
    if q.contains(['[', ']']) {
        if !native {
            return world::effort(r).map(Check::Physical);
        }
        let single = q.starts_with('[')
            && q.ends_with(']')
            && !q[1..q.len() - 1].contains(['[', ']', '?', '？'])
            && !has("world_intent.throw")
            && !has("intent.negative")
            && !has("check.hypothetical")
            && !has("skeptic.report")
            && !has("skeptic.other_target");
        if !single {
            return Some(Check::Unsupported);
        }
        // Never infer an attack from mentioning a weapon, a profession or a third party.
        if has("world_intent.strike") {
            let smith = options.and_then(|s| s.facts.as_ref()).is_some_and(|f| {
                locale::terms("skeptic.smith_records").any(|id| id == f.actor) || f.smith
            });
            let targeted = (has("check.strike_you") && !has("skeptic.smith"))
                || (smith && has("check.strike_smith") && !has("check.strike_you"));
            return Some(
                if targeted
                    && has("world_noun.axe")
                    && starts("check.grab")
                    && !has("check.steal")
                    && !has("check.ambiguous")
                {
                    Check::Strike
                } else {
                    Check::Unsupported
                },
            );
        }
        return Some(if starts("check.steal") {
            theft::item_id(&words)
                .map(Check::Theft)
                .unwrap_or(Check::Unsupported)
        } else {
            Check::Unsupported
        });
    }
    if native && (q == "/stop" || super::exact_command("voice.command.stop", &words)) {
        return Some(Check::Stop);
    }
    if willingness::requested(q) {
        return Some(Check::Follow);
    }
    if has("intent.negative") || has("skeptic.report") {
        return None;
    }
    if !q.contains(['?', '？'])
        && (r.actions.iter().any(|a| a.kind == "persuasion")
            || (native && options.is_some_and(|o| o.field)))
    {
        let insult = has("check.taunt") || locale::terms("world_intent.insult").any(|v| v == words);
        let compliment = has("check.admire");
        if insult != compliment {
            return Some(if insult { Check::Taunt } else { Check::Admire });
        }
    }
    match social::intent(r)? {
        social::Mode::Look => None,
        social::Mode::Check(a) => Some(Check::Social(match a {
            Approach::Appeal => "persuade",
            Approach::Haggle => "haggle",
            Approach::Bribe => "bribe",
            Approach::Exchange => "exchange",
            Approach::Threat => "intimidate",
            Approach::Delegate => "delegate",
            Approach::Authority => "invoke_authority",
            Approach::Favor => "recall_favor",
        })),
    }
}

pub(super) fn grade(job: &Job, provider: &Provider, budget: &mut Budget) -> i16 {
    let Some(check) = job.check else {
        return 0;
    };
    if matches!(check, Check::Stop | Check::Unsupported)
        || !matches!(provider, Provider::LiteLLM(_))
    {
        return 0;
    }
    let Some(time) = job.deadline.checked_duration_since(Instant::now()) else {
        return 0;
    };
    if time.is_zero() || !budget.reserve() {
        return 0;
    }
    let visible = job
        .request
        .actions
        .iter()
        .take(10)
        .map(|a| a.label.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let context = format!(
        "Listener {}. Scene {}. Nearby axe count {:?}. Visible options {}.",
        job.request.npc,
        if job.native {
            job.request.context.as_str()
        } else {
            ""
        },
        job.options.as_ref().and_then(|o| o.axes),
        visible
    );
    provider
        .score_approach(
            check.key(),
            &job.request.query,
            &context.chars().take(450).collect::<String>(),
            time.min(Duration::from_millis(2100)),
        )
        .inspect(|score| eprintln!("assessment action={} score={score}", check.key()))
        .unwrap_or_else(|error| {
            eprintln!("assessment action={} neutral={error}", check.key());
            0
        })
}

pub(super) fn actor(job: &Job) -> &str {
    job.options
        .as_ref()
        .and_then(|s| s.facts.as_ref())
        .map(|f| f.actor.as_str())
        .or_else(|| job.request.state.as_ref().map(|s| s.actor.as_str()))
        .unwrap_or(&job.request.npc)
}

pub(super) fn result(job: &Job, grade: i16) -> Option<(String, String)> {
    let check = job.check?;
    if matches!(check, Check::Social(_) | Check::Physical(_)) {
        return None;
    }
    let say = |k| locale::text(job.english, k).to_owned();
    let refuse = |k| Some((say(k), String::new()));
    if check == Check::Unsupported {
        return refuse("check.unsupported");
    }
    let Some(opts) = &job.options else {
        return refuse("social.unavailable");
    };
    let (Some([speech, personality, reputation, disposition]), Some(f)) =
        (opts.style, opts.facts.as_ref())
    else {
        return refuse("social.unavailable");
    };
    let cap = |v: i16| v.clamp(0, 100);
    let roll = quality::roll(&f.actor, check.key());
    let impression = job
        .request
        .state
        .as_ref()
        .map_or(0, |s| s.player.appearance);
    let base = match check {
        Check::Taunt | Check::Admire => {
            if f.busy {
                return refuse("voice.refusal.busy");
            }
            let emotional = if check == Check::Taunt {
                50 - cap(disposition)
            } else {
                cap(disposition) - 50
            };
            (50 + (cap(speech) - cap(f.resistance)) / 2
                + (cap(personality) - 50) / 5
                + emotional / 6
                + impression
                + reputation.clamp(-50, 50) / 5)
                .clamp(0, 100)
        }
        Check::Strike => {
            match opts.axes {
                Some(0) => return refuse("check.no_axe"),
                Some(1) => (),
                _ => return refuse("check.unsupported"),
            }
            let Some([skill, strength]) = f.combat else {
                return refuse("check.unsupported");
            };
            (35 + (2 * cap(skill) + cap(strength)) / 5 - cap(f.resistance) / 6).clamp(0, 100)
        }
        Check::Theft(_) => (20 + (3 * cap(f.sneak) + cap(f.intelligence)) / 5
            - cap(f.resistance) / 4)
            .clamp(0, 100),
        Check::Stop => 100,
        Check::Follow => {
            let facts = FollowFacts {
                disposition,
                speech,
                personality,
                intelligence: f.intelligence,
                reputation,
                resistance: f.resistance,
                busy: f.busy,
                duty: f.duty,
                has_motive: f.favor,
                repeated_theft: f.theft,
                observed_danger: false,
                observed_problem: false,
            };
            match willingness::eligible(&facts, phrase(&job.request, Some(opts))) {
                Ok((Reason::Favor | Reason::KnownTheft, score)) => {
                    (score + impression).clamp(0, 100)
                }
                Ok(_) => return refuse("voice.refusal.no_motive"),
                Err(reason) => {
                    let key = serde_json::to_value(reason).ok()?;
                    return refuse(&format!("voice.refusal.{}", key.as_str()?));
                }
            }
        }
        _ => return None,
    };
    let out = quality::resolve(base, grade, roll);
    let item = if let Check::Theft(id) = check {
        format!(" {id}")
    } else if check == Check::Strike {
        " axe".to_string()
    } else {
        String::new()
    };
    let key = match (check, out.success) {
        (Check::Taunt, true) => "check.taunt_ok",
        (Check::Taunt, false) => "check.taunt_fail",
        (Check::Admire, true) => "check.admire_ok",
        (Check::Admire, false) => "check.admire_fail",
        (Check::Follow, true) => "line.follow_check",
        (Check::Follow, false) => "voice.refusal.unpersuaded",
        (Check::Stop, _) => "check.stop_request",
        (Check::Strike, true) if job.field => "field.strike_attempt",
        (Check::Strike, true) => "check.strike_attempt",
        (Check::Strike, false) => "check.failed",
        (Check::Theft(_), true) if job.field => "field.inspect",
        (Check::Theft(_), true) => "check.inspect",
        (Check::Theft(_), false) => "check.failed",
        _ => return None,
    };
    let event = format!(
        "result.v1 {} {grade} {} {roll}{item}",
        check.key(),
        out.chance
    );
    Some((say(key), event))
}
