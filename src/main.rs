mod portable;

use harness::{
    dialogue::{npc_name, voice_text},
    providers::{Profile, Provider},
    replay,
};
use std::{fs, time::Instant};

fn check_gateway(
    file: &str,
    mode: &str,
    speech_only: bool,
    save_sample: bool,
) -> replay::Result<()> {
    let sample = std::path::Path::new(".local/tts-probe.mp3");
    if save_sample
        && (!std::path::Path::new(".local").is_dir()
            || std::path::Path::new(".local").is_symlink()
            || sample.try_exists()?)
    {
        return Err("prepare a private .local directory without an existing sample".into());
    }
    let profile = Profile::parse(&fs::read_to_string(file)?)?;
    let mut provider = Provider::new(profile, mode == "--live")?;
    if !speech_only {
        let start = Instant::now();
        let response = provider.reply(
            "arrille",
            npc_name(true, "arrille"),
            voice_text(false, "voice.probe.question"),
            None,
            "ru",
        )?;
        println!(
            "chat ok chars={} elapsed_ms={}",
            response.chars().count(),
            start.elapsed().as_millis()
        );
    }
    let start = Instant::now();
    let sample_text = voice_text(false, "line.name").replace("{name}", npc_name(false, "arrille"));
    let (bytes, seconds) = provider.speech(&sample_text)?;
    println!(
        "speech ok bytes={} duration_s={seconds:.3} elapsed_ms={}",
        bytes.len(),
        start.elapsed().as_millis()
    );
    if save_sample {
        use std::io::Write;
        let mut tmp = tempfile::NamedTempFile::new_in(".local")?;
        tmp.write_all(&bytes)?;
        tmp.persist_noclobber(sample)?;
    }
    Ok(())
}

fn replay_once() -> replay::Result<()> {
    let dir = tempfile::tempdir()?;
    let report = replay::run(
        dir.path(),
        replay::LOG,
        Profile::parse(replay::PROFILE)?,
        &[1; 1600],
    )?;
    if report.messages.len() != 3 || !report.audio_acked || report.pending != 0 {
        return Err("incomplete replay".into());
    }
    for msg in report.messages {
        println!("{}", serde_json::to_string(&msg)?);
    }
    println!(
        "mock calls={} pending={} t1,t2,t4,t5,t6 (us)={:?} t7=unmeasured",
        report.calls,
        report.pending,
        report.stages_us.unwrap()
    );
    Ok(())
}

fn main() -> replay::Result<()> {
    harness::compatibility::check()
        .map_err(|why| format!("incompatible Harness Core API: {why:?}"))?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.is_empty() && portable::automatic() {
        return portable::play(&[], true);
    }
    match args.as_slice() {
        [cmd, rest @ ..] if cmd=="play" => portable::play(rest, false),
        [cmd] if cmd=="contracts" => {
            println!("{}", harness::compatibility::report());
            Ok(())
        }
        [cmd,file,mode,flag] if cmd=="check-speech" && mode=="--live" && flag=="--save-sample" => check_gateway(file,mode,true,true),
        [cmd, rest @ ..] if cmd=="omwse" => harness::omwse::run(rest),
        [cmd, rest @ ..] if cmd=="dialogue" => harness::dialogue::run(rest),
        [cmd, rest @ ..] if cmd=="run" => harness::voice::run(rest),
        [cmd,file,mode] if matches!(cmd.as_str(),"check-gateway"|"check-speech") && matches!(mode.as_str(),"--live"|"--mock") => check_gateway(file,mode,cmd=="check-speech",false),
        [cmd] if cmd=="replay" => replay_once(),
        [cmd, file] if cmd == "check-profile" => {
            Profile::parse(&fs::read_to_string(file)?)?;
            println!("Valid profile. No key read or network access.");
            Ok(())
        }
        [cmd, dir] if cmd == "prepare" => {
            let root = std::path::Path::new(dir);
            fs::create_dir(root)?;
            replay::prepare(root,&replay::new_session())
        }
        [cmd,dir,log] if cmd=="probe"=>{
            let r=replay::probe(dir.as_ref(),log.as_ref())?;
            println!("Transport ACK received. Mock only. t1,t2,t4,t5,t6 (us)={:?} t7=unmeasured",r.stages_us.unwrap());
            Ok(())
        }
        _ => Err("usage: harness play [-- <game-options>] | run <mod-dir> <log> <profile> [--live] [--mic|--mic-once|--pcm-once=N] [--allow-follow] [--dialogue-dir=<dir> [--ui=en|ru]] [--en] [--world=<name>] | omwse <profile> [--live] [--en] | dialogue <dir> <profile> [--live] [--en] [--ui=en|ru] [--limit=N] | contracts | replay | check-gateway <file> --live|--mock | check-speech <file> --live|--mock [--save-sample] | check-profile <file> | prepare <new-dir> | probe <mod-dir> <log>".into()),
    }
}
