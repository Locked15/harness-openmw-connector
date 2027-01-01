use super::locale;

fn script(word: &str) -> Option<bool> {
    if word.bytes().all(|b| b.is_ascii_alphabetic()) {
        Some(true)
    } else if word.chars().all(|c| matches!(c, 'А'..='я' | 'ё' | 'Ё')) {
        Some(false)
    } else {
        None
    }
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty())
}

fn question(word: &str) -> bool {
    let lower = word.to_lowercase();
    locale::terms("language.question").any(|w| lower == w)
}

pub(super) fn choose<'a>(
    game_english: bool,
    query: &str,
    labels: impl Iterator<Item = &'a str>,
) -> bool {
    let tokens: Vec<_> = words(query).collect();
    let lower: Vec<_> = tokens.iter().map(|w| w.to_lowercase()).collect();
    let mut masked = vec![false; tokens.len()];
    for label in labels {
        let name: Vec<_> = words(label).map(str::to_lowercase).collect();
        if name.is_empty() {
            continue;
        }
        for (i, span) in lower.windows(name.len()).enumerate() {
            if span == name {
                masked[i..i + span.len()].fill(true);
            }
        }
    }
    let (mut native, mut foreign, mut explicit, mut lowercase) = (0, 0, false, false);
    for (word, skip) in tokens.into_iter().zip(masked) {
        if skip {
            continue;
        }
        match script(word) {
            Some(en) if en == game_english => native += 1,
            Some(_) => {
                foreign += 1;
                explicit |= question(word);
                lowercase |= word.starts_with(char::is_lowercase);
            }
            None => return game_english,
        }
    }
    if foreign > native && (explicit || (foreign >= 2 && lowercase)) {
        !game_english
    } else {
        game_english
    }
}

// Without the scene's label list, only admit short capitalized names embedded
// in a reply. A name alone supplies no evidence of the requested language.
pub(super) fn accepts(english: bool, reply: &str) -> bool {
    let (mut native, mut names) = (0, 0);
    for word in words(reply) {
        match script(word) {
            Some(en) if en == english => native += 1,
            Some(_)
                if word.starts_with(char::is_uppercase)
                    && word.chars().count() > 1
                    && !question(word) =>
            {
                names += 1
            }
            _ => return false,
        }
    }
    native > 0 && names <= 3 && names <= native + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clear_query_overrides_the_game() {
        let en = |s| {
            choose(
                true,
                s,
                ["Hlaalu Guard", "latest rumors", "Гильдия бойцов"].into_iter(),
            )
        };
        assert!(!en("Hlaalu Guard, что случилось?"));
        assert!(!en("Где Hlaalu Guard?"));
        assert!(en("Гильдия бойцов"));
        assert!(en("latest rumors?"));
        assert!(en("Балмора?"));
        assert!(en("Tell me about Балмора"));
        assert!(choose(false, "Where is Аррилл?", ["Аррилл"].into_iter()));
        assert!(!choose(false, "Hlaalu Guard", std::iter::empty()));
    }

    #[test]
    fn enforce_reply_language_except_for_names() {
        assert!(accepts(false, "Это Hlaalu Guard."));
        assert!(accepts(true, "I saw Аррилл."));
        assert!(!accepts(true, "Я видел Hlaalu Guard."));
        assert!(!accepts(false, "I saw Аррилл."));
        assert!(!accepts(false, "Да, 你好."));
        assert!(!accepts(true, "No, Смешанный text на русском."));
        assert!(!accepts(true, "..."));
    }
}
