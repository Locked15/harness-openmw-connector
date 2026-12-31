//! The adapter, not Character, interprets engine-only values and performs checks.
use super::{Job, Kind, Request, decode, lines::Budget, locale};
use crate::connectors::morrowind::{
    appearance::{self, Attitude, Coverage, Item},
    negotiation::{Approach, Encounter, Evidence, Speaker},
};
use crate::providers::Provider;
use std::time::Instant;

#[derive(Default)]
pub(super) struct Snapshot {
    pub actor: String,
    player: Speaker,
    disposition: i16,
    resistance: i16,
    faction: String,
    items: Vec<Item>,
}

impl Snapshot {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let fields: Vec<_> = text.split(' ').collect();
        let [
            actor,
            speech,
            personality,
            intelligence,
            reputation,
            disposition,
            resistance,
            faction,
        ] = fields.as_slice()
        else {
            return None;
        };
        let actor = decode(actor, 512)?;
        if actor.is_empty() {
            return None;
        }
        Some(Self {
            actor,
            player: Speaker {
                speech: speech.parse().ok()?,
                personality: personality.parse().ok()?,
                intelligence: intelligence.parse().ok()?,
                reputation: reputation.parse().ok()?,
                appearance: 0,
            },
            disposition: disposition.parse().ok()?,
            resistance: resistance.parse().ok()?,
            faction: if *faction == "-" {
                String::new()
            } else {
                decode(faction, 512)?
            },
            items: vec![],
        })
    }
    pub(super) fn equip(&mut self, text: &str) -> Option<()> {
        let fields: Vec<_> = text.split(' ').collect();
        let [slot, value, power, condition, id] = fields.as_slice() else {
            return None;
        };
        let item = Item {
            slot: slot.parse().ok()?,
            value: value.parse().ok()?,
            power: power.parse().ok()?,
            condition: condition.parse().ok()?,
            id: decode(id, 512)?,
        };
        if item.slot > 18
            || item.condition > 100
            || item.id.is_empty()
            || self.items.iter().any(|i| i.slot == item.slot)
        {
            return None;
        }
        self.items.push(item);
        Some(())
    }
    fn impression(&self) -> appearance::Impression {
        appearance::assess(&self.items, &self.faction)
    }
    fn reaction(&self) -> &'static str {
        let view = self.impression();
        match view.coverage {
            Coverage::Bare => "look.bare",
            Coverage::Partial => "look.partial",
            _ if view.suspicion => "look.conflict",
            _ if view.disguise.is_some() => match view.attitude {
                Attitude::Friendly => "look.friendly",
                Attitude::Hostile => "look.hostile",
                Attitude::Unknown => "look.uniform",
            },
            _ if view.bonus >= 5 => "look.fine",
            _ => "look.plain",
        }
    }
}

pub(super) enum Mode {
    Look,
    Check(Approach),
}

pub(super) fn intent(request: &Request) -> Option<Mode> {
    if request.kind == Kind::Look {
        return Some(Mode::Look);
    }
    if request.kind != Kind::Ask || request.actions.iter().any(|a| a.kind == "choice") {
        return None;
    }
    let words = locale::normalize(&request.query);
    if locale::mentions(&words, "social_intent.look") {
        return Some(Mode::Look);
    }
    if locale::mentions(&words, "intent.negative") {
        return None;
    }
    for (name, approach) in [
        ("delegate", Approach::Delegate),
        ("threat", Approach::Threat),
        ("bribe", Approach::Bribe),
        ("exchange", Approach::Exchange),
        ("authority", Approach::Authority),
        ("favor", Approach::Favor),
        ("haggle", Approach::Haggle),
        ("appeal", Approach::Appeal),
    ] {
        if locale::mentions(&words, &format!("social_intent.{name}")) {
            return Some(Mode::Check(approach));
        }
    }
    None
}

pub(super) fn line(job: &Job, provider: &Provider, budget: &mut Budget) -> String {
    let line = |key| locale::text(job.english, key).to_owned();
    let Some(state) = job.request.state.as_ref() else {
        return line("social.unavailable");
    };
    let Some(Mode::Check(approach)) = intent(&job.request) else {
        let message = state.reaction();
        if job.request.kind == Kind::Look && message == "look.plain" {
            return String::new();
        }
        return line(message);
    };
    if !job
        .request
        .actions
        .iter()
        .any(|a| matches!(a.kind.as_str(), "travel" | "barter"))
    {
        return line("social.unavailable");
    }
    let view = state.impression();
    let mut player = state.player;
    player.appearance = view.bonus;
    let mut argument = 0;
    if matches!(approach, Approach::Haggle | Approach::Appeal)
        && matches!(provider, Provider::LiteLLM(_))
        && let Some(timeout) = job.deadline.checked_duration_since(Instant::now())
        && !timeout.is_zero()
        && budget.reserve()
    {
        println!("dialogue kind=game_master live_attempt={}", budget.attempts);
        argument = provider
            .score_argument(&job.request.query, timeout)
            .unwrap_or_default();
    }
    // A request receives one roll. A duplicate snapshot cannot reroll.
    use std::hash::{BuildHasher, RandomState};
    let roll = (RandomState::new().hash_one(&job.request.id) % 100 + 1) as u8;
    let scene = Encounter {
        actor: state.actor.clone(),
        scene: job.request.id.clone(),
        player,
        companion: None,
        companion_agrees: false,
        disposition: state.disposition,
        resistance: state.resistance,
        suspicious: view.suspicion,
        trust: job.trust,
        evidence: Evidence::Unverified,
        approach,
        service: true,
        argument,
        roll,
    };
    match scene.evaluate() {
        Ok(advice) => line(&advice.line),
        Err(_) => line("social.unavailable"),
    }
}
