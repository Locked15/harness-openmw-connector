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
        previous: Option<(String, String)>,
    },
    Speak(String),
}
pub enum Output {
    Words(String),
    Target(String),
    Answer(String),
    Clip(Option<(Vec<u8>, f64)>),
}
type Result = std::result::Result<Output, Error>;

fn execute(provider: &mut Provider, job: Job, lang: &str) -> Result {
    Ok(match job {
        Job::Transcribe(pcm) => Output::Words(provider.transcribe(&pcm, Some(lang))?),
        Job::Classify(words, candidates) => Output::Target(provider.classify(&words, &candidates)?),
        Job::Reply {
            id,
            name,
            question,
            previous,
        } => Output::Answer(provider.reply(
            &id,
            &name,
            &question,
            previous.as_ref().map(|(q, a)| (q.as_str(), a.as_str())),
            lang,
        )?),
        Job::Speak(text) => match provider.speech(&text) {
            Ok(clip) => Output::Clip(Some(clip)),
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
