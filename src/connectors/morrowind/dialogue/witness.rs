//! An actor's own bounded evidence. Text, player claims, bounties and
//! aggression cannot create an observation or identify an attacker.
use super::{Answer, Job, Kind, locale, route};

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub(super) enum Evidence {
    Victim,
    Hurt,
    Seen,
    Glimpse,
    Heard,
    Pickup,
}

impl Evidence {
    fn key(self) -> &'static str {
        match self {
            Self::Victim => "evidence.victim",
            Self::Hurt => "evidence.hurt",
            Self::Seen => "evidence.seen",
            Self::Glimpse => "evidence.glimpse",
            Self::Heard => "evidence.heard",
            Self::Pickup => "evidence.pickup",
        }
    }
}

#[derive(Clone, Eq, PartialEq, Debug, Default)]
pub(super) struct Observations(Vec<(i32, Evidence)>);

impl Observations {
    pub(super) fn parse(scope: &str, raw: &str) -> Option<Self> {
        let payload = raw
            .strip_prefix("w1:")?
            .strip_prefix(scope)?
            .strip_prefix(':')?;
        let mut events = Vec::new();
        if !payload.is_empty() {
            for event in payload.split(';') {
                let (key, fact) = event.split_once(',')?;
                let id: i32 = key.parse().ok()?;
                if id <= 0
                    || id.to_string() != key
                    || events.len() >= 4
                    || events.last().is_some_and(|&(prev, _)| id <= prev)
                {
                    return None;
                }
                let observation = match fact {
                    "hit,victim" => Evidence::Victim,
                    "hit,hurt" => Evidence::Hurt,
                    "hit,seen" => Evidence::Seen,
                    "hit,glimpse" => Evidence::Glimpse,
                    "hit,heard" => Evidence::Heard,
                    "take,seen" => Evidence::Pickup,
                    _ => return None,
                };
                events.push((id, observation));
            }
        }
        Some(Self(events))
    }

    fn reply_key(&self, words: &str) -> Option<&'static str> {
        let matches = |key| locale::terms(key).any(|phrase| phrase == words);
        let hit = matches("evidence_query.hit");
        let taken = matches("evidence_query.take");
        let general = matches("evidence_query.recent");
        if (!hit && !taken && !general) || (hit && taken) {
            return None;
        }
        Some(
            self.0
                .iter()
                .rev()
                .map(|(_, e)| *e)
                .find(|e| general || (*e == Evidence::Pickup) == taken)
                .map_or("evidence.unknown", Evidence::key),
        )
    }

    pub(super) fn context(&self, english: bool) -> Vec<&'static str> {
        self.0
            .iter()
            .map(|(_, e)| locale::text(english, e.key()))
            .collect()
    }
}

// For a direct question, use a localized account with precisely the knowledge
// the NPC has. Never let a model turn a noise into an accusation.
pub(super) fn answer(job: &Job) -> Option<Answer> {
    if !job.native
        || job.request.kind != Kind::Ask
        || job.index.is_some()
        || job.check.is_some()
        || job.request.query.contains(['[', ']'])
        || route::quoted(&job.request.query)
    {
        return None;
    }
    let evidence = job.options.as_ref()?.observations.as_ref()?;
    let question = job
        .request
        .query
        .trim_end_matches(['?', '!', '.', ' ', '？'])
        .rsplit(['!', '.', '?'])
        .next()?;
    let words = locale::normalize(question);
    let key = evidence.reply_key(&words)?;
    eprintln!("observation kind={key}");
    Some(Answer {
        text: locale::text(job.english, key).to_owned(),
        source: "observation",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_ordered_and_bound_to_instance() {
        for bad in [
            "w1:1:32:1,hit,seen",
            "w1:2:31:1,hit,seen",
            "w1:1:31:1,take,heard",
            "w1:1:31:1,hit,victim;1,hit,seen",
            "w1:1:31:7,hit,hurt;2,hit,victim",
            "w1:1:31:2,hit,heard,player",
            "w1:1:31:0,hit,seen",
            "w1:1:31:01,hit,seen",
            "w1:1:31:2147483648,hit,seen",
            "w1:1:31:1,hit,seen;",
            "w1:1:31:1,hit,seen;2,hit,seen;3,hit,seen;4,hit,seen;5,hit,seen",
        ] {
            assert!(Observations::parse("1:31", bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn actor_knows_only_the_relevant_event() {
        let parse = |s: &str| Observations::parse("1:31", &format!("w1:1:31:{s}")).unwrap();
        let log = parse("2,hit,seen;4,hit,heard;9,take,seen");
        assert_eq!(log.reply_key("what did you see"), Some("evidence.pickup"));
        assert_eq!(log.reply_key("кто ударил"), Some("evidence.heard"));
        assert_eq!(log.reply_key("who stole it"), Some("evidence.pickup"));
        assert_eq!(log.reply_key("what happened to the dwarves"), None);
        assert_eq!(log.reply_key("who hit the jarl last year"), None);
        assert_eq!(log.reply_key("who stole a royal crown"), None);
        assert_eq!(
            parse("1,hit,hurt").reply_key("кто украл"),
            Some("evidence.unknown")
        );
        assert_eq!(
            parse("").reply_key("what did you hear"),
            Some("evidence.unknown")
        );
        for (s, key) in [
            ("victim", "evidence.victim"),
            ("hurt", "evidence.hurt"),
            ("seen", "evidence.seen"),
            ("glimpse", "evidence.glimpse"),
            ("heard", "evidence.heard"),
        ] {
            let item = parse(&format!("1,hit,{s}"));
            assert_eq!(item.reply_key("did you see the fight"), Some(key));
            assert_ne!(item.context(true), item.context(false));
        }
    }
}
