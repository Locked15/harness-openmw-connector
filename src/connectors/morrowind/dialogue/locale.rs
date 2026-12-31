//! Dialogue language follows the user's setting. Input and game labels may
//! independently be in either supported language.
use serde_json::Value;
use std::{collections::BTreeMap, sync::LazyLock};

type Catalog = BTreeMap<String, Value>;

static EN: LazyLock<Catalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/connectors/morrowind/en.json"
    )))
    .expect("invalid English dialogue resources")
});
static RU: LazyLock<Catalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/connectors/morrowind/ru.json"
    )))
    .expect("invalid Russian dialogue resources")
});

fn lookup<'a>(local: &'a Catalog, fallback: &'a Catalog, key: &str) -> Option<&'a Value> {
    local
        .get(key)
        .filter(|v| match v {
            Value::String(s) => !s.trim().is_empty(),
            Value::Array(values) => !values.is_empty(),
            _ => false,
        })
        .or_else(|| fallback.get(key))
}

fn entry(english: bool, key: &str) -> Option<&'static Value> {
    lookup(if english { &EN } else { &RU }, &EN, key)
}

pub(super) fn text(english: bool, key: &str) -> &'static str {
    entry(english, key)
        .and_then(Value::as_str)
        .unwrap_or_default()
}

pub fn ui_text(english: bool, key: &str) -> &'static str {
    if key.starts_with("ui.") {
        text(english, key)
    } else {
        ""
    }
}

pub(super) fn terms(key: &str) -> impl Iterator<Item = &'static str> {
    [&*EN, &*RU]
        .into_iter()
        .filter_map(|catalog| catalog.get(key)?.as_array())
        .flatten()
        .filter_map(Value::as_str)
}

pub(super) fn keys(prefix: &str) -> impl Iterator<Item = &'static str> + '_ {
    EN.keys()
        .filter(move |key| key.starts_with(prefix))
        .map(String::as_str)
}

pub(super) fn normalize(text: &str) -> String {
    text.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A trailing '*' in an intent dictionary matches the rest of the final word.
pub(super) fn mentions(words: &str, key: &str) -> bool {
    terms(key).any(|phrase| {
        let prefix = phrase.strip_suffix('*');
        let pattern = prefix.unwrap_or(phrase);
        words.match_indices(pattern).any(|(start, _)| {
            let end = start + pattern.len();
            (start == 0 || words.as_bytes()[start - 1] == b' ')
                && (prefix.is_some() || end == words.len() || words.as_bytes()[end] == b' ')
        })
    })
}

pub fn npc_name(english: bool, name: &str) -> &str {
    let words = normalize(name);
    for key in keys("name.") {
        let id = &key["name.".len()..];
        if id.eq_ignore_ascii_case(name)
            || terms(&format!("alias.{id}")).any(|alias| alias == words)
            || [true, false]
                .into_iter()
                .any(|lang| normalize(text(lang, key)) == words)
        {
            return text(english, key);
        }
    }
    name
}

pub(super) fn label(english: bool, name: &str) -> &str {
    let words = normalize(name);
    for key in keys("service.") {
        if [true, false]
            .into_iter()
            .any(|lang| normalize(text(lang, key)) == words)
        {
            return text(english, key);
        }
    }
    for key in keys("topic.") {
        if terms(key).any(|alias| normalize(alias) == words) {
            return entry(english, key)
                .and_then(|v| v.get(0)?.as_str())
                .unwrap_or(name);
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn placeholders(template: &str) -> BTreeSet<&str> {
        template
            .split('{')
            .skip(1)
            .map(|part| part.split_once('}').unwrap().0)
            .collect()
    }

    #[test]
    fn resources_have_matching_keys_types_and_substitutions() {
        assert!(EN.keys().eq(RU.keys()));
        for (key, value) in EN.iter() {
            match (value, &RU[key]) {
                (Value::String(en), Value::String(ru)) => {
                    assert!(!en.trim().is_empty() && !ru.trim().is_empty(), "{key}");
                    assert_eq!(placeholders(en), placeholders(ru), "{key}");
                    assert!(
                        placeholders(en)
                            .iter()
                            .all(|p| matches!(*p, "label" | "name"))
                    );
                }
                (Value::Array(en), Value::Array(ru)) => {
                    for list in [en, ru] {
                        assert!(
                            !list.is_empty()
                                && list
                                    .iter()
                                    .all(|v| v.as_str().is_some_and(|s| !s.trim().is_empty())),
                            "{key}"
                        );
                    }
                }
                _ => panic!("invalid dialogue resource: {key}"),
            }
        }
        for key in [
            "ui.points",
            "ui.send",
            "ui.ai",
            "ui.base",
            "ui.offline",
            "ui.question",
            "ui.prompt",
        ] {
            for lang in [true, false] {
                assert!(!ui_text(lang, key).is_empty());
            }
        }
        for key in keys("service.") {
            let kind = &key["service.".len()..];
            assert!(terms(&format!("intent.{kind}")).next().is_some());
            assert!(!text(true, &format!("line.{kind}")).is_empty());
        }
    }

    #[test]
    fn missing_text_falls_back_to_english_and_unknown_names_survive() {
        let mut missing = Catalog::new();
        assert_eq!(
            lookup(&missing, &EN, "ui.points").unwrap(),
            "Points of Interest"
        );
        missing.insert("ui.points".to_string(), Value::String(String::new()));
        assert_eq!(
            lookup(&missing, &EN, "ui.points").unwrap(),
            "Points of Interest"
        );
        assert_eq!(ui_text(false, "ui.points"), "Вопросы");
        assert_eq!(ui_text(true, "ui.unknown"), "");
        assert_eq!(npc_name(false, "Arrille"), "Аррилл");
        assert_eq!(npc_name(true, "Арилл"), "Arrille");
        assert_eq!(npc_name(false, "New Companion"), "New Companion");
        assert_eq!(label(false, "Travel"), "Путешествие");
        assert_eq!(label(true, "Силт-страйдер"), "Silt strider");
    }
}
