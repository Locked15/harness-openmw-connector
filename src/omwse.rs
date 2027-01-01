//! OMWSE v1 child process. The host can request a line, never an engine action.
use crate::{
    compatibility::{OMWSE_SERVICE, OMWSE_VERSION},
    dialogue::{npc_name, voice_text},
    providers::{Profile, Provider},
    replay::Result,
};
use serde::Deserialize;
use std::io::{BufRead, Write};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u8,
    id: u32,
    service: String,
    record: String,
    instance: String,
    name: String,
    text: String,
}

fn plain(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}

fn serve(
    mut input: impl BufRead,
    mut output: impl Write,
    provider: &mut Provider,
    en: bool,
) -> Result<()> {
    let mut previous = 0;
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        if std::io::Read::take(&mut input, 16385).read_until(b'\n', &mut bytes)? == 0 {
            return Ok(());
        }
        if bytes.len() > 16384 || !bytes.ends_with(b"\n") {
            return Err("invalid OMWSE frame".into());
        }
        let r: Request = serde_json::from_slice(&bytes).map_err(|_| "invalid OMWSE request")?;
        if r.version != OMWSE_VERSION
            || r.id <= previous
            || r.service != OMWSE_SERVICE
            || !plain(&r.record, 128)
            || !plain(&r.instance, 128)
            || !plain(&r.name, 256)
            || !plain(&r.text, 1024)
            || r.text.contains('#')
        {
            return Err("unexpected OMWSE request".into());
        }
        previous = r.id;
        let reply = if r.text.contains(['[', ']']) {
            voice_text(en, "spoken.unsupported").to_owned()
        } else {
            provider
                .reply(
                    &r.record,
                    npc_name(en, &r.name),
                    &r.text,
                    None,
                    if en { "en" } else { "ru" },
                )
                .unwrap_or_else(|_| voice_text(en, "voice.status.unavailable").to_owned())
        };
        if !plain(&reply, 2048) || reply.contains(['#', '<', '>', '{', '}']) {
            return Err("invalid OMWSE reply".into());
        }
        serde_json::to_writer(
            &mut output,
            &serde_json::json!({"version":OMWSE_VERSION,"id":r.id,"text":reply}),
        )?;
        output.write_all(b"\n")?;
        output.flush()?;
    }
}

pub fn run(args: &[String]) -> Result<()> {
    let [profile, flags @ ..] = args else {
        return Err("missing OMWSE profile".into());
    };
    let (mut live, mut en) = (false, false);
    for flag in flags {
        match flag.as_str() {
            "--en" if !en => en = true,
            "--live" if !live => live = true,
            _ => return Err("unknown OMWSE option".into()),
        }
    }
    let profile = Profile::parse(&std::fs::read_to_string(profile)?)?;
    let mut provider = Provider::new(profile, live)?;
    serve(
        std::io::stdin().lock(),
        std::io::stdout().lock(),
        &mut provider,
        en,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ask(request: &str) -> Result<String> {
        let mut provider = Provider::new(Profile::parse(crate::replay::PROFILE)?, false)?;
        let mut out = Vec::new();
        serve(request.as_bytes(), &mut out, &mut provider, false)?;
        Ok(String::from_utf8(out)?)
    }

    #[test]
    fn text_only_frames_require_current_contract() -> Result<()> {
        let req = r#"{"version":1,"id":9,"service":"harness.chat","record":"arrille","instance":"0x1","name":"Arrille","text":"Hello"}"#.to_owned()+"\n";
        let result = ask(&req)?;
        let reply: serde_json::Value = serde_json::from_str(&result)?;
        assert_eq!(reply["id"], 9);
        assert!(
            reply["text"]
                .as_str()
                .unwrap()
                .contains(npc_name(false, "arrille"))
        );
        assert_eq!(reply.as_object().unwrap().len(), 3);
        for bad in [
            req.replace("harness.chat", "harness.take"),
            req.replace("0x1", ""),
            req.replace("Hello", "a#b"),
            req.replace("Hello", &"x".repeat(1025)),
            req.replace("version\":1", "version\":2"),
            req.clone() + &req,
            req.trim().to_owned(),
        ] {
            assert!(ask(&bad).is_err());
        }
        let denied: serde_json::Value =
            serde_json::from_str(&ask(&req.replace("Hello", "[take item]"))?)?;
        assert_eq!(denied["text"], voice_text(false, "spoken.unsupported"));
        Ok(())
    }
}
