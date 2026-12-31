//! Offline provider contracts. No HTTP client or credential reader is linked here.
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fmt;
use url::Url;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidProfile,
    LiveDisabled,
    InvalidInput,
    Http(u16),
    InvalidResponse,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "provider error: {self:?}")
    }
}

impl std::error::Error for Error {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    mode: Mode,
    gateway: Option<Gateway>,
    pub models: Models,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Mock,
    Litellm,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Gateway {
    origin: String,
    key_file: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Models {
    pub chat: String,
    pub target: String,
    pub summary: String,
    pub stt: String,
    pub tts: String,
    pub voice: String,
    pub embed: Option<String>,
}

impl Profile {
    pub fn parse(source: &str) -> Result<Self, Error> {
        // TOML and URL errors can echo the original input.
        let profile: Self = toml::from_str(source).map_err(|_| Error::InvalidProfile)?;
        let m = &profile.models;
        for id in [&m.chat, &m.target, &m.summary, &m.stt, &m.tts, &m.voice]
            .into_iter()
            .chain(&m.embed)
        {
            if id.is_empty()
                || id.len() > 256
                || id.chars().any(|c| c.is_control() || c.is_whitespace())
                || id.contains("://")
            {
                return Err(Error::InvalidProfile);
            }
        }
        match (&profile.mode, &profile.gateway) {
            (Mode::Mock, None) => (),
            (Mode::Litellm, Some(gateway)) => gateway.validate()?,
            _ => return Err(Error::InvalidProfile),
        }
        Ok(profile)
    }
}

impl Gateway {
    fn validate(&self) -> Result<(), Error> {
        let url = Url::parse(&self.origin).map_err(|_| Error::InvalidProfile)?;
        // Validate the original spelling too: URL normalization removes dot segments.
        let authority = self
            .origin
            .strip_prefix("https://")
            .ok_or(Error::InvalidProfile)?;
        if !url.has_host()
            || authority
                .strip_suffix('/')
                .unwrap_or(authority)
                .contains(['/', '\\', '?', '#', '@'])
            || authority
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(Error::InvalidProfile);
        }
        let name = self
            .key_file
            .strip_prefix("~/.config/project-harness/keys/")
            .ok_or(Error::InvalidProfile)?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(Error::InvalidProfile);
        }
        Ok(())
    }
}

pub struct Request {
    pub method: &'static str,
    pub path: &'static str,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

struct Response {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
}

const JSON: &str = "application/json";
const MP3: &str = "audio/mpeg";

impl Response {
    fn json(value: Value) -> Self {
        Self {
            status: 200,
            content_type: JSON,
            body: value.to_string().into_bytes(),
        }
    }

    fn text(&self, pointer: &str) -> Result<String, Error> {
        serde_json::from_slice::<Value>(&self.body)
            .ok()
            .and_then(|v| {
                v.pointer(pointer)?
                    .as_str()
                    .map(str::trim)
                    .map(String::from)
            })
            .filter(|s| !s.is_empty())
            .ok_or(Error::InvalidResponse)
    }
}

pub struct Mock {
    models: Models,
    pub requests: VecDeque<Request>,
    failure: Option<Response>,
}

impl Mock {
    pub fn new(profile: Profile) -> Result<Self, Error> {
        if !matches!(profile.mode, Mode::Mock) {
            return Err(Error::LiveDisabled);
        }
        Ok(Self {
            models: profile.models,
            requests: VecDeque::new(),
            failure: None,
        })
    }

    fn post(
        &mut self,
        path: &'static str,
        content_type: &'static str,
        body: Vec<u8>,
        expected: Response,
    ) -> Result<Response, Error> {
        if self.requests.len() == 32 {
            self.requests.pop_front();
        }
        self.requests.push_back(Request {
            method: "POST",
            path,
            content_type,
            body,
        });
        let mime = expected.content_type;
        let response = self.failure.take().unwrap_or(expected);
        if !(200..300).contains(&response.status) {
            return Err(Error::Http(response.status));
        }
        if response.content_type != mime {
            return Err(Error::InvalidResponse);
        }
        Ok(response)
    }

    pub fn chat(
        &mut self,
        npc_id: &str,
        question: &str,
        previous: Option<(&str, &str)>,
    ) -> Result<String, Error> {
        if npc_id.is_empty() || question.trim().is_empty() {
            return Err(Error::InvalidInput);
        }
        let mut messages = vec![
            json!({"role":"system","content":format!("Ты {npc_id}. Отвечай кратко по-русски. Не выдумывай событий.")}),
        ];
        if let Some((q, a)) = previous {
            messages.push(json!({"role":"user","content":q}));
            messages.push(json!({"role":"assistant","content":a}));
        }
        messages.push(json!({"role":"user","content":question}));
        let body = json!({"model":self.models.chat,"stream":false,"messages":messages});
        let answer = match (npc_id, previous) {
            ("demo_merchant", Some(_)) => "Помню наш разговор. Хочешь посмотреть товар?",
            ("arrille", None) => "Меня зовут Аррилл.",
            ("arrille", Some(_)) => "Я уже представился. Хочешь посмотреть товар?",
            _ => "Да, я здесь. Что тебе нужно?",
        };
        let response = Response::json(json!({"choices":[{"message":{"content":answer}}]}));
        self.post(
            "/v1/chat/completions",
            JSON,
            body.to_string().into_bytes(),
            response,
        )?
        .text("/choices/0/message/content")
    }

    pub fn synthesize(&mut self, text: &str) -> Result<f64, Error> {
        if text.trim().is_empty() || text.trim_start().starts_with(['{', '[', '<']) {
            return Err(Error::InvalidInput);
        }
        let body = json!({"model":self.models.tts, "voice":self.models.voice, "input":text, "response_format":"mp3"});
        let clip = silent_mp3();
        let response = Response {
            status: 200,
            content_type: MP3,
            body: clip.clone(),
        };
        let audio = self.post(
            "/v1/audio/speech",
            JSON,
            body.to_string().into_bytes(),
            response,
        )?;
        // Only the known silence fixture is valid here. Live audio will need a decoder.
        if audio.body != clip {
            return Err(Error::InvalidResponse);
        }
        Ok(2.4)
    }

    /// Build a mock transcription request for synthetic mono PCM16 at 16 kHz.
    pub fn transcribe(&mut self, samples: &[i16], language: Option<&str>) -> Result<String, Error> {
        if samples.is_empty()
            || samples.len() > 30 * 16000
            || samples.iter().all(|&x| x == 0)
            || !matches!(language, None | Some("ru" | "en"))
        {
            return Err(Error::InvalidInput);
        }
        let mut body = Vec::new();
        let mut field = |key: &str, value: &str| {
            body.extend(
                format!(
                    "--harness\r\nContent-Disposition: form-data; name=\"{key}\"\r\n\r\n{value}\r\n"
                )
                .bytes(),
            );
        };
        field("model", &self.models.stt);
        field("response_format", "json");
        if let Some(lang) = language {
            field("language", lang);
        }
        body.extend(b"--harness\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\nContent-Type: audio/wav\r\n\r\n");
        let length = 2 * samples.len() as u32;
        body.extend(b"RIFF");
        body.extend((length + 36).to_le_bytes());
        body.extend(b"WAVEfmt ");
        body.extend(16u32.to_le_bytes());
        body.extend(1u16.to_le_bytes()); // PCM
        body.extend(1u16.to_le_bytes()); // mono
        body.extend(16000u32.to_le_bytes());
        body.extend(32000u32.to_le_bytes());
        body.extend(2u16.to_le_bytes());
        body.extend(16u16.to_le_bytes());
        body.extend(b"data");
        body.extend(length.to_le_bytes());
        body.extend(samples.iter().flat_map(|x| x.to_le_bytes()));
        body.extend(b"\r\n--harness--\r\n");
        let text = if language == Some("en") {
            "What's your name?"
        } else {
            "Как тебя зовут?"
        };
        self.post(
            "/v1/audio/transcriptions",
            "multipart/form-data; boundary=harness",
            body,
            Response::json(json!({"text": text})),
        )?
        .text("/text")
    }
}

/// 100 empty MPEG-1 Layer III frames, 48 kHz mono, 128 kbit/s.
pub fn silent_mp3() -> Vec<u8> {
    let mut frame = [0u8; 384];
    frame[..4].copy_from_slice(&[0xff, 0xfb, 0x94, 0xc0]);
    frame.repeat(100)
}

#[cfg(test)]
mod tests {
    use super::*;
    const OFFLINE: &str = include_str!("../profiles/offline.toml");
    const LIVE: &str = include_str!("../profiles/litellm.example.toml");

    fn mock() -> Mock {
        Mock::new(Profile::parse(OFFLINE).unwrap()).unwrap()
    }

    #[test]
    fn gateway() {
        for (status, mime, error) in [
            (403, JSON, Error::Http(403)),
            (429, JSON, Error::Http(429)),
            (200, JSON, Error::InvalidResponse),
            (200, MP3, Error::InvalidResponse),
        ] {
            let mut provider = mock();
            provider.failure = Some(Response {
                status,
                content_type: mime,
                body: br#"{"error":"private-server-message"}"#.to_vec(),
            });
            let actual = provider.synthesize("Привет").unwrap_err();
            assert_eq!(actual, error);
            assert!(!actual.to_string().contains("private"));
            assert_eq!(provider.requests.len(), 1);
            let request = &provider.requests[0];
            assert_eq!(request.method, "POST");
            assert_eq!(request.path, "/v1/audio/speech");
            assert_eq!(request.content_type, JSON);
            assert_eq!(
                serde_json::from_slice::<Value>(&request.body).unwrap(),
                json!({
                    "model":"mock-tts","voice":"mock-voice","input":"Привет","response_format":"mp3"
                })
            );
        }
    }

    #[test]
    fn strict_origin_and_secret_reference() {
        let p = Profile::parse(LIVE).unwrap();
        assert_eq!(p.models.embed.as_deref(), Some("lore"));
        assert!(matches!(Mock::new(p), Err(Error::LiveDisabled)));
        let origin = "https://gateway.example.invalid:8443";
        for bad in [
            "https://host/v1",
            "https://host/v1/v1",
            "https://host/v1/..",
            "http://host",
            "https://user:private@host",
            "https://host?key=private",
            "https://host#private",
            "https://host:99999",
            "https://",
            "",
        ] {
            assert!(matches!(
                Profile::parse(&LIVE.replace(origin, bad)),
                Err(Error::InvalidProfile)
            ));
        }
        for bad in [
            LIVE.replace("/keys/local", "/keys/../private"),
            LIVE.replace("key_file", "api_key"),
            LIVE.replace("voice-id", "https://host/a.wav"),
            LIVE.replace("mode = \"litellm\"", "mode = \"mock\""),
            format!("{OFFLINE}\nsecret = \"private\""),
        ] {
            assert!(matches!(Profile::parse(&bad), Err(Error::InvalidProfile)));
        }
    }

    #[test]
    fn chat_preserves_last_exchange() {
        let mut provider = mock();
        let reply = provider.chat("demo_merchant", "Привет", None).unwrap();
        assert_eq!(reply, "Да, я здесь. Что тебе нужно?");
        let next = provider
            .chat("demo_merchant", "Чем торгуешь?", Some(("Привет", &reply)))
            .unwrap();
        assert_ne!(reply, next);
        let request = &provider.requests[1];
        assert_eq!(
            (request.method, request.path, request.content_type),
            ("POST", "/v1/chat/completions", JSON)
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
    fn custom_models_drive_requests() {
        let config = OFFLINE
            .replace("mock-chat", "local/dialogue:7b")
            .replace("mock-tts", "server/speech")
            .replace("mock-voice", "voice-3");
        let mut provider = Mock::new(Profile::parse(&config).unwrap()).unwrap();
        let answer = provider.chat("arrille", "Как тебя зовут?", None).unwrap();
        provider.synthesize(&answer).unwrap();
        let request =
            |index: usize| serde_json::from_slice::<Value>(&provider.requests[index].body).unwrap();
        assert_eq!(request(0)["model"], "local/dialogue:7b");
        assert_eq!(request(1)["model"], "server/speech");
        assert_eq!(request(1)["voice"], "voice-3");
    }

    #[test]
    fn transcription_contract() {
        let mut provider = mock();
        assert!(provider.transcribe(&[0; 100], None).is_err());
        assert!(provider.transcribe(&[1], Some("unknown")).is_err());
        assert!(provider.requests.is_empty());
        for lang in [None, Some("en"), Some("ru")] {
            let result = provider.transcribe(&[1, -1], lang).unwrap();
            assert_eq!(
                result,
                if lang == Some("en") {
                    "What's your name?"
                } else {
                    "Как тебя зовут?"
                }
            );
            let request = provider.requests.back().unwrap();
            assert_eq!(request.method, "POST");
            assert_eq!(request.path, "/v1/audio/transcriptions");
            assert_eq!(
                request.content_type,
                "multipart/form-data; boundary=harness"
            );
            let offset = request.body.windows(4).position(|w| w == b"RIFF").unwrap();
            let headers = std::str::from_utf8(&request.body[..offset]).unwrap();
            assert_eq!(headers.contains("name=\"language\""), lang.is_some());
            assert!(headers.contains("name=\"response_format\"\r\n\r\njson"));
            assert!(headers.contains("name=\"model\"\r\n\r\nmock-stt"));
            let wav = &request.body[offset..];
            assert_eq!(&wav[4..8], &40u32.to_le_bytes());
            assert_eq!(&wav[24..28], &16000u32.to_le_bytes());
            assert_eq!(&wav[40..44], &4u32.to_le_bytes());
            assert_eq!(&wav[44..48], &[1, 0, 255, 255]);
            assert_eq!(&wav[48..], b"\r\n--harness--\r\n");
        }
    }
}
