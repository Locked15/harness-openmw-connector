//! Free speech can invite an explicit confirmation, never dispatch a service.
use super::{Job, Kind, locale, matches_name, route, spoken};

fn request<'a>(words: &'a str, id: &str, label: &str) -> &'a str {
    // Match a whole vocative, including localized names without an ASR comma.
    let prefix = std::cell::Cell::new(0);
    let addressed = |candidate: &str| {
        let name = locale::normalize(candidate);
        if !name.is_empty()
            && words
                .strip_prefix(&name)
                .is_some_and(|s| s.starts_with(' '))
        {
            prefix.set(name.len() + 1);
            true
        } else {
            false
        }
    };
    if !matches_name(id, label, addressed) {
        let key = format!("field.address.{}", id.to_lowercase().replace(' ', "_"));
        locale::terms(&key).any(addressed);
    }
    let text = &words[prefix.get()..];
    for polite in locale::terms("field.polite") {
        if let Some(q) = text.strip_prefix(polite).and_then(|s| s.strip_prefix(' ')) {
            return q;
        }
        if let Some(q) = text.strip_suffix(polite).and_then(|s| s.strip_suffix(' ')) {
            return q;
        }
    }
    text
}

pub(super) fn service(job: &Job) -> Option<(&'static str, &'static str)> {
    let r = &job.request;
    if !job.native
        || !job.field
        || job.check.is_some()
        || job.index.is_some()
        || r.kind != Kind::Ask
        || !r.actions.is_empty()
        || route::quoted(&r.query)
    {
        return None;
    }
    // Normalization must not turn a command, quote, bracket or second
    // sentence into a request. Only the complete remaining utterance counts.
    let raw = r
        .query
        .trim_matches(' ')
        .trim_end_matches(['.', '!', '?', '？']);
    if !raw
        .chars()
        .all(|c| c.is_alphabetic() || matches!(c, ' ' | ',' | '\'' | '’' | '-'))
    {
        return None;
    }
    let facts = job.options.as_ref().and_then(|o| o.facts.as_ref());
    if facts.is_some_and(|f| f.busy) {
        return None;
    }
    let id = facts
        .map(|f| f.actor.as_str())
        .or_else(|| r.state.as_ref().map(|s| s.actor.as_str()))
        .unwrap_or_else(|| locale::npc_name(true, &r.npc));
    let words = locale::normalize(raw);
    let q = request(&words, id, &r.npc);
    if locale::mentions(q, "intent.negative") || locale::mentions(q, "skeptic.report") {
        return None;
    }
    let exact = |key| locale::terms(key).any(|s| s == q);
    // The spoken parser also accepts price inquiries. In the field, only
    // invitations to browse and direct purchase requests open a prompt.
    let trade = exact("field.trade")
        || (!locale::mentions(q, "field.inquiry")
            && matches!(spoken::intent(q, "", ""), spoken::Intent::Browse(_)));
    let destination = q.rsplit_once(' ').is_some_and(|(lead, city)| {
        locale::terms("field.to").any(|s| s == lead)
            && locale::terms("topic.balmora").any(|s| locale::normalize(s) == city)
    });
    let ride = exact("field.ride") || (destination && job.options.as_ref()?.balmora);
    match (trade, ride) {
        (true, false) => Some(("barter", locale::text(job.english, "field.barter"))),
        (false, true) => Some(("travel", locale::text(job.english, "field.travel"))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Settings, approach::Check, tests::request as input};
    use super::*;

    fn job(npc: &str, text: &str, en: bool) -> Job {
        let mut r = input("ask", text, &[]);
        r.npc = npc.to_owned();
        let mut j = Job::new(r, en);
        j.options = Some(Settings::parse("offline||en||||||||||||||35,40,0,50|1").unwrap());
        j.native = true;
        j.field = true;
        j
    }

    #[test]
    fn direct_speech_invites_confirmation_without_dispatch() {
        for (en, npc, query, kind) in [
            (true, "Arrille", "Arrille, show me your wares.", "barter"),
            (
                true,
                "Arrille",
                "I'd like to buy scrib jerky, please.",
                "barter",
            ),
            (true, "Meldor", "Can we trade?", "barter"),
            (false, "Arrille", "Аррилл, продай мне хлеб.", "barter"),
            (false, "Мелдор", "Покажите товары, пожалуйста.", "barter"),
            (
                true,
                "Darvame Hleran",
                "Darvame Hleran, take me to Balmora.",
                "travel",
            ),
            (
                true,
                "Darvame Hleran",
                "Can I get a ride to Balmora?",
                "travel",
            ),
            (
                true,
                "Darvame Hleran",
                "A ticket to Balmora, please.",
                "travel",
            ),
            (
                false,
                "Darvame Hleran",
                "Дарваме Хлеран, отвези меня в Балмору.",
                "travel",
            ),
            (
                false,
                "Darvame Hleran",
                "Дарваме, хочу купить билет до Балморы.",
                "travel",
            ),
            (false, "Darvame Hleran", "Покажи маршруты.", "travel"),
        ] {
            let j = job(npc, query, en);
            let offer = service(&j).unwrap_or_else(|| panic!("{query}"));
            assert_eq!(offer, (kind, locale::text(en, &format!("field.{kind}"))));
            assert!(offer.1.contains('Y'));
            assert!(j.request.actions.is_empty() && j.index.is_none());
        }
    }

    #[test]
    fn incidental_words_must_not_prepare_an_offer() {
        for text in [
            "I don't want to trade.",
            "If I want to trade, what should I do?",
            "What do you know about trade?",
            "Where do I buy bread?",
            "How much is bread?",
            "I will buy bread tomorrow.",
            "I'll buy bread.",
            "I saw you trade.",
            "Arrille, 'show me your goods'.",
            "He said: show me your goods.",
            "Show me your goods or take me to Balmora.",
            "Show me your wares and hand it over.",
            "Meldor, show me your goods.",
            "Hlaalu Guard, take me to Balmora.",
            "I want to travel to Vivec.",
            "Tell me about Balmora.",
            "Do you go to Balmora?",
            "[I want to buy bread]",
            "[show me your goods",
            "Show me your goods]",
            "(Show me your goods)",
            "<show me your goods>",
            "/trade",
            "Barter",
            "Travel",
            "Не хочу торговать",
            "Я бы купил хлеб, если бы были деньги",
            "Сколько стоит хлеб?",
            "Я куплю хлеб завтра",
            "Что знаешь про торговлю?",
            "«Покажи товары»",
            "Покажи товар или умри!",
            "Подскажи, как добраться до Балморы?",
            "Мелдор, продай мне хлеб.",
            "Пожар! Отвези меня в Балмору.",
            "Я хватаю топор и бью кузнеца.",
        ] {
            assert!(service(&job("Arrille", text, true)).is_none(), "{text}");
        }
    }

    #[test]
    fn requires_field_ask_and_a_confirmed_destination() {
        let mut j = job("Darvame Hleran", "Take me to Balmora", true);
        j.options.as_mut().unwrap().balmora = false;
        assert!(service(&j).is_none());
        j.options = None;
        assert!(service(&j).is_none());
        let mut j = job("Arrille", "Show me your goods", true);
        j.native = false;
        assert!(service(&j).is_none());
        j.native = true;
        j.field = false;
        assert!(service(&j).is_none());
        j.field = true;
        j.check = Some(Check::Follow);
        assert!(service(&j).is_none());
        j.check = None;
        for kind in [Kind::Preview, Kind::Click, Kind::Rewrite, Kind::Look] {
            j.request.kind = kind;
            assert!(service(&j).is_none());
        }
        j.request = input("ask", "Show me your goods", &[("barter", "Barter")]);
        assert!(service(&j).is_none());
    }
}
