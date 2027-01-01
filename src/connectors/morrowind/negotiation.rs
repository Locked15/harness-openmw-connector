//! Read-only negotiation. A native service remains the only source of offers and prices.
use crate::services::tools::{
    Call, Context, Descriptor, Error, Kind, Limits, Outcome, Registry, Scope, Tool,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    #[default]
    Unverified,
    Corroborated,
    Contradicted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Approach {
    Appeal,
    Authority,
    Threat,
    Bribe,
    Haggle,
    Exchange,
    Favor,
    Delegate,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Speaker {
    pub speech: i16,
    pub personality: i16,
    pub intelligence: i16,
    pub reputation: i16,
    pub appearance: i16,
}

impl Speaker {
    /// Common social contest before any situation-specific modifiers.
    pub(super) fn opposed_score(self, disposition: i16, resistance: i16) -> i16 {
        let stat = |v: i16| v.clamp(0, 100);
        let skill = (3 * stat(self.speech) + stat(self.personality) + stat(self.intelligence)) / 5;
        skill + (stat(disposition) - 50) / 2 - (stat(resistance) - 50) / 2
            + self.reputation.clamp(-50, 50) / 5
    }
}

#[derive(Clone, Debug)]
pub struct Encounter {
    pub actor: String,
    pub scene: String,
    pub player: Speaker,
    pub companion: Option<Speaker>,
    pub companion_agrees: bool,
    pub disposition: i16,
    pub resistance: i16,
    pub suspicious: bool,
    pub trust: i16,
    pub evidence: Evidence,
    pub approach: Approach,
    pub service: bool,
    pub argument: i16,
    pub roll: u8,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Advice {
    pub line: String,
    pub willing: bool,
    pub threshold: u8,
}

#[derive(Clone, Copy)]
enum Step {
    Read,
    Opposed,
    Claim,
    Negotiate,
}

impl Step {
    fn name(self) -> &'static str {
        match self {
            Self::Read => "morrowind.inspect_speaker",
            Self::Opposed => "morrowind.opposed_check",
            Self::Claim => "morrowind.evaluate_claim",
            Self::Negotiate => "morrowind.negotiate_price",
        }
    }

    fn call(self) -> Call {
        Call {
            id: self.name().to_owned(),
            name: self.name().to_owned(),
            version: 1,
            input: json!({}),
        }
    }
}

struct Negotiation(Step, Encounter);

impl Encounter {
    fn speaker(&self) -> Option<Speaker> {
        if self.approach == Approach::Delegate {
            self.companion.filter(|_| self.companion_agrees)
        } else {
            Some(self.player)
        }
    }

    // Connector balance only. An argument never alters a game fact or overrides a refusal.
    fn threshold(&self, speaker: Speaker) -> u8 {
        let base = speaker.opposed_score(self.disposition, self.resistance)
            + self.trust.clamp(-20, 20)
            - if self.suspicious { 15 } else { 0 }
            + speaker.appearance.clamp(-20, 20);
        super::quality::resolve(base, self.argument, self.roll).chance
    }

    pub fn register(&self, registry: &mut Registry) -> Result<(), Error> {
        for step in [Step::Read, Step::Opposed, Step::Claim, Step::Negotiate] {
            registry.register(Negotiation(step, self.clone()))?;
        }
        Ok(())
    }

    pub fn evaluate(&self) -> Result<Advice, Error> {
        let mut registry = Registry::default();
        self.register(&mut registry)?;
        let scope = Scope {
            actor: self.actor.clone(),
            scene: self.scene.clone(),
            permissions: BTreeSet::from(["social.read".into()]),
            ..Scope::default()
        };
        let result = registry
            .session(scope, Limits::default())
            .execute(Step::Negotiate.call())?
            .output;
        Ok(Advice {
            line: result["line"]
                .as_str()
                .ok_or(Error::InvalidOutput)?
                .to_owned(),
            willing: result["willing"].as_bool().ok_or(Error::InvalidOutput)?,
            threshold: result["threshold"].as_u64().ok_or(Error::InvalidOutput)? as u8,
        })
    }

    fn decision(&self, willing: bool) -> &'static str {
        match self.approach {
            Approach::Delegate if self.speaker().is_none() => "social.no_delegate",
            Approach::Authority | Approach::Favor if self.evidence == Evidence::Contradicted => {
                "social.contradiction"
            }
            Approach::Authority | Approach::Favor if self.evidence == Evidence::Unverified => {
                "social.need_proof"
            }
            Approach::Bribe => "social.bribe",
            Approach::Exchange => "social.exchange",
            Approach::Threat => "social.threat",
            _ if !willing => "social.refuse",
            _ => "social.native_offer",
        }
    }
}

impl Tool for Negotiation {
    fn descriptor(&self) -> Descriptor {
        let name = self.0.name().to_owned();
        Descriptor {
            description: format!("tool.{name}"),
            version: 1,
            provider: "morrowind".into(),
            name,
            permissions: BTreeSet::from(["social.read".into()]),
            output: [
                ("line".into(), Kind::Text),
                ("threshold".into(), Kind::Integer),
                ("willing".into(), Kind::Boolean),
            ]
            .into(),
            poi: matches!(self.0, Step::Negotiate).then(|| "poi.negotiate".into()),
            ..Descriptor::default()
        }
    }
    fn available(&self, scope: &Scope) -> bool {
        scope.actor == self.1.actor && scope.scene == self.1.scene && self.1.service
    }
    fn invoke(&self, _: &Value, ctx: &mut Context<'_>) -> Result<Outcome, Error> {
        let state = &self.1;
        let result = |line: &str, threshold: u8, willing: bool| {
            Ok(Outcome {
                output: json!({"line":line,"threshold":threshold,"willing":willing}),
                events: vec![],
            })
        };
        match self.0 {
            Step::Read => result(
                "social.assess",
                state.speaker().map_or(0, |s| state.threshold(s)),
                false,
            ),
            Step::Opposed => {
                if !(1..=100).contains(&state.roll) {
                    return Err(Error::InvalidInput);
                }
                let info = ctx.call(Step::Read.call())?;
                let threshold = info.output["threshold"]
                    .as_u64()
                    .ok_or(Error::InvalidOutput)? as u8;
                result("social.assess", threshold, state.roll <= threshold)
            }
            Step::Claim => {
                if state.speaker().is_none()
                    || (matches!(state.approach, Approach::Authority | Approach::Favor)
                        && state.evidence != Evidence::Corroborated)
                {
                    return result(state.decision(false), 0, false);
                }
                ctx.call(Step::Opposed.call())
            }
            Step::Negotiate => {
                let check = ctx.call(Step::Claim.call())?;
                let willing = check.output["willing"] == true;
                let line = state.decision(willing);
                result(
                    line,
                    check.output["threshold"]
                        .as_u64()
                        .ok_or(Error::InvalidOutput)? as u8,
                    willing && line == "social.native_offer",
                )
            }
        }
    }
    fn verify(&self, _: &Scope, _: &Value, out: &Outcome) -> bool {
        let expected = self.1.speaker().map_or(0, |s| self.1.threshold(s));
        let eligible = self.1.speaker().is_some()
            && (!matches!(self.1.approach, Approach::Authority | Approach::Favor)
                || self.1.evidence == Evidence::Corroborated);
        let threshold = if eligible || matches!(self.0, Step::Read | Step::Opposed) {
            expected
        } else {
            0
        };
        let success = self.1.roll <= threshold && self.1.roll > 0;
        let (key, pass) = match self.0 {
            Step::Read => ("social.assess", false),
            Step::Opposed => ("social.assess", success),
            Step::Claim if eligible => ("social.assess", success),
            Step::Claim | Step::Negotiate => {
                let key = self.1.decision(success);
                (key, success && key == "social.native_offer")
            }
        };
        out.events.is_empty()
            && out.output == json!({"line":key,"threshold":threshold,"willing":pass})
    }
}
