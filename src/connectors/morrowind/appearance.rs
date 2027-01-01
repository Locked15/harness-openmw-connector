//! A visual impression for dialogue only. It grants no rank, access or trade rights.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

const SOURCE: &str = include_str!("../../../connectors/morrowind/appearance.json");
static RULES: LazyLock<Rules> = LazyLock::new(|| Rules::parse(SOURCE).expect("appearance.json"));

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Item {
    pub slot: u8,
    pub id: String,
    pub value: u32,
    pub power: u32,
    pub condition: u8,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attitude {
    Friendly,
    Hostile,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    #[default]
    Bare,
    Partial,
    Dressed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Impression {
    pub bonus: i16,
    pub disguise: Option<String>,
    pub suspicion: bool,
    pub attitude: Attitude,
    pub coverage: Coverage,
    pub visible_value: u32,
    pub visible_power: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Curve {
    half: u32,
    cap: u8,
}

impl Curve {
    fn score(&self, n: u32) -> i16 {
        let denom = u64::from(n) + u64::from(self.half);
        ((u64::from(self.cap) * u64::from(n) + denom / 2) / denom) as i16
    }
}

type Marks = BTreeMap<u8, Vec<String>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Uniform {
    faction: String,
    friendly: Vec<String>,
    hostile: Vec<String>,
    insignia: Marks,
    support: Marks,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    value: Curve,
    power: Curve,
    partial_percent: u8,
    bare_percent: u8,
    minimum_condition: u8,
    friendly_bonus: u8,
    hostile_penalty: u8,
    conflict_penalty: u8,
    uniforms: Vec<Uniform>,
}

pub struct Rules(Settings);

// Compare record IDs independently of case, preserving punctuation and word boundaries.
fn key(id: &str) -> String {
    id.trim().to_lowercase()
}

impl Rules {
    pub fn parse(json: &str) -> Result<Self, &'static str> {
        let rules: Settings = serde_json::from_str(json).map_err(|_| "appearance.schema")?;
        if rules.value.half == 0
            || rules.power.half == 0
            || rules.bare_percent > rules.partial_percent
            || rules.partial_percent > 100
            || rules.minimum_condition > 100
        {
            return Err("appearance.range");
        }
        let mut factions = BTreeSet::new();
        for uniform in &rules.uniforms {
            let faction = key(&uniform.faction);
            let mut relations = BTreeSet::from([faction.clone()]);
            if faction.is_empty()
                || !factions.insert(faction)
                || uniform
                    .friendly
                    .iter()
                    .chain(&uniform.hostile)
                    .any(|id| id.trim().is_empty() || !relations.insert(key(id)))
                || uniform
                    .insignia
                    .keys()
                    .any(|slot| uniform.support.contains_key(slot))
                || [&uniform.insignia, &uniform.support].iter().any(|marks| {
                    marks.is_empty()
                        || marks.iter().any(|(&slot, ids)| {
                            !rendered(slot)
                                || ids.is_empty()
                                || ids.iter().any(|id| id.trim().is_empty())
                        })
                })
            {
                return Err("appearance.uniform");
            }
        }
        Ok(Self(rules))
    }
}

// MWWorld::InventoryStore slots considered by NpcAnimation::updateParts.
// The adapter supplies hands only when shown. Jewelry, belts and inventory are excluded.
fn rendered(slot: u8) -> bool {
    matches!(slot, 0..=11 | 16 | 17)
}

fn visible(items: &[Item]) -> BTreeMap<u8, &Item> {
    let mut slots = BTreeMap::new();
    for item in items {
        if rendered(item.slot) && !item.id.trim().is_empty() {
            slots.entry(item.slot).or_insert(item);
        }
    }
    if slots.contains_key(&11) {
        for slot in [1, 2, 3, 4, 8, 9, 10] {
            slots.remove(&slot);
        }
    }
    if slots.contains_key(&10) {
        slots.remove(&2);
    }
    if slots.contains_key(&1) {
        slots.remove(&8);
    }
    if slots.contains_key(&2) || slots.contains_key(&10) {
        slots.remove(&9);
    }
    slots
}

pub fn assess(items: &[Item], faction: &str) -> Impression {
    assess_with(items, faction, &RULES)
}

pub fn assess_with(items: &[Item], faction: &str, rules: &Rules) -> Impression {
    let rules = &rules.0;
    let slots = visible(items);
    let mut result = Impression::default();
    let covered = |parts: &[u8]| parts.iter().any(|s| slots.contains_key(s));
    result.coverage = match (covered(&[1, 8, 11]), covered(&[2, 9, 10, 11])) {
        (true, true) => Coverage::Dressed,
        (false, false) => Coverage::Bare,
        _ => Coverage::Partial,
    };
    for item in slots.values() {
        let worn = |n: u32| (u64::from(n) * u64::from(item.condition.min(100)) / 100) as u32;
        result.visible_value = result.visible_value.saturating_add(worn(item.value));
        result.visible_power = result.visible_power.saturating_add(worn(item.power));
    }
    let percent = match result.coverage {
        Coverage::Dressed => 100,
        Coverage::Partial => rules.partial_percent,
        Coverage::Bare => rules.bare_percent,
    };
    let mut score =
        rules.value.score(result.visible_value) + rules.power.score(result.visible_power);

    // Require two distinct signs. Mixed signals suppress affiliation benefits.
    let matches = |marks: &Marks| {
        marks.iter().any(|(slot, ids)| {
            slots.get(slot).is_some_and(|item| {
                item.condition >= rules.minimum_condition
                    && ids.iter().any(|id| key(id) == key(&item.id))
            })
        })
    };
    let mut candidate = None;
    let mut signals = 0;
    for uniform in &rules.uniforms {
        let emblem = matches(&uniform.insignia);
        let support = matches(&uniform.support);
        if emblem || support {
            signals += 1;
        }
        if emblem && support {
            candidate = Some(uniform);
        }
    }
    if signals > 1 {
        result.suspicion = true;
        result.bonus -= i16::from(rules.conflict_penalty);
    } else if let Some(uniform) = candidate {
        result.disguise = Some(uniform.faction.clone());
        let observer = key(faction);
        if observer == key(&uniform.faction) || uniform.friendly.iter().any(|f| key(f) == observer)
        {
            result.attitude = Attitude::Friendly;
            score += i16::from(rules.friendly_bonus);
        } else if uniform.hostile.iter().any(|f| key(f) == observer) {
            result.attitude = Attitude::Hostile;
            result.bonus -= i16::from(rules.hostile_penalty);
        }
    }
    result.bonus += (i32::from(score) * i32::from(percent) / 100) as i16;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(slot: u8, id: &str) -> Item {
        Item {
            slot,
            id: id.into(),
            value: 1000,
            power: 120,
            condition: 100,
        }
    }

    #[test]
    fn coverage_requires_both_body_regions() {
        let gear = [item(0, "helm"), item(12, "ring"), item(16, "blade")];
        let bare = assess(&gear, "");
        assert_eq!(bare.coverage, Coverage::Bare);
        assert_eq!(serde_json::to_value(&bare).unwrap()["coverage"], "bare");
        assert_eq!(bare.visible_value, 2000);
        let shirt = assess(&[item(8, "shirt")], "");
        assert_eq!(shirt.coverage, Coverage::Partial);
        assert!(bare.bonus < shirt.bonus);
        for slot in [1, 2, 9, 10] {
            assert_eq!(
                assess(&[item(slot, "piece")], "").coverage,
                Coverage::Partial
            );
        }
        for outfit in [
            vec![item(1, "plate"), item(2, "greaves")],
            vec![item(8, "shirt"), item(9, "pants")],
            vec![item(11, "robe")],
        ] {
            let dressed = assess(&outfit, "");
            assert_eq!(dressed.coverage, Coverage::Dressed);
            assert!(dressed.bonus > shirt.bonus);
        }
    }

    #[test]
    fn hidden_gear_never_influences_a_witness() {
        let mut outfit = vec![item(11, "robe"), item(0, "indoril helmet")];
        let baseline = assess(&outfit, "Temple");
        outfit.push(item(1, "indoril cuirass"));
        for slot in [2, 3, 4, 8, 9, 10, 12, 13, 14, 15, 18, 255] {
            outfit.push(item(slot, "rich"));
        }
        assert_eq!(baseline, assess(&outfit, "Temple"));
        assert_eq!(
            assess(&[item(1, "plate"), item(2, "greaves")], ""),
            assess(
                &[
                    item(1, "plate"),
                    item(2, "greaves"),
                    item(8, "shirt"),
                    item(9, "pants")
                ],
                ""
            )
        );
        assert_eq!(
            assess(
                &[item(10, "skirt"), item(2, "greaves"), item(9, "pants")],
                ""
            )
            .visible_value,
            1000
        );
    }

    #[test]
    fn wear_and_saturation_do_not_change_price() {
        let mut robe = item(11, "robe");
        let pristine = assess(std::slice::from_ref(&robe), "");
        assert_eq!(pristine.bonus, 7);
        robe.condition = 25;
        let worn = assess(std::slice::from_ref(&robe), "");
        assert_eq!((worn.visible_value, worn.visible_power), (250, 30));
        assert!(worn.bonus < pristine.bonus);
        assert_eq!(robe.value, 1000);
        let rich = [0, 7, 11].map(|slot| Item {
            value: u32::MAX,
            power: u32::MAX,
            condition: 255,
            ..item(slot, "rich")
        });
        let result = assess(&rich, "");
        assert_eq!(
            (result.visible_value, result.visible_power),
            (u32::MAX, u32::MAX)
        );
        assert_eq!(result.bonus, 14);
    }

    #[test]
    fn visible_uniform_depends_on_observer_and_exact_ids() {
        let mut gear = [
            item(0, "Imperial Helmet Armor"),
            item(1, " IMPERIAL cuirass_ARMOR "),
        ];
        let friendly = assess(&gear, "imperial legion");
        let hostile = assess(&gear, "Camonna Tong");
        let unknown = assess(&gear, "independent");
        assert_eq!(friendly.disguise.as_deref(), Some("Imperial Legion"));
        assert_eq!(friendly.attitude, Attitude::Friendly);
        assert_eq!(hostile.attitude, Attitude::Hostile);
        assert_eq!(unknown.attitude, Attitude::Unknown);
        assert!(hostile.bonus < unknown.bonus && unknown.bonus < friendly.bonus);
        gear[1].condition = 1;
        assert!(assess(&gear, "").disguise.is_none());
        gear[1] = item(1, "fake imperial cuirass_armor");
        assert!(assess(&gear, "").disguise.is_none());
        gear[1] = item(5, "imperial cuirass_armor");
        assert!(assess(&gear, "").disguise.is_none());
    }

    #[test]
    fn contradictory_emblems_do_not_grant_trust() {
        let mut gear = [
            item(0, "indoril helmet"),
            item(1, "indoril cuirass"),
            item(17, "indoril shield"),
        ];
        let coherent = assess(&gear, "Temple");
        gear[2] = item(17, "imperial shield");
        let mixed = assess(&gear, "Temple");
        assert!(mixed.suspicion && mixed.disguise.is_none());
        assert_eq!(mixed.attitude, Attitude::Unknown);
        assert!(mixed.bonus < coherent.bonus);
    }

    #[test]
    fn custom_rules_require_visible_distinct_markers_and_valid_curves() {
        let mut rules = serde_json::from_str::<serde_json::Value>(SOURCE).unwrap();
        rules["value"]["cap"] = 0.into();
        let custom = Rules::parse(&rules.to_string()).unwrap();
        assert_eq!(assess_with(&[item(11, "robe")], "", &custom).bonus, 3);
        rules["uniforms"][0]["insignia"] = serde_json::json!({"12":["ring"]});
        assert!(Rules::parse(&rules.to_string()).is_err());
        rules["uniforms"][0]["insignia"] = serde_json::json!({"0":["helmet"]});
        assert!(Rules::parse(&rules.to_string()).is_err());
        rules["uniforms"] = serde_json::json!([]);
        rules["power"]["half"] = 0.into();
        assert!(Rules::parse(&rules.to_string()).is_err());
    }
}
