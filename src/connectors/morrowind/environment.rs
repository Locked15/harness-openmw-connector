//! Two-phase interaction with a live OpenMW reference. A tool can authorize a
//! request, but only a matching engine receipt can establish a world fact.
use crate::services::{
    social::{self, Content, EventV1, Sense, Social, Version},
    tools::{Call, Context, Descriptor, Error, Kind, Limits, Outcome, Registry, Scope, Tool},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const TTL: Duration = Duration::from_secs(15);
type Position = [f64; 3];

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub uid: String,
    pub record_id: String,
    pub name: String,
    pub position: Position,
    pub owner: String,
    pub allowed: bool,
    pub weight: f64,
    /// Engine checks visibility, singleton count, scripts and portability.
    pub can_take: bool,
    pub can_throw: bool,
    #[serde(default)]
    pub can_strike: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub uid: String,
    pub record_id: String,
    pub position: Position,
    pub hp: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Snapshot {
    pub version: Version,
    pub id: String,
    pub cell: String,
    pub player: Position,
    pub target: Target,
    pub items: Vec<Item>,
}

fn token(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

fn distance(a: Position, b: Position) -> f64 {
    a.into_iter()
        .zip(b)
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f64>()
        .sqrt()
}

impl Snapshot {
    pub fn parse(line: &str) -> Result<Self, Error> {
        let line = line.trim();
        let data = if let Some(hex) = line.strip_prefix("scene.v1 ") {
            let bytes = hex.as_bytes();
            if !bytes.len().is_multiple_of(2) || bytes.len() > 2_097_152 {
                return Err(Error::InvalidInput);
            }
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&[a, b]| {
                    let hi = char::from(a).to_digit(16)?;
                    let lo = char::from(b).to_digit(16)?;
                    Some((hi * 16 + lo) as u8)
                })
                .collect::<Option<Vec<_>>>()
                .ok_or(Error::InvalidInput)?
        } else {
            line.as_bytes().to_vec()
        };
        let scene: Self = serde_json::from_slice(&data).map_err(|_| Error::InvalidInput)?;
        scene.validate()?;
        Ok(scene)
    }

    fn validate(&self) -> Result<(), Error> {
        let mut ids = BTreeSet::new();
        if !token(&self.id)
            || self.cell.trim().is_empty()
            || !token(&self.target.uid)
            || self.target.record_id.trim().is_empty()
            || self.target.hp <= 0.0
            || !self.target.hp.is_finite()
            || !distance(self.player, self.target.position).is_finite()
            || self.items.iter().any(|i| {
                !token(&i.uid)
                    || i.uid == self.target.uid
                    || !ids.insert(&i.uid)
                    || i.record_id.trim().is_empty()
            })
        {
            return Err(Error::InvalidInput);
        }
        Ok(())
    }

    fn select(&self, intent: &Intent) -> Result<&Item, Error> {
        self.validate()?;
        let item = self
            .items
            .iter()
            .find(|i| i.uid == intent.uid)
            .ok_or(Error::Unavailable)?;
        if !item.can_take
            || !item.weight.is_finite()
            || item.weight < 0.
            || !(0.0..=180.0).contains(&distance(self.player, item.position))
            || (matches!(intent.verb, Verb::Move | Verb::Throw)
                && (!item.can_throw || item.weight <= 0. || item.weight > 5.))
            || (intent.verb == Verb::Strike
                && (!item.can_strike || distance(self.player, self.target.position) > 200.))
            || (intent.verb == Verb::Throw && distance(self.player, self.target.position) > 1050.)
        {
            return Err(Error::Unavailable);
        }
        Ok(item)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verb {
    Take,
    Move,
    Throw,
    Strike,
}

impl Verb {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Take => "take",
            Self::Move => "move",
            Self::Throw => "throw",
            Self::Strike => "strike",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    pub verb: Verb,
    pub uid: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Denied,
    Taken,
    Moved,
    Miss,
    Hit,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Witness {
    pub uid: String,
    pub record_id: String,
    pub seen: bool,
    pub heard: bool,
    pub impact_seen: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub version: Version,
    pub id: String,
    pub verb: Verb,
    pub uid: String,
    pub status: Status,
    #[serde(default)]
    pub reason: String,
    pub cell: String,
    pub record_id: String,
    pub same_instance: bool,
    pub removed: bool,
    pub inventory_delta: i32,
    pub position: Position,
    pub theft: bool,
    pub hit_uid: String,
    pub hp_before: f64,
    pub hp_after: f64,
    pub dead: bool,
    pub witnesses: Vec<Witness>,
}

impl Receipt {
    pub fn parse(json: &str) -> Result<Self, Error> {
        let mut data: Value = serde_json::from_str(json).map_err(|_| Error::InvalidOutput)?;
        // A refusal may omit evidence. Never synthesize missing evidence for success.
        if data["status"] == "denied" {
            let fields = data.as_object_mut().ok_or(Error::InvalidOutput)?;
            for (key, value) in json!({
                "cell":"", "recordId":"", "sameInstance":false, "removed":false,
                "inventoryDelta":0, "position":[0,0,0], "theft":false, "hitUid":"",
                "hpBefore":0, "hpAfter":0, "dead":false, "witnesses":[]
            })
            .as_object()
            .unwrap()
            {
                fields.entry(key).or_insert_with(|| value.clone());
            }
        }
        serde_json::from_value(data).map_err(|_| Error::InvalidOutput)
    }
}

#[derive(Debug, Clone)]
struct Proposal {
    id: String,
    cell: String,
    target: Target,
    item: Item,
    verb: Verb,
}

impl Proposal {
    fn input(&self) -> Value {
        json!({
            "request": self.id, "uid": self.item.uid, "record": self.item.record_id,
            "owner": self.item.owner, "theft": !self.item.allowed, "target": self.target.uid,
        })
    }

    fn command(&self) -> String {
        format!(
            "action.v1 {} {} {}",
            self.id,
            self.verb.as_str(),
            self.item.uid
        )
    }
}

impl Tool for Proposal {
    fn descriptor(&self) -> Descriptor {
        let name = format!("environment.{}", self.verb.as_str());
        let mut permissions = BTreeSet::from([name.clone()]);
        if !self.item.allowed {
            permissions.insert("environment.theft".into());
        }
        if matches!(self.verb, Verb::Throw | Verb::Strike) {
            permissions.insert("environment.harm".into());
        }
        Descriptor {
            description: name.clone(),
            poi: Some(name.clone()),
            name,
            provider: "morrowind".into(),
            version: 1,
            input: [
                ("request", Kind::Text),
                ("uid", Kind::Text),
                ("record", Kind::Text),
                ("owner", Kind::Text),
                ("theft", Kind::Boolean),
                ("target", Kind::Text),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
            output: [("command".into(), Kind::Text)].into(),
            permissions,
            consent: true,
            effects: ["environment.request".into()].into(),
            ..Descriptor::default()
        }
    }

    fn available(&self, scope: &Scope) -> bool {
        scope.actor == "player" && scope.scene == self.cell
    }

    fn invoke(&self, input: &Value, _: &mut Context<'_>) -> Result<Outcome, Error> {
        if input != &self.input() {
            return Err(Error::Denied);
        }
        Ok(Outcome {
            output: json!({"command":self.command()}),
            events: vec![],
        })
    }

    fn verify(&self, _: &Scope, _: &Value, outcome: &Outcome) -> bool {
        outcome.output["command"] == self.command()
    }
}

#[derive(Debug)]
pub struct Plan {
    proposal: Proposal,
    created: Instant,
    issued: OnceLock<()>,
    settled: OnceLock<()>,
}

pub fn plan(scene: &Snapshot, intent: Intent) -> Result<Plan, Error> {
    let item = scene.select(&intent)?;
    Ok(Plan {
        proposal: Proposal {
            id: scene.id.clone(),
            cell: scene.cell.clone(),
            target: scene.target.clone(),
            item: item.clone(),
            verb: intent.verb,
        },
        created: Instant::now(),
        issued: OnceLock::new(),
        settled: OnceLock::new(),
    })
}

impl Plan {
    pub fn call(&self) -> Call {
        Call {
            id: self.proposal.id.clone(),
            name: self.proposal.descriptor().name,
            version: 1,
            input: self.proposal.input(),
        }
    }

    /// The host may further restrict these permissions. No consent is pre-granted.
    pub fn scope(&self) -> Scope {
        Scope {
            actor: "player".into(),
            scene: self.proposal.cell.clone(),
            permissions: self.proposal.descriptor().permissions,
            ..Scope::default()
        }
    }

    /// Authorize exactly one command. OpenMW must recheck the live reference
    /// and ownership before applying it, even when the host reuses the preview.
    pub fn issue(&self, scene: &Snapshot, scope: &Scope) -> Result<String, Error> {
        let p = &self.proposal;
        if self.created.elapsed() >= TTL {
            return Err(Error::Timeout);
        }
        let current = scene.select(&Intent {
            verb: p.verb,
            uid: p.item.uid.clone(),
        })?;
        if scene.id != p.id
            || scene.cell != p.cell
            || scene.target.uid != p.target.uid
            || scene.target.record_id != p.target.record_id
            || current != &p.item
        {
            return Err(Error::Unavailable);
        }
        let mut registry = Registry::default();
        registry.register(p.clone())?;
        let result = registry
            .session(scope.clone(), Limits::default())
            .execute(self.call())?;
        let command = result.output["command"].as_str().ok_or(Error::Unverified)?;
        self.issued.set(()).map_err(|_| Error::Duplicate)?;
        Ok(command.to_owned())
    }

    pub fn verify(&self, r: &Receipt) -> Result<Confirmed, Error> {
        let p = &self.proposal;
        if self.issued.get().is_none() || r.id != p.id || r.verb != p.verb || r.uid != p.item.uid {
            return Err(Error::Unverified);
        }
        self.settled.set(()).map_err(|_| Error::Duplicate)?;
        if self.created.elapsed() >= TTL {
            return Err(Error::Timeout);
        }
        let partial = r.status == Status::Denied
            && p.verb == Verb::Strike
            && r.removed
            && r.inventory_delta == 1;
        if r.status == Status::Denied && !partial {
            return Err(if r.removed || r.inventory_delta != 0 {
                Error::Unverified
            } else {
                Error::Denied
            });
        }
        if r.cell != p.cell
            || r.record_id != p.item.record_id
            || r.theft == p.item.allowed
            || !r.position.into_iter().all(f64::is_finite)
        {
            return Err(Error::Unverified);
        }
        let status_ok = matches!(
            (p.verb, r.status),
            (Verb::Take, Status::Taken)
                | (Verb::Move, Status::Moved)
                | (Verb::Throw | Verb::Strike, Status::Miss | Status::Hit)
        );
        let inventory = matches!(p.verb, Verb::Take | Verb::Strike);
        let object_ok = if inventory {
            r.removed && r.inventory_delta == 1
        } else {
            !r.removed
                && r.inventory_delta == 0
                && r.same_instance
                && distance(p.item.position, r.position) > 0.01
        };
        if (!status_ok && !partial) || !object_ok {
            return Err(Error::Unverified);
        }
        let hit = r.status == Status::Hit;
        if hit {
            if r.hit_uid != p.target.uid
                || !r.hp_before.is_finite()
                || r.hp_before <= 0.
                || !r.hp_after.is_finite()
                || r.hp_after > r.hp_before
                || r.dead != (r.hp_after <= 0.)
            {
                return Err(Error::Unverified);
            }
        } else if !r.hit_uid.is_empty() || r.dead || r.hp_before != 0. || r.hp_after != 0. {
            return Err(Error::Unverified);
        }
        let mut ids = BTreeSet::new();
        if r.witnesses.iter().any(|w| {
            !token(&w.uid)
                || !ids.insert(&w.uid)
                || w.record_id.trim().is_empty()
                || (w.impact_seen && !hit)
        }) {
            return Err(Error::Unverified);
        }
        let mut confirmed = Confirmed::from_evidence(r, p);
        if partial {
            confirmed.status = Status::Taken;
        }
        Ok(confirmed)
    }

    pub fn execute(&self, adapter: &mut impl Adapter, scope: &Scope) -> Result<Confirmed, Error> {
        let command = self.issue(&adapter.snapshot()?, scope)?;
        let receipt = adapter.apply(&command, TTL.saturating_sub(self.created.elapsed()))?;
        self.verify(&receipt)
    }
}

/// A synchronous host can inject its own transport. An asynchronous host calls
/// issue and verify separately, retaining the same Plan until acknowledgement.
pub trait Adapter {
    fn snapshot(&mut self) -> Result<Snapshot, Error>;
    fn apply(&mut self, command: &str, remaining: Duration) -> Result<Receipt, Error>;
}

#[derive(Debug)]
pub struct Confirmed {
    pub status: Status,
    pub theft: bool,
    pub damage: f64,
    pub killed: bool,
    cues: Vec<(String, Vec<String>, Content)>,
}

impl Confirmed {
    fn from_evidence(r: &Receipt, p: &Proposal) -> Self {
        let damage = r.hp_before - r.hp_after.max(0.0);
        let mut cues = Vec::new();
        let mut cue = |suffix: &str, sense, audience: fn(&Witness) -> bool, fact: Value| {
            let witnesses: Vec<_> = r
                .witnesses
                .iter()
                .filter(|w| audience(w))
                .map(|w| w.uid.clone())
                .collect();
            if !witnesses.is_empty() {
                cues.push((
                    format!("environment.{}.{suffix}", r.id),
                    witnesses,
                    Content::World {
                        source: "openmw".into(),
                        fact: fact.to_string(),
                        sense,
                        review: None,
                    },
                ));
            }
        };
        // Seeing the pickup doesn't establish the hit. Hearing a noise identifies
        // neither the thrower nor the victim, even when everybody shares a cell.
        cue(
            "handling",
            Sense::Sight,
            |w| w.seen,
            json!({
                "kind":"item_handled", "actor":"player", "record":p.item.record_id,
                "uid":r.uid, "theft":r.theft
            }),
        );
        cue("noise", Sense::Sound, |w| w.heard, json!({"kind":"noise"}));
        if r.status == Status::Hit {
            cue(
                "impact",
                Sense::Sight,
                |w| w.impact_seen,
                json!({
                    "kind":"impact", "target":r.hit_uid, "injured":damage>0., "dead":r.dead,
                }),
            );
        }
        Self {
            status: r.status,
            theft: r.theft,
            damage,
            killed: r.dead,
            cues,
        }
    }

    pub fn record(
        &self,
        social: &mut Social<'_>,
        branch: &str,
        time_ms: u64,
    ) -> Result<(), social::Error> {
        for (key, witnesses, content) in &self.cues {
            social.record(EventV1 {
                version: Version::V1,
                branch: branch.into(),
                key: key.clone(),
                time_ms,
                witnesses: witnesses.clone(),
                content: content.clone(),
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Memory;

    fn scene() -> Snapshot {
        Snapshot::parse(r#"{
            "version":"v1","id":"1234-5","cell":"room","player":[0,0,0],
            "target":{"uid":"42-0","recordId":"smith","position":[130,0,0],"hp":10},
            "items":[
                {"uid":"7--1","recordId":"cup","name":"Cup","position":[10,0,0],
                 "owner":"smith","allowed":false,"weight":1,"canTake":true,"canThrow":true},
                {"uid":"8--1","recordId":"axe","name":"Axe","position":[24,0,0],
                 "owner":"smith","allowed":false,"weight":25,"canTake":true,"canThrow":false,"canStrike":true}
            ]
        }"#).unwrap()
    }

    fn intent(verb: Verb) -> Intent {
        Intent {
            verb,
            uid: if verb == Verb::Strike { "8--1" } else { "7--1" }.into(),
        }
    }

    fn hit() -> Receipt {
        Receipt::parse(
            r#"{
            "version":"v1","id":"1234-5","cell":"room","verb":"throw","uid":"7--1",
            "recordId":"cup","status":"hit","position":[120,0,2],"theft":true,
            "hitUid":"42-0","hpBefore":10,"hpAfter":7,"dead":false,
            "sameInstance":true,"removed":false,"inventoryDelta":0,
            "witnesses":[
                {"uid":"1-0","recordId":"eye","seen":true,"heard":false,"impactSeen":false},
                {"uid":"2-0","recordId":"ear","seen":false,"heard":true,"impactSeen":false},
                {"uid":"3-0","recordId":"watcher","seen":false,"heard":false,"impactSeen":true}
            ]
        }"#,
        )
        .unwrap()
    }

    fn take() -> Receipt {
        Receipt {
            verb: Verb::Take,
            status: Status::Taken,
            removed: true,
            inventory_delta: 1,
            position: [10., 0., 0.],
            hit_uid: String::new(),
            hp_before: 0.,
            hp_after: 0.,
            witnesses: vec![],
            ..hit()
        }
    }

    fn approved(p: &Plan) -> Scope {
        let mut s = p.scope();
        s.approve(&p.call());
        s
    }

    fn issued(verb: Verb) -> Plan {
        let scene = scene();
        let p = plan(&scene, intent(verb)).unwrap();
        p.issue(&scene, &approved(&p)).unwrap();
        p
    }

    struct Mock {
        scene: Snapshot,
        commands: Vec<String>,
    }
    impl Adapter for Mock {
        fn snapshot(&mut self) -> Result<Snapshot, Error> {
            Ok(self.scene.clone())
        }
        fn apply(&mut self, command: &str, _: Duration) -> Result<Receipt, Error> {
            self.commands.push(command.into());
            Ok(hit())
        }
    }

    #[test]
    fn wire_round_trip_and_clean_miss() {
        use std::fmt::Write;
        let mut s = scene();
        s.items[0].name = "Чашка".into();
        s.items[0].owner.clear();
        s.items[0].allowed = true;
        let mut wire = String::from("scene.v1 ");
        for byte in serde_json::to_vec(&s).unwrap() {
            write!(&mut wire, "{byte:02x}").unwrap();
        }
        let decoded = Snapshot::parse(&wire).unwrap();
        assert_eq!(decoded.items, s.items);
        assert!(Snapshot::parse("scene.v1 zz").is_err());
        let p = plan(&decoded, intent(Verb::Throw)).unwrap();
        assert!(!p.scope().permissions.contains("environment.theft"));
        p.issue(&decoded, &approved(&p)).unwrap();
        let mut miss = hit();
        miss.status = Status::Miss;
        miss.theft = false;
        miss.hp_before = 0.;
        miss.hp_after = 0.;
        miss.hit_uid.clear();
        miss.witnesses.clear();
        let result = p.verify(&miss).unwrap();
        assert_eq!(result.status, Status::Miss);
        assert_eq!(result.damage, 0.);
        assert!(!result.theft && !result.killed);
    }

    #[test]
    fn consent_recheck_and_single_execution() {
        let mut mock = Mock {
            scene: scene(),
            commands: vec![],
        };
        let p = plan(&mock.scene, intent(Verb::Throw)).unwrap();
        assert_eq!(p.verify(&hit()).unwrap_err(), Error::Unverified);
        assert_eq!(
            p.execute(&mut mock, &p.scope()).unwrap_err(),
            Error::Consent
        );
        let mut restricted = approved(&p);
        restricted.permissions.remove("environment.theft");
        assert_eq!(
            p.execute(&mut mock, &restricted).unwrap_err(),
            Error::Denied
        );
        mock.scene.items[0].allowed = true;
        assert_eq!(
            p.execute(&mut mock, &approved(&p)).unwrap_err(),
            Error::Unavailable
        );
        mock.scene.items[0].allowed = false;
        assert!(mock.commands.is_empty());
        let evidence = p.execute(&mut mock, &approved(&p)).unwrap();
        assert!(evidence.theft);
        assert_eq!(evidence.damage, 3.);
        assert_eq!(
            p.execute(&mut mock, &approved(&p)).unwrap_err(),
            Error::Duplicate
        );
        assert_eq!(p.verify(&hit()).unwrap_err(), Error::Duplicate);
        assert_eq!(mock.commands, ["action.v1 1234-5 throw 7--1"]);
    }

    #[test]
    fn reach_visibility_and_liftability() {
        let mut s = scene();
        let mut p = plan(&s, intent(Verb::Move)).unwrap();
        p.created -= TTL;
        assert_eq!(p.issue(&s, &approved(&p)).unwrap_err(), Error::Timeout);
        s.target.position[0] = 1051.;
        assert!(plan(&s, intent(Verb::Throw)).is_err());
        assert!(plan(&s, intent(Verb::Strike)).is_err());
        s.target.position[0] = 100.;
        s.items[0].position[0] = 181.;
        assert!(plan(&s, intent(Verb::Take)).is_err());
        s.items[0].position[0] = 10.;
        s.items[0].weight = 6.;
        assert!(plan(&s, intent(Verb::Move)).is_err());
        s.items[0].can_take = false;
        assert!(plan(&s, intent(Verb::Take)).is_err());
        s.items[1].can_strike = false;
        assert!(plan(&s, intent(Verb::Strike)).is_err());
        s.items.clear();
        assert!(plan(&s, intent(Verb::Strike)).is_err());
    }

    #[test]
    fn same_instance_and_two_sided_transfer() {
        let moved = Receipt {
            verb: Verb::Move,
            status: Status::Moved,
            removed: false,
            inventory_delta: 0,
            position: [22., 2., 0.],
            ..take()
        };
        assert!(issued(Verb::Move).verify(&moved).is_ok());
        for r in [
            Receipt {
                same_instance: false,
                ..moved.clone()
            },
            Receipt {
                position: [10., 0., 0.],
                ..moved.clone()
            },
            Receipt {
                uid: "9-0".into(),
                ..moved.clone()
            },
            Receipt {
                removed: false,
                ..take()
            },
            Receipt {
                inventory_delta: 2,
                ..take()
            },
            Receipt {
                inventory_delta: 0,
                ..take()
            },
            Receipt {
                theft: false,
                ..take()
            },
        ] {
            assert_eq!(issued(r.verb).verify(&r).unwrap_err(), Error::Unverified);
        }
        let taken = issued(Verb::Take).verify(&take()).unwrap();
        assert_eq!(taken.status, Status::Taken);
        assert!(taken.theft);
    }

    #[test]
    fn no_invented_death_or_damage() {
        for r in [
            Receipt {
                dead: true,
                ..hit()
            },
            Receipt {
                hp_after: 0.,
                ..hit()
            },
            Receipt {
                hp_before: 0.,
                hp_after: 0.,
                dead: true,
                ..hit()
            },
            Receipt {
                hit_uid: "another".into(),
                ..hit()
            },
            Receipt {
                status: Status::Miss,
                ..hit()
            },
        ] {
            assert_eq!(
                issued(Verb::Throw).verify(&r).unwrap_err(),
                Error::Unverified
            );
        }
        let lethal = Receipt {
            hp_after: -2.,
            dead: true,
            ..hit()
        };
        let evidence = issued(Verb::Throw).verify(&lethal).unwrap();
        assert!(evidence.killed);
        assert_eq!(evidence.damage, 10.);
        let blocked = Receipt {
            hp_after: 10.,
            ..hit()
        };
        assert_eq!(issued(Verb::Throw).verify(&blocked).unwrap().damage, 0.);
    }

    #[test]
    fn strike_requires_both_pickup_and_hit_evidence() {
        let strike = Receipt {
            verb: Verb::Strike,
            uid: "8--1".into(),
            record_id: "axe".into(),
            inventory_delta: 1,
            removed: true,
            ..hit()
        };
        assert_eq!(issued(Verb::Strike).verify(&strike).unwrap().damage, 3.);
        let bad = Receipt {
            inventory_delta: 0,
            ..strike.clone()
        };
        assert!(issued(Verb::Strike).verify(&bad).is_err());
        let refused = Receipt {
            verb: Verb::Strike,
            uid: "8--1".into(),
            record_id: "axe".into(),
            status: Status::Denied,
            ..take()
        };
        let result = issued(Verb::Strike).verify(&refused).unwrap();
        assert_eq!(result.status, Status::Taken);
        assert_eq!(result.damage, 0.);
        let denied = Receipt::parse(
            r#"{"version":"v1","id":"1234-5","verb":"strike","uid":"8--1","status":"denied"}"#,
        )
        .unwrap();
        assert_eq!(
            issued(Verb::Strike).verify(&denied).unwrap_err(),
            Error::Denied
        );
    }

    #[test]
    fn acoustic_witness_cannot_identify_actor_or_victim() {
        let proof = issued(Verb::Throw).verify(&hit()).unwrap();
        let mut memory = Memory::open(":memory:").unwrap();
        let mut social = Social::new(&mut memory, "A");
        proof.record(&mut social, "A", 500).unwrap();
        proof.record(&mut social, "A", 500).unwrap();
        let sounds = social.observations("2-0").unwrap();
        assert_eq!(sounds.len(), 1);
        assert_eq!(
            sounds[0].content,
            Content::World {
                source: "openmw".into(),
                sense: Sense::Sound,
                fact: json!({"kind":"noise"}).to_string(),
                review: None
            }
        );
        let content = |id| {
            let Content::World { fact, .. } =
                social.observations(id).unwrap().pop().unwrap().content
            else {
                panic!()
            };
            serde_json::from_str::<Value>(&fact).unwrap()
        };
        assert_eq!(content("1-0")["theft"], true);
        assert!(content("1-0").get("target").is_none());
        assert_eq!(content("3-0")["target"], "42-0");
        assert!(content("3-0").get("actor").is_none());
        assert!(social.observations("absent").unwrap().is_empty());
    }
}
