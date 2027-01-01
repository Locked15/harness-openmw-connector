//! Single bounded provider worker. Invalidating a generation also skips queued work.
use crate::providers::{Error, Provider};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver, SyncSender},
};

pub type Candidate = (String, String, f64);
pub enum Job {
    Transcribe(Vec<i16>),
    Classify(String, Vec<Candidate>),
    Reply {
        id: String,
        name: String,
        question: String,
        history: Vec<(String, String)>,
    },
    GradeFollow {
        attempt: String,
        name: String,
    },
    Speak(String),
}
pub enum Output {
    FollowGrade(i16),
    Words(String),
    Target(String),
    Answer(String),
    Clip(Option<(Vec<u8>, f64)>),
}
type Result = std::result::Result<Output, Error>;

fn execute(provider: &mut Provider, job: Job, lang: &str) -> Result {
    Ok(match job {
        Job::GradeFollow { attempt, name } => {
            // No private stats, knowledge flags, decision or internal identifiers.
            let context = serde_json::json!({"name": name, "goal": "Ask to accompany the player"})
                .to_string();
            Output::FollowGrade(provider.score_approach(
                "follow",
                &attempt,
                &context,
                std::time::Duration::from_secs(8),
            )?)
        }
        Job::Transcribe(pcm) => Output::Words(provider.transcribe(&pcm, Some(lang))?),
        Job::Classify(words, candidates) => Output::Target(provider.classify(&words, &candidates)?),
        Job::Reply {
            id,
            name,
            question,
            history,
        } => Output::Answer(
            provider.reply_with_history(
                &id,
                crate::dialogue::npc_name(lang == "en", &name),
                &question,
                &history
                    .iter()
                    .map(|(q, a)| (q.as_str(), a.as_str()))
                    .collect::<Vec<_>>(),
                lang,
            )?,
        ),
        Job::Speak(text) => match provider.speech(&text) {
            Ok(clip) => Output::Clip(Some(clip)),
            Err(Error::SpeechDisabled) => Output::Clip(None),
            Err(e) => {
                eprintln!("Speech unavailable ({e}), using subtitles");
                Output::Clip(None)
            }
        },
    })
}
pub struct Worker {
    send: SyncSender<(u64, Job)>,
    receive: Receiver<(u64, Result)>,
    generation: Arc<AtomicU64>,
}
impl Worker {
    pub fn spawn(mut provider: Provider, lang: &'static str) -> Self {
        let (send, jobs) = mpsc::sync_channel(2);
        let (results, receive) = mpsc::sync_channel(2);
        let generation = Arc::new(AtomicU64::new(0));
        let current = generation.clone();
        std::thread::spawn(move || {
            for (id, job) in jobs {
                if current.load(Ordering::Acquire) != id {
                    continue;
                }
                let result = execute(&mut provider, job, lang);
                if current.load(Ordering::Acquire) == id && results.send((id, result)).is_err() {
                    break;
                }
            }
        });
        Self {
            send,
            receive,
            generation,
        }
    }
    pub fn advance(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::AcqRel) + 1
    }
    pub fn submit(&self, id: u64, job: Job) -> bool {
        self.send.try_send((id, job)).is_ok()
    }
    pub fn result(&self) -> Option<(u64, Result)> {
        self.receive.try_recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{providers::Profile, replay::PROFILE};

    #[test]
    fn a_disabled_voice_delivers_validated_text_without_an_audio_request() {
        let mut profile = Profile::parse(PROFILE).unwrap();
        profile.models.voice = "disabled".into();
        let mut provider = Provider::new(profile, false).unwrap();
        let job = Job::Reply {
            id: "arrille".into(),
            name: "Arrille".into(),
            question: "Как тебя зовут?".into(),
            history: Vec::new(),
        };
        let Output::Answer(answer) = execute(&mut provider, job, "ru").unwrap() else {
            panic!("missing subtitle");
        };
        assert!(answer.contains("Аррилл"));
        assert!(matches!(
            execute(&mut provider, Job::Speak(answer), "ru"),
            Ok(Output::Clip(None))
        ));
        let Provider::Mock(mock) = provider else {
            panic!()
        };
        assert_eq!(mock.requests.len(), 1);
        assert_eq!(mock.requests[0].path, "/v1/chat/completions");
    }

    #[test]
    fn localized_display_name_does_not_change_actor_identity() {
        for (language, display, expected) in [
            ("ru", "Arrille", "Аррилл"),
            ("en", "Аррилл", "Arrille"),
            ("ru", "New Companion", "New Companion"),
        ] {
            let mut provider = Provider::new(Profile::parse(PROFILE).unwrap(), false).unwrap();
            let id = if display == "New Companion" {
                "companion"
            } else {
                "arrille"
            };
            let answer = execute(
                &mut provider,
                Job::Reply {
                    id: id.into(),
                    name: display.into(),
                    question: "Hello".into(),
                    history: Vec::new(),
                },
                language,
            )
            .unwrap();
            if id == "arrille" {
                assert!(matches!(answer,Output::Answer(line) if line.contains(expected)));
            }
            let Provider::Mock(mock) = provider else {
                panic!()
            };
            let payload: serde_json::Value =
                serde_json::from_slice(&mock.requests[0].body).unwrap();
            assert!(
                payload["messages"][0]["content"]
                    .as_str()
                    .unwrap()
                    .contains(expected)
            );
        }
    }
}
