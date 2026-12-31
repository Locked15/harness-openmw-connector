//! Selection is deterministic. Model output never becomes a dialogue command.
use super::{Action, Kind, Request};

fn normalize(text: &str) -> String {
    text.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn contains(words: &str, phrase: &str) -> bool {
    format!(" {words} ").contains(&format!(" {phrase} "))
}

fn unique(mut hits: impl Iterator<Item = usize>) -> Option<usize> {
    let first = hits.next()?;
    hits.next().is_none().then_some(first)
}

fn answer(words: &str) -> Option<bool> {
    match words {
        "да"
        | "конечно"
        | "согласен"
        | "согласна"
        | "я согласен"
        | "я согласна"
        | "принимаю"
        | "я принимаю"
        | "я принимаю задание"
        | "соглашаюсь"
        | "да согласен"
        | "да согласна"
        | "да конечно"
        | "yes"
        | "yes please"
        | "i agree"
        | "i accept"
        | "accept" => Some(true),
        "нет"
        | "не согласен"
        | "не согласна"
        | "я отказываюсь"
        | "нет спасибо"
        | "отказываюсь"
        | "отклоняю"
        | "я не согласен"
        | "я не согласна"
        | "no"
        | "no thanks"
        | "i refuse"
        | "i decline"
        | "decline" => Some(false),
        _ => None,
    }
}

fn choice(words: &str, actions: &[Action]) -> Option<usize> {
    let choices = || {
        actions
            .iter()
            .enumerate()
            .filter(|(_, a)| a.kind == "choice")
    };
    let matches = || {
        choices()
            .filter(|(_, a)| normalize(&a.label) == words)
            .map(|(i, _)| i)
    };
    if matches().next().is_some() {
        return unique(matches());
    }
    if let Some(yes) = answer(words) {
        return unique(
            choices()
                .filter(|(_, a)| answer(&normalize(&a.label)) == Some(yes))
                .map(|(i, _)| i),
        );
    }
    let ordinal = match words {
        "первый" | "первый вариант" | "first" | "first option" => 1,
        "второй" | "второй вариант" | "second" | "second option" => 2,
        _ => words
            .strip_prefix("вариант ")
            .or_else(|| words.strip_prefix("option "))
            .unwrap_or(words)
            .parse::<usize>()
            .ok()?,
    };
    choices().nth(ordinal.checked_sub(1)?).map(|(i, _)| i)
}

const SERVICES: &[(&str, &[&str])] = &[
    (
        "travel",
        &[
            "ехать",
            "поех",
            "поездк",
            "отвез",
            "отвези",
            "довез",
            "добрат",
            "отправи",
            "перевоз",
            "проезд",
            "рейс",
            "хочу в",
            "мне бы в",
            "увези",
            "подвези",
            "уехать",
            "билет",
            "путешест",
            "уплы",
            "плыть",
            "travel",
            "transport",
            "ride",
            "passage",
            "trip to",
            "ticket",
            "fare",
            "take me to",
            "go to",
            "get to",
            "sail to",
        ],
    ),
    (
        "barter",
        &[
            "купить",
            "продать",
            "поторг",
            "торгова",
            "покажи товар",
            "чем торгу",
            "чем ты торгу",
            "можно торговать",
            "что у тебя есть на продажу",
            "что ты прода",
            "что прода",
            "barter",
            "trade",
            "buy",
            "sell",
            "your wares",
            "your goods",
        ],
    ),
    (
        "training",
        &[
            "обучи",
            "обучен",
            "научи меня",
            "тренир",
            "train",
            "training",
            "teach me",
        ],
    ),
    (
        "persuasion",
        &["убежд", "убедить", "уговор", "persuade", "persuasion"],
    ),
    ("spells", &["заклинан", "продаешь магию", "spells", "spell"]),
    (
        "enchanting",
        &[
            "зачар",
            "наложи чары",
            "enchant",
            "enchanting",
            "enchantment",
        ],
    ),
    (
        "repair",
        &[
            "почин",
            "ремонт",
            "отремонт",
            "исправь доспех",
            "repair",
            "fix my",
        ],
    ),
    (
        "spellmaking",
        &[
            "создать заклинание",
            "создай заклинание",
            "создание заклинаний",
            "создать свое заклинание",
            "spellmaking",
            "make a spell",
            "create a spell",
        ],
    ),
    (
        "companion",
        &[
            "обмен предмет",
            "поделимся",
            "companion share",
            "share items",
        ],
    ),
];

fn mentions(words: &str, key: &str) -> bool {
    if key.is_ascii() || key.ends_with(" в") {
        return contains(words, key);
    }
    if key.contains(' ') {
        return words.contains(key);
    }
    words.split_whitespace().any(|w| w.starts_with(key))
}

fn service(words: &str) -> Option<&'static str> {
    let mut hits = SERVICES
        .iter()
        .filter(|(_, keys)| keys.iter().any(|key| mentions(words, key)))
        .map(|(kind, _)| *kind)
        .collect::<Vec<_>>();
    // Compound names like "buy spells" refer to a specific service.
    if hits.contains(&"travel") && (mentions(words, "билет") || mentions(words, "ticket")) {
        hits.retain(|kind| *kind != "barter");
    }
    if hits.contains(&"spellmaking") {
        hits.retain(|kind| *kind != "spells");
    }
    if hits
        .iter()
        .any(|kind| matches!(*kind, "spells" | "spellmaking"))
    {
        hits.retain(|kind| *kind != "barter" && *kind != "training");
    }
    match hits.as_slice() {
        [] => None,
        [only] => Some(only),
        _ => Some("ambiguous"),
    }
}

const TOPICS: &[&[&str]] = &[
    &[
        "latest rumors",
        "latest rumours",
        "слухи",
        "слухах",
        "новости",
        "что слышно",
        "что нового",
        "rumors",
        "rumours",
        "any news",
    ],
    &["little advice", "совет", "совета", "советов", "advice"],
    &["little secret", "секрет", "секрете", "secret"],
    &[
        "my trade",
        "твое ремесло",
        "чем занимаешься",
        "чем ты занимаешься",
        "your trade",
        "what do you do",
    ],
    &["background", "о себе", "кто ты", "yourself", "who are you"],
    &["services", "услуги", "услугах", "услугами"],
    &["duties", "задания", "задание", "поручения", "работа"],
    &["balmora", "балмора", "балморе", "балмору", "балморы"],
    &["seyda neen", "сейда нин", "сейда нине", "сейда нина"],
    &[
        "silt strider",
        "силт страйдер",
        "силт страйдере",
        "силт страйдеру",
    ],
];

fn topic_matches(words: &str, label: &str) -> bool {
    (!label.is_empty() && contains(words, label))
        || TOPICS.iter().any(|aliases| {
            aliases.contains(&label) && aliases.iter().any(|phrase| contains(words, phrase))
        })
}

pub(super) fn select(request: &Request) -> Option<usize> {
    if request.kind != Kind::Ask {
        return None;
    }
    let words = normalize(&request.query);
    if words.is_empty() {
        return None;
    }
    let actions = &request.actions;
    if actions.iter().any(|a| a.kind == "choice") {
        return choice(&words, actions);
    }
    let exact = || {
        actions
            .iter()
            .enumerate()
            .filter(|(_, a)| normalize(&a.label) == words)
            .map(|(i, _)| i)
    };
    if exact().next().is_some() {
        return unique(exact());
    }
    if [
        "не",
        "нет",
        "никогда",
        "don t",
        "dont",
        "not",
        "no",
        "never",
    ]
    .iter()
    .any(|s| contains(&words, s))
    {
        return None;
    }
    let topics = || {
        actions
            .iter()
            .enumerate()
            .filter(|(_, a)| a.kind == "topic" && topic_matches(&words, &normalize(&a.label)))
            .map(|(i, _)| i)
    };
    if [
        "расскажи",
        "расскажите",
        "что такое",
        "tell me about",
        "what is",
        "what do you do",
        "your trade",
    ]
    .iter()
    .any(|s| words.starts_with(s))
        && topics().next().is_some()
    {
        return unique(topics());
    }
    if let Some(service) = service(&words) {
        return unique(
            actions
                .iter()
                .enumerate()
                .filter(|(_, a)| a.kind == service)
                .map(|(i, _)| i),
        );
    }
    unique(topics())
}
