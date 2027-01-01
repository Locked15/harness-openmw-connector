//! Resolve a noun for a read-only observation after the caller validates intent.
use super::locale;

pub(super) fn item_id(words: &str) -> Option<&'static str> {
    let words = locale::normalize(words);
    // A bystander in a timing clause is not the subject of the theft.
    // Strip only known, whole clauses for the report check. Visibility and
    // witness checks must never rely on the player's claim of distraction.
    let mut intent = format!(" {words} ");
    for clause in locale::terms("check.distraction") {
        intent = intent.replace(&format!(" {clause} "), " ");
    }
    if ["intent.negative", "skeptic.report", "skeptic.theft_report"]
        .iter()
        .any(|key| locale::mentions(intent.trim(), key))
    {
        return None;
    }
    let mut matched = locale::keys("spoken.item.").filter(|key| locale::mentions(&words, key));
    let id = matched.next()?.strip_prefix("spoken.item.")?;
    if matched.next().is_some() {
        return None;
    }
    match id {
        "ingred_bread_01"
        | "ingred_scrib_jerky_01"
        | "ingred_shalk_resin_01"
        | "ingred_corkbulb_root_01" => Some(id),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_record_only() {
        assert_eq!(item_id("краду хлеб"), Some("ingred_bread_01"));
        assert_eq!(item_id("steal shalk resin"), Some("ingred_shalk_resin_01"));
        assert_eq!(
            item_id("I steal the bread as he turns away"),
            Some("ingred_bread_01")
        );
        for words in [
            "he is stealing the bread as she turns away",
            "they steal bread",
            "краду хлебницу",
            "не краду хлеб",
            "хлеб и корень пробкового дерева",
            "bread or shalk resin",
            "take a key",
        ] {
            assert_eq!(item_id(words), None);
        }
    }
}
