//! Game policy for the shared provider. Keep existing adapter call sites intact.
mod live;
use crate::dialogue::{mentions_merchant, mentions_npc, npc_name, voice_text};
pub use harness_core::providers::{
    DialogueAdapter, Error, InitiativeCandidate, Models, Profile, Request, Role, silent_mp3,
};

pub struct Morrowind;
pub type Provider = harness_core::providers::Provider<Morrowind>;
pub type Mock = harness_core::providers::Mock<Morrowind>;

impl DialogueAdapter for Morrowind {
    const DEFAULT_LANGUAGE: &'static str = "ru";

    fn character_prompt(name: &str, language: &str) -> Result<String, Error> {
        live::character_prompt(name, language)
    }

    fn accepts_transcript(text: &str) -> bool {
        !text.contains("[ZDORPG_")
    }

    fn mock_target<'a>(question: &str, candidates: &'a [(String, String, f64)]) -> Option<&'a str> {
        let named = candidates
            .iter()
            .any(|(id, name, _)| mentions_npc(id, name, question));
        let merchant = mentions_merchant(question);
        let mut hits = candidates.iter().filter(|(id, name, _)| {
            if named {
                mentions_npc(id, name, question)
            } else {
                merchant && (id.contains("merchant") || id == "arrille")
            }
        });

        match (hits.next(), hits.next()) {
            (Some((id, ..)), None) => Some(id),
            _ => None,
        }
    }

    fn mock_answer(npc_id: &str, returning: bool, language: &str) -> String {
        let english = language == "en";
        match (npc_id, returning) {
            ("arrille", false) => {
                voice_text(english, "line.name").replace("{name}", npc_name(english, npc_id))
            }
            ("arrille", true) => voice_text(english, "mock.arrille.return").to_owned(),
            (_, true) if english || npc_id == "demo_merchant" => {
                voice_text(english, "mock.return").to_owned()
            }
            _ => voice_text(english, "mock.greeting").to_owned(),
        }
    }

    fn mock_transcript(language: Option<&str>) -> &'static str {
        voice_text(language == Some("en"), "voice.probe.question")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    const OFFLINE: &str = include_str!("../profiles/offline.toml");
    const LIVE: &str = include_str!("../profiles/litellm.example.toml");

    #[test]
    fn mock_selects_exact_names_before_generic_roles() {
        let mut provider = Provider::new(Profile::parse(OFFLINE).unwrap(), false).unwrap();
        let people = [
            ("arrille".into(), "Arrille".into(), 1.0),
            ("fargoth".into(), "Fargoth".into(), 2.0),
        ];
        assert_eq!(
            provider
                .classify("Фаргот, где тут торговец?", &people)
                .unwrap(),
            "fargoth"
        );
        assert_eq!(
            provider.classify("Торговец, ты здесь?", &people).unwrap(),
            "arrille"
        );
        assert!(provider.classify("Арилл или Fargoth?", &people).is_err());
        assert!(provider.classify("Fargothian", &people).is_err());
    }

    #[test]
    fn chat_preserves_last_exchange() {
        let mut provider = Mock::new(Profile::parse(OFFLINE).unwrap()).unwrap();
        let reply = provider.chat("demo_merchant", "Привет", None).unwrap();
        assert_eq!(reply, "Да, я здесь. Что тебе нужно?");
        let next = provider
            .chat("demo_merchant", "Чем торгуешь?", Some(("Привет", &reply)))
            .unwrap();
        assert_ne!(reply, next);
        let request = &provider.requests[1];
        assert_eq!(
            (request.method, request.path, request.content_type),
            ("POST", "/v1/chat/completions", "application/json")
        );
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        assert_eq!(body["model"], "mock-chat");
        assert_eq!(body["stream"], false);
        assert_eq!(
            body["messages"][1],
            json!({"role":"user","content":"Привет"})
        );
        assert_eq!(
            body["messages"][2],
            json!({"role":"assistant","content":reply})
        );
        assert_eq!(body["messages"][3]["content"], "Чем торгуешь?");
        assert_eq!(provider.synthesize(&next).unwrap(), 2.4);
    }

    #[test]
    fn explicit_live_consent_and_mock_roundtrip() {
        assert!(matches!(
            Provider::new(Profile::parse(LIVE).unwrap(), false),
            Err(Error::LiveDisabled)
        ));
        assert!(matches!(
            Provider::new(Profile::parse(OFFLINE).unwrap(), true),
            Err(Error::InvalidProfile)
        ));
        let mut provider = Provider::new(Profile::parse(OFFLINE).unwrap(), false).unwrap();
        let question = provider.transcribe(&[1, 2], Some("en")).unwrap();
        let answer = provider
            .reply("arrille", "Arrille", &question, None, "en")
            .unwrap();
        assert_eq!(answer, "My name is Arrille.");
        assert_eq!(provider.speech(&answer).unwrap().1, 2.4);
        assert!(provider.speech("<thinking>private</thinking>").is_err());
        assert!(provider.speech("hello [ZDORPG_ACK]1").is_err());
        assert!(provider.speech(&"a".repeat(501)).is_err());
        assert!(
            provider
                .reply("arrille", "Arrille", &question, None, "xx")
                .is_err()
        );
    }

    #[test]
    fn classification_only_accepts_a_known_unambiguous_id() {
        let mut provider = Provider::new(Profile::parse(OFFLINE).unwrap(), false).unwrap();
        let mut scene = [
            ("demo_merchant".into(), "Аррилл".into(), 2.0),
            ("guard".into(), "Страж".into(), 1.0),
        ];
        assert_eq!(
            provider.classify("Торговец, ты здесь?", &scene).unwrap(),
            "demo_merchant"
        );
        assert!(provider.classify("Привет!", &scene).is_err());
        assert!(provider.classify("Аррилл или страж?", &scene).is_err());
        let Provider::Mock(mock) = &mut provider else {
            panic!()
        };
        let request: Value = serde_json::from_slice(&mock.requests[0].body).unwrap();
        assert_eq!(request["model"], "mock-target");
        scene[0].2 = f64::NAN;
        assert_eq!(
            provider.classify("Торговец", &scene),
            Err(Error::InvalidInput)
        );
    }

    #[test]
    fn speech_probe_follows_the_profile_language() {
        let mut provider = Mock::new(Profile::parse(OFFLINE).unwrap()).unwrap();
        for lang in [None, Some("en"), Some("ru")] {
            assert_eq!(
                provider.transcribe(&[1, -1], lang).unwrap(),
                if lang == Some("en") {
                    "What's your name?"
                } else {
                    "Как тебя зовут?"
                }
            );
        }
        assert!(!Morrowind::accepts_transcript("hello [ZDORPG_ACK]1"));
    }
}
