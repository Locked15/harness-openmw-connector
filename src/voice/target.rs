use super::worker::Candidate;
use serde_json::Value;

pub fn snapshot(data: &Value) -> Vec<Candidate> {
    let Some(rows) = data["characters"].as_array() else {
        return vec![];
    };
    if data.get("error").is_some() || rows.len() > 128 {
        return vec![];
    }
    let mut ids = std::collections::HashSet::new();
    let mut candidates = Vec::new();
    for row in rows {
        let (Some(id), Some(name), Some(distance)) = (
            row["characterId"].as_str(),
            row["name"].as_str(),
            row["distanceMeters"].as_f64(),
        ) else {
            continue;
        };
        if !ids.insert(id) {
            return vec![];
        }
        if [id, name]
            .iter()
            .any(|s| s.trim().is_empty() || s.len() > 128 || s.chars().any(char::is_control))
            || !(0.0..15.0).contains(&distance)
        {
            continue;
        }
        candidates.push((id.to_string(), name.to_string(), distance));
    }
    candidates.sort_by(|a, b| a.2.total_cmp(&b.2));
    candidates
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
