use super::worker::Candidate;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub(super) fn same_instance(data: &Value, expected: Option<&str>) -> bool {
    match data.get("instanceId") {
        Some(value) => expected.is_some() && value.as_str() == expected,
        None => expected.is_none(),
    }
}

#[derive(Default)]
pub(super) struct Snapshot {
    pub people: Vec<Candidate>,
    pub instances: HashMap<String, String>,
}

pub(super) fn snapshot(data: &Value) -> Snapshot {
    let Some(rows) = data["characters"].as_array() else {
        return Snapshot::default();
    };
    if data.get("error").is_some() || rows.len() > 128 {
        return Snapshot::default();
    }
    let mut ids = HashSet::new();
    let mut instances = HashSet::new();
    let mut result = Snapshot::default();
    for row in rows {
        if let Some(id) = row["characterId"].as_str()
            && !ids.insert(id)
        {
            return Snapshot::default();
        }
        let (Some(id), Some(name), Some(distance)) = (
            row["characterId"].as_str(),
            row["name"].as_str(),
            row["distanceMeters"].as_f64(),
        ) else {
            continue;
        };
        if let Some(instance) = row.get("instanceId") {
            let Some(instance) = super::actor_id(instance) else {
                return Snapshot::default();
            };
            if !instances.insert(instance.clone()) {
                return Snapshot::default();
            }
            result.instances.insert(id.to_owned(), instance);
        }
        if [id, name]
            .iter()
            .any(|s| s.trim().is_empty() || s.len() > 128 || s.chars().any(char::is_control))
            || !(0.0..15.0).contains(&distance)
        {
            continue;
        }
        result
            .people
            .push((id.to_string(), name.to_string(), distance));
    }
    result.people.sort_by(|a, b| a.2.total_cmp(&b.2));
    result
}

pub enum Choice {
    Chosen(String),
    Ask,
    Reject,
}

pub fn choose(people: &[Candidate], words: &str, aim: Option<&str>, last: Option<&str>) -> Choice {
    let mut named = people
        .iter()
        .filter(|(id, name, _)| crate::dialogue::mentions_npc(id, name, words));
    if let Some((id, _, _)) = named.next() {
        if named.next().is_some() {
            return Choice::Reject;
        }
        return Choice::Chosen(id.clone());
    }
    if let Some(aim) = aim {
        return if people.iter().any(|(id, _, _)| id == aim) {
            Choice::Chosen(aim.into())
        } else {
            Choice::Reject
        };
    }
    if let Some(last) = last
        && people.iter().any(|(id, _, _)| id == last)
    {
        return Choice::Chosen(last.into());
    }
    match people {
        [] => Choice::Reject,
        [(id, _, _)] => Choice::Chosen(id.clone()),
        _ if people.len() <= 32 => Choice::Ask,
        _ => Choice::Reject,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::connectors::morrowind::memory_key;
    use serde_json::json;

    #[test]
    fn instance_keys_are_distinct_and_legacy_records_stay_readable() {
        assert_eq!(memory_key("guard", None), "guard");
        assert_ne!(memory_key("guard", Some("1")), memory_key("guard", None));
        assert_ne!(memory_key("a:b", Some("c")), memory_key("a", Some("b:c")));
        assert_ne!(memory_key("a", Some("bc")), memory_key("ab", Some("c")));
    }

    #[test]
    fn malformed_instances_are_not_legacy_and_ambiguous_lists_are_rejected() {
        let row = json!({"characterId":"guard","name":"Guard","distanceMeters":3});
        for value in [Value::Null, json!(1), json!(""), json!("a\nb")] {
            let mut invalid = row.clone();
            invalid["instanceId"] = value;
            assert!(snapshot(&json!({"characters":[invalid]})).people.is_empty());
        }
        let mut a = row.clone();
        a["instanceId"] = json!("0x1");
        let mut b = a.clone();
        b["characterId"] = json!("second");
        assert!(snapshot(&json!({"characters":[a,b]})).people.is_empty());
        b["characterId"] = json!("guard");
        b["instanceId"] = json!("0x2");
        assert!(snapshot(&json!({"characters":[a,b]})).people.is_empty());
    }

    #[test]
    fn localized_names_keep_priority_and_require_unique_matches() {
        let mut people = vec![
            ("darvame hleran".into(), "Darvame Hleran".into(), 2.0),
            ("meldor".into(), "Meldor".into(), 1.0),
        ];
        assert!(
            matches!(choose(&people,"Дарваме Хлеран, куда едем?",Some("meldor"),Some("meldor")),
                         Choice::Chosen(id) if id=="darvame hleran")
        );
        assert!(matches!(
            choose(&people, "Мелдор и Darvame Hleran", Some("meldor"), None),
            Choice::Reject
        ));
        assert!(matches!(
            choose(&people, "Мелдоров", None, None),
            Choice::Ask
        ));
        people.push(("other".into(), "Мелдор".into(), 3.0));
        assert!(matches!(
            choose(&people, "Мелдор", Some("meldor"), None),
            Choice::Reject
        ));
    }

    #[test]
    fn russian_alias_overrides_aim_and_ambiguity_fails_closed() {
        let people = vec![
            ("arrille".into(), "Arrille".into(), 2.),
            ("guard".into(), "Guard".into(), 3.),
        ];
        assert!(
            matches!(choose(&people,"Аррилл, привет",Some("guard"),None),Choice::Chosen(id) if id=="arrille")
        );
        assert!(matches!(
            choose(&people, "Guard or Arrille?", None, None),
            Choice::Reject
        ));
        assert!(
            matches!(choose(&people,"no",None,Some("guard")),Choice::Chosen(id) if id=="guard")
        );
        assert!(matches!(choose(&people, "hello", None, None), Choice::Ask));
    }
}
