//! Selection is deterministic. Model output never becomes a dialogue command.
use super::{
    Action, Kind, Request,
    locale::{keys, mentions, normalize, terms},
};

fn contains(words: &str, phrase: &str) -> bool {
    !phrase.is_empty() && format!(" {words} ").contains(&format!(" {phrase} "))
}

// Keep punctuation until after checking whether this is a quotation or
// reported speech. Neither can authorize an action in the native window.
pub(crate) fn quoted(query: &str) -> bool {
    // Apostrophes inside words ("I'd", "won't") survive as speech.
    // Check quotes before stripping the addressee or normalizing punctuation.
    let mut previous_letter = false;
    let mut chars = query.chars().peekable();
    while let Some(c) = chars.next() {
        if matches!(c, '"' | '«' | '»' | '“' | '”' | '„' | '‘' | '`')
            || (matches!(c, '\'' | '’')
                && !(previous_letter && chars.peek().is_some_and(|next| next.is_alphanumeric())))
        {
            return true;
        }
        previous_letter = c.is_alphanumeric();
    }
    false
}

fn travel_request(query: &str, words: &str) -> bool {
    if keys("draft.travel.").any(|key| {
        [true, false]
            .into_iter()
            .any(|en| normalize(super::locale::text(en, key)) == words)
    }) {
        return true;
    }
    // A courteous negative question can follow a separate introductory sentence.
    // Never let an isolated "seat" override an actual refusal.
    let tail = normalize(
        query
            .trim_end_matches(['.', '!', '?', ' '])
            .rsplit(['.', '!', '?'])
            .next()
            .unwrap_or_default(),
    );
    terms("skeptic.travel_request").any(|prefix| {
        tail.strip_prefix(prefix).is_some_and(|rest| {
            (rest.is_empty() || rest.starts_with(' ')) && !mentions(rest, "intent.negative")
        })
    }) && !mentions(words, "skeptic.travel_refusal")
}

fn unique(mut hits: impl Iterator<Item = usize>) -> Option<usize> {
    let first = hits.next()?;
    hits.next().is_none().then_some(first)
}

fn answer(words: &str) -> Option<bool> {
    if terms("intent.yes").any(|phrase| phrase == words) {
        Some(true)
    } else if terms("intent.no").any(|phrase| phrase == words) {
        Some(false)
    } else {
        None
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
    let ordinal = if terms("intent.first").any(|phrase| phrase == words) {
        1
    } else if terms("intent.second").any(|phrase| phrase == words) {
        2
    } else {
        terms("intent.option")
            .find_map(|prefix| words.strip_prefix(prefix)?.strip_prefix(' '))
            .unwrap_or(words)
            .parse::<usize>()
            .ok()?
    };
    choices().nth(ordinal.checked_sub(1)?).map(|(i, _)| i)
}

fn service(words: &str) -> Option<&'static str> {
    let ticket = mentions(words, "intent.ticket");
    let mut hits = keys("service.")
        .map(|key| &key["service.".len()..])
        .filter(|kind| (*kind == "travel" && ticket) || mentions(words, &format!("intent.{kind}")))
        .collect::<Vec<_>>();
    // Compound terms can refer to one more specific service.
    if ticket {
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

fn topic_matches(words: &str, label: &str) -> bool {
    contains(words, label)
        || keys("topic.").any(|key| {
            terms(key).any(|s| normalize(s) == label)
                && terms(key).any(|s| contains(words, &normalize(s)))
        })
}

pub(super) fn select(request: &Request) -> Option<usize> {
    if request.kind != Kind::Ask || request.query.contains(['[', ']']) {
        return None;
    }
    let words = normalize(&request.query);
    if words.is_empty()
        || quoted(&request.query)
        || (super::world::player_action(&words) && !mentions(&words, "intent.travel"))
    {
        return None;
    }
    let actions = &request.actions;
    if actions.iter().any(|a| a.kind == "choice") {
        // Normalization would turn "-1" and "Yes?" into actionable answers.
        if request
            .query
            .contains(['?', '？', '[', ']', '+', '-', '−', '–', '—'])
        {
            return None;
        }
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
    if travel_request(&request.query, &words) {
        return unique(
            actions
                .iter()
                .enumerate()
                .filter(|(_, a)| a.kind == "travel")
                .map(|(i, _)| i),
        );
    }
    if mentions(&words, "intent.negative")
        || mentions(&words, "intent.name")
        || mentions(&words, "skeptic.report")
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
    if terms("intent.topic").any(|s| words.starts_with(s)) && topics().next().is_some() {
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
