//! Black-box OMWSE v1 contract. Only the optional host test needs another build.
use serde_json::{Value, json};
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const BINARY: &str = env!("CARGO_BIN_EXE_harness");
const PRIVATE: &str = "private-turn-72c45";
const WAIT: Duration = Duration::from_secs(8);

fn profile() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("profiles/offline.toml")
}

fn request(id: u32, text: &str) -> Value {
    json!({"version":1,"id":id,"service":"harness.chat","record":"arrille",
           "instance":"0x1050ed1","name":"Arrille","text":text})
}

fn line(frame: &Value) -> String {
    format!("{frame}\n")
}

fn run(input: &[u8], english: bool) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(BINARY)
        .arg("omwse")
        .arg(profile())
        .args(english.then_some("--en"))
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(fs::read_dir(dir.path()).unwrap().next().is_none());
    for bytes in [&output.stdout, &output.stderr] {
        assert!(
            !String::from_utf8_lossy(bytes).contains(PRIVATE),
            "private input disclosed"
        );
    }
    output
}

fn reply(id: u32, text: &str) -> Value {
    json!({"version":1,"id":id,"text":text})
}

fn frames(output: &Output) -> Vec<Value> {
    let stdout = std::str::from_utf8(&output.stdout).unwrap();
    assert!(stdout.is_empty() || stdout.ends_with('\n'));
    stdout
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect()
}

#[test]
fn bilingual_chat_is_text_only_and_stateless_between_instances() {
    for (english, question, expected) in [
        (false, "Как тебя зовут?", "Меня зовут Аррилл."),
        (true, "What is your name?", "My name is Arrille."),
    ] {
        let first = request(1, &format!("{question} {PRIVATE}"));
        let mut next = request(u32::MAX, question);
        next["instance"] = json!("0x2");
        let output = run((line(&first) + &line(&next)).as_bytes(), english);
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        assert_eq!(
            frames(&output),
            [reply(1, expected), reply(u32::MAX, expected)]
        );
    }
}

#[test]
fn action_syntax_returns_only_a_local_refusal_and_keeps_chat_alive() {
    let first = request(1, "[Хватаю топор и бью кузнеца]");
    let next = request(2, "Hello. [I steal the cup]");
    let last = request(3, "What is your name?");
    let input = line(&first) + &line(&next) + &line(&last);
    for (english, refusal, answer) in [
        (
            false,
            "Не выходит. Проверь, что у тебя под рукой.",
            "Меня зовут Аррилл.",
        ),
        (
            true,
            "That won't work. Check what's within reach.",
            "My name is Arrille.",
        ),
    ] {
        let out = run(input.as_bytes(), english);
        assert!(out.status.success());
        assert_eq!(
            frames(&out),
            [reply(1, refusal), reply(2, refusal), reply(3, answer)]
        );
    }
}

#[test]
fn invalid_v1_frames_fail_closed_without_echoing_input() {
    for (key, value) in [
        ("version", json!(2)),
        ("id", json!(0)),
        ("service", json!("foreign.chat")),
        ("instance", json!("")),
        ("text", json!(format!("{PRIVATE}\nnext"))),
        ("text", json!("я".repeat(513))),
        ("command", json!("activate")),
    ] {
        let mut frame = request(1, PRIVATE);
        frame[key] = value;
        let output = run(line(&frame).as_bytes(), false);
        assert!(!output.status.success(), "{key}");
        assert!(output.stdout.is_empty(), "{key}");
    }
    for bytes in [
        format!("{{broken {PRIVATE}\n").into_bytes(),
        request(1, PRIVATE).to_string().into_bytes(),
        vec![0xff, b'\n'],
        vec![b'x'; 16385],
    ] {
        let output = run(&bytes, false);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn duplicate_or_decreasing_id_cannot_get_a_second_reply() {
    for id in [42, 41] {
        let input = line(&request(42, "Hello")) + &line(&request(id, PRIVATE));
        let out = run(input.as_bytes(), true);
        assert!(!out.status.success());
        assert_eq!(frames(&out), [reply(42, "My name is Arrille.")]);
    }
}

struct Host(Child);

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Host {
    fn wait_for(&mut self, file: &Path, accept: impl Fn(&str) -> bool) -> String {
        let start = Instant::now();
        loop {
            let frame = fs::read_to_string(file).unwrap_or_default();
            if accept(&frame) {
                return frame;
            }
            assert!(
                self.0.try_wait().unwrap().is_none(),
                "OMWSE host exited early"
            );
            assert!(start.elapsed() < WAIT, "OMWSE mailbox deadline exceeded");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

fn hex(text: &str) -> String {
    use std::fmt::Write;
    let mut encoded = String::new();
    for byte in text.bytes() {
        write!(encoded, "{byte:02x}").unwrap();
    }
    encoded
}

// OMWSE_BIN=/absolute/path/to/omwse cargo test --offline --locked --test extension_contract -- --ignored
#[test]
#[ignore = "requires an explicitly supplied OMWSE_BIN"]
fn external_omwse_host_round_trip() {
    let binary = PathBuf::from(env::var_os("OMWSE_BIN").expect("specify OMWSE_BIN"))
        .canonicalize()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("openmw.log");
    let mailbox = dir.path().join("reply.txt");
    fs::write(&log, "").unwrap();
    let mut host = Host(
        Command::new(binary)
            .arg("serve")
            .arg(&log)
            .arg(&mailbox)
            .args(["harness.chat", "--", BINARY, "omwse"])
            .arg(profile())
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let ready = host.wait_for(&mailbox, |s| s.ends_with(" 0 ready -\n"));
    let nonce = ready.split_ascii_whitespace().nth(1).unwrap();
    assert_eq!(ready, format!("OMWSE1 {nonce} 0 ready -\n"));
    assert!((16..=32).contains(&nonce.len()));
    assert!(
        nonce
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    let mut log = OpenOptions::new().append(true).open(log).unwrap();
    for (id, question, answer) in [
        (1, "Как тебя зовут?", "Меня зовут Аррилл."),
        (
            2,
            "[Беру стакан]",
            "Не выходит. Проверь, что у тебя под рукой.",
        ),
    ] {
        writeln!(
            log,
            "[Engine] [OMWSE1] {nonce} {id} harness.chat {} {} {} {}",
            hex("arrille"),
            hex("0x1050ed1"),
            hex("Arrille"),
            hex(question)
        )
        .unwrap();
        let expected = format!("OMWSE1 {nonce} {id} ok {}\n", hex(answer));
        host.wait_for(&mailbox, |s| s == expected);
    }
}

#[test]
fn contracts_report_matches_the_linked_build_without_a_game_or_profile() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(BINARY)
        .arg("contracts")
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    assert!(fs::read_dir(dir.path()).unwrap().next().is_none());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["connector"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        report["core"]["package"],
        harness_core::contract::PACKAGE_VERSION
    );
    assert_eq!(
        report["core"]["api"],
        json!(harness_core::contract::current())
    );
    assert_eq!(report["requires"]["major"], 1);
    let required = report["requires"]["features"].as_array().unwrap();
    assert_eq!(
        required.contains(&json!("audio.capture")),
        cfg!(feature = "microphone")
    );
    assert_eq!(
        report["omwse"],
        json!({"version":1,"service":"harness.chat","actions":false})
    );
}
