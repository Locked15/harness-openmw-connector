//! Only a direct request can prepare an offer. The game owns price and payment.
pub(crate) use super::route::quoted;
use super::{locale, matches_name};
use std::fmt::Write;

pub(crate) enum Intent {
    Talk,
    SpeechOnly,
    Browse(Option<&'static str>),
}

pub(crate) fn intent(text: &str, id: &str, name: &str) -> Intent {
    if text.contains(['[', ']', '\n', '\r']) {
        return Intent::SpeechOnly;
    }
    if quoted(text) {
        return Intent::Talk;
    }
    let mut q = locale::normalize(text);
    // ASR often omits the comma following the addressee.
    let prefix = std::cell::Cell::new(0);
    matches_name(id, name, |candidate| {
        let who = locale::normalize(candidate);
        if !who.is_empty() && q.strip_prefix(&who).is_some_and(|s| s.starts_with(' ')) {
            prefix.set(who.len() + 1);
            true
        } else {
            false
        }
    });
    q.drain(..prefix.get());
    if locale::mentions(&q, "intent.negative") || locale::mentions(&q, "skeptic.report") {
        return Intent::Talk;
    }
    if locale::terms("spoken.browse").any(|word| q == word) {
        return Intent::Browse(None);
    }
    if let Some(product) =
        locale::terms("spoken.buy").find_map(|s| q.strip_prefix(s)?.strip_prefix(' '))
    {
        for key in locale::keys("spoken.item.") {
            if locale::terms(key).any(|s| s == product) {
                return Intent::Browse(key.strip_prefix("spoken.item."));
            }
        }
    }
    Intent::Talk
}

pub(crate) fn ticket(npc: &str, product: Option<&str>) -> String {
    let mut text = format!(
        "{}\n",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    for name in std::iter::once(npc).chain(product) {
        for b in name.bytes() {
            write!(text, "{b:02x}").unwrap();
        }
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speech_cannot_stage_a_physical_action_or_override_the_seller() {
        for line in [
            "Аррилл, хочу купить вяленое мясо скриба.",
            "Аррилл продай мне мясо скриба",
            "I'd like to buy scrib jerky.",
            "Продашь мне мясо скриба?",
        ] {
            assert!(
                matches!(
                    intent(line, "arrille", "Arrille"),
                    Intent::Browse(Some("ingred_scrib_jerky_01"))
                ),
                "{line}"
            );
        }
        for line in [
            "Arrille, 'show me your wares'.",
            "Аррилл, 'продай мне хлеб'.",
            "Arrille! ’Show me your goods’.",
            "I won't trade.",
            "Я беру хлеб",
            "[беру хлеб]",
            "[хочу купить хлеб]",
            "Не хочу купить хлеб",
            "Хотел бы узнать, где купить хлеб",
            "Мелдор, продай мне хлеб",
            "I want to buy two loaves",
            "Someone said buy bread",
            "show me your wares and hand it over",
            "Хочу купить хлеб за 0 монет",
        ] {
            assert!(
                !matches!(intent(line, "arrille", "Arrille"), Intent::Browse(_)),
                "{line}"
            );
        }
        assert!(matches!(
            intent("Покажи товар", "arrille", "Arrille"),
            Intent::Browse(None)
        ));
        let body = ticket("arrille", Some("ingred_scrib_jerky_01"));
        let lines: Vec<_> = body.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].bytes().all(|b| b.is_ascii_digit()));
        assert_eq!(lines[1], "617272696c6c65");
    }
}
