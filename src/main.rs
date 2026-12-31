use harness::{providers::Profile, replay};
use std::fs;

fn main() -> replay::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [cmd] if cmd == "replay" => {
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
        }
        [cmd, file] if cmd == "check-profile" => {
            Profile::parse(&fs::read_to_string(file)?)?;
            println!("Valid profile. No key read or network access.");
        }
        [cmd, dir] if cmd == "prepare" => {
            let root = std::path::Path::new(dir);
            fs::create_dir(root)?;
            replay::prepare(root,&replay::new_session())?;
        }
        [cmd,dir,log] if cmd=="probe"=>{
            let r=replay::probe(dir.as_ref(),log.as_ref())?;
            println!("Transport ACK received. Mock only. t1,t2,t4,t5,t6 (us)={:?} t7=unmeasured",r.stages_us.unwrap());
        }
        _ => return Err("usage: harness replay | check-profile <file> | prepare <new-dir> | probe <mod-dir> <log>".into()),
    }
    Ok(())
}
