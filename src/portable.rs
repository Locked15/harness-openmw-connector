//! Explicit, offline-only launcher for a co-located game and dialogue client.
use harness::{
    providers::{Profile, Provider},
    replay,
};
use std::{
    env,
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

type Launch<T> = Result<T, &'static str>;
const PERIOD: Duration = Duration::from_millis(50);
const BUSY: &str = "portable.busy";
const CLIENT_FAILURE: &str = "portable.stopped";
const USAGE: &str = "portable.usage";
static STOP: AtomicBool = AtomicBool::new(false);

fn english(locale: &str) -> bool {
    locale
        .split(['_', '-', '.', '@'])
        .next()
        .is_some_and(|lang| lang.eq_ignore_ascii_case("en"))
}

fn message(key: &str) -> &'static str {
    let locale = env::var("HARNESS_LANG")
        .or_else(|_| env::var("LANG"))
        .unwrap_or_default();
    harness::dialogue::voice_text(english(&locale), key)
}

fn named_launcher(path: &Path) -> bool {
    path.file_name() == Some(OsStr::new("Start Harness.exe"))
}

pub fn automatic() -> bool {
    cfg!(windows) && env::current_exe().is_ok_and(|path| named_launcher(&path))
}

fn game_args(args: &[String]) -> Launch<&[String]> {
    if args.is_empty() {
        return Ok(args);
    }
    if args[0] != "--" || args.len() < 2 {
        return Err(USAGE);
    }
    let mut seen = std::collections::HashSet::new();
    let mut tokens = args[1..].iter();
    while let Some(flag) = tokens.next() {
        if !seen.insert(flag) {
            return Err(USAGE);
        }
        match flag.as_str() {
            "--no-grab" | "--skip-menu" => (),
            "--replace" if tokens.next().is_some_and(|s| s == "config") => (),
            "--config" | "--start" => {
                let value = tokens.next().ok_or(USAGE)?;
                if value.trim().is_empty()
                    || value.trim_start().starts_with('-')
                    || value.chars().any(char::is_control)
                {
                    return Err(USAGE);
                }
            }
            _ => return Err(USAGE),
        }
    }
    Ok(&args[1..])
}

fn ordinary(path: &Path, directory: bool) -> bool {
    let Ok(meta) = path.symlink_metadata() else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Reject reparse points, including directory junctions.
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    if directory {
        meta.is_dir()
    } else {
        meta.is_file()
    }
}

// An advisory lock covers startup and the whole game, including a failed
// client. Never overwrite or clean up another launcher's active marker.
fn lock(dir: &Path) -> Launch<File> {
    let path = dir.join(".harness-play.lock");
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|_| "portable.access")?;
    file.try_lock().map_err(|_| BUSY)?;
    match dir.join("session.active").symlink_metadata() {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(file),
        _ => Err(BUSY),
    }
}

struct Marker {
    path: PathBuf,
    file: Option<File>,
}

impl Marker {
    fn create(dir: &Path) -> Launch<Self> {
        let path = dir.join("session.active");
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Allow readers, deny replacement while this marker is held.
            options.share_mode(1);
        }
        let file = options.open(&path).map_err(|_| "portable.create")?;
        let mut marker = Self {
            path,
            file: Some(file),
        };
        marker
            .file
            .as_mut()
            .unwrap()
            .write_all(b"v1\n")
            .map_err(|_| "portable.write")?;
        Ok(marker)
    }
}

impl Drop for Marker {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let (Ok(own), Ok(now)) = (
                self.file.as_ref().unwrap().metadata(),
                self.path.symlink_metadata(),
            ) else {
                return;
            };
            if (own.dev(), own.ino()) != (now.dev(), now.ino()) {
                return;
            }
        }
        drop(self.file.take());
        if let Err(e) = fs::remove_file(&self.path)
            && e.kind() != io::ErrorKind::NotFound
        {
            eprintln!("{}", message("portable.cleanup"));
        }
    }
}

// This guard owns exactly the process we launched for dialogue, never the game.
struct Client(Child);

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Client {
    fn running(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }

    fn start(
        exe: &Path,
        game: &Path,
        dir: &Path,
        profile: &Path,
        timeout: Duration,
    ) -> Launch<Self> {
        let mut client = Self(
            Command::new(exe)
                .current_dir(game)
                .arg("dialogue")
                .arg(dir)
                .arg(profile)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| "portable.spawn")?,
        );
        let stdout = client.0.stdout.take().unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        thread::Builder::new()
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                let ready = reader.by_ref().take(512).read_line(&mut line).is_ok()
                    && line.ends_with('\n')
                    && (line.trim_end() == "Dialogue ready."
                        || line.starts_with("Dialogue ready. "));
                let _ = tx.send(ready);
                // Keep the pipe open without retaining or forwarding dialogue logs.
                let _ = io::copy(&mut reader, &mut io::sink());
            })
            .map_err(|_| "portable.pipe")?;
        let start = Instant::now();
        while start.elapsed() < timeout && !STOP.load(Ordering::Relaxed) {
            match rx.recv_timeout(PERIOD) {
                Ok(true) if client.running() => return Ok(client),
                Err(mpsc::RecvTimeoutError::Timeout) if client.running() => continue,
                _ => {
                    return Err("portable.not_ready");
                }
            }
        }
        Err("portable.timeout")
    }
}

fn launch(exe: &Path, args: &[String], timeout: Duration) -> Launch<()> {
    let args = game_args(args)?;
    let game = exe.parent().ok_or("portable.game_dir")?;
    let engine = game.join("openmw.exe");
    let dir = game.join("OMWSE");
    let profile = dir.join("offline.toml");
    if !ordinary(&engine, false) || !ordinary(&game.join("MyGUIEngine.dll"), false) {
        return Err("portable.files");
    }
    if !ordinary(&dir, true) || !ordinary(&profile, false) {
        return Err("portable.folder");
    }
    // Opt-in is always false, so a live profile fails before any credential access.
    let config = fs::read_to_string(&profile).map_err(|_| "portable.profile_read")?;
    Profile::parse(&config)
        .and_then(|p| Provider::new(p, false))
        .map_err(|_| "portable.profile")?;
    let _lock = lock(&dir)?;
    let mut client = Client::start(exe, game, &dir, &profile, timeout)?;
    let marker = Marker::create(&dir)?;
    if !client.running() || STOP.load(Ordering::Relaxed) {
        return Err("portable.early_exit");
    }
    let mut engine = Command::new(engine)
        .current_dir(game)
        .args(args)
        .spawn()
        .map_err(|_| "portable.launch")?;
    let mut active = Some((marker, client));
    loop {
        if let Some(status) = engine.try_wait().map_err(|_| "portable.game_status")? {
            if !status.success() {
                return Err("portable.game_failed");
            }
            return if active.is_some() {
                Ok(())
            } else {
                Err(CLIENT_FAILURE)
            };
        }
        if let Some((_, client)) = &mut active
            && (!client.running() || STOP.load(Ordering::Relaxed))
        {
            active = None;
            eprintln!("{}", message(CLIENT_FAILURE));
        }
        thread::sleep(PERIOD);
    }
}

pub fn play(args: &[String], automatic: bool) -> replay::Result<()> {
    let result = (|| {
        let exe = env::current_exe().map_err(|_| "portable.game_dir")?;
        ctrlc::set_handler(|| STOP.store(true, Ordering::Relaxed))
            .map_err(|_| "portable.signal")?;
        launch(&exe, args, Duration::from_secs(15))
    })()
    .map_err(message);
    #[cfg(windows)]
    if automatic && let Err(message) = result {
        // With a double-click the console can disappear before an error is read.
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBoxW(
                owner: *mut std::ffi::c_void,
                text: *const u16,
                title: *const u16,
                flags: u32,
            ) -> i32;
        }
        let text: Vec<_> = message.encode_utf16().chain([0]).collect();
        let title: Vec<_> = "Harness".encode_utf16().chain([0]).collect();
        // SAFETY: both UTF-16 strings remain alive until MessageBoxW returns.
        unsafe {
            MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), 0x10);
        }
    }
    #[cfg(not(windows))]
    let _ = automatic;
    result.map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn diagnostics_are_localized() {
        assert!(english("en_US.UTF-8") && english("EN-gb"));
        assert!(!english("ru_RU.UTF-8") && !english(""));
        for key in [BUSY, CLIENT_FAILURE, USAGE] {
            let en = harness::dialogue::voice_text(true, key);
            let ru = harness::dialogue::voice_text(false, key);
            assert!(!ru.is_empty() && !en.is_empty());
            assert_ne!(ru, en);
        }
    }

    #[test]
    fn exact_name_and_explicit_test_options_only() {
        assert!(named_launcher(Path::new("Game/Start Harness.exe")));
        for other in ["harness.exe", "start harness.exe", "Start Harness.exe.bak"] {
            assert!(!named_launcher(Path::new(other)));
        }
        assert!(game_args(&[]).unwrap().is_empty());
        let flags = args(&[
            "--",
            "--config",
            "C:\\User Files\\test",
            "--replace",
            "config",
            "--no-grab",
            "--skip-menu",
            "--start",
            "Seyda Neen",
        ]);
        assert_eq!(game_args(&flags).unwrap(), &flags[1..]);
        for bad in [
            &["--config", "path"][..],
            &["--"],
            &["--", "--config"],
            &["--", "--live"],
            &["--", "--replace", "data"],
            &["--", "--start", "--skip-menu"],
            &["--", "--config", "\n"],
            &["--", "--start", " "],
            &["--", "--start=x"],
            &["--", "--config", "x", "extra"],
            &["--", "--no-grab", "--no-grab"],
            &["--", "--start", "a", "--start", "b"],
            &["--", "--script-run", "file"],
        ] {
            assert!(game_args(&args(bad)).is_err())
        }
    }

    #[test]
    fn exclusive_session_and_foreign_marker() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let guard = lock(dir).unwrap();
        assert_eq!(lock(dir).unwrap_err(), BUSY);
        drop(guard);
        let path = dir.join("session.active");
        fs::write(&path, "foreign").unwrap();
        assert_eq!(lock(dir).unwrap_err(), BUSY);
        assert!(Marker::create(dir).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "foreign");
        fs::remove_file(&path).unwrap();
        let marker = Marker::create(dir).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"v1\n");
        #[cfg(unix)]
        {
            fs::rename(&path, dir.join("old")).unwrap();
            fs::write(&path, "replacement").unwrap();
        }
        drop(marker);
        #[cfg(unix)]
        assert_eq!(fs::read_to_string(path).unwrap(), "replacement");
        #[cfg(windows)]
        assert!(!path.exists());
    }

    #[cfg(unix)]
    mod processes {
        use super::*;
        use std::os::unix::fs::{PermissionsExt, symlink};

        fn script(path: &Path, body: &str) {
            fs::write(path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }

        fn fixture(client: &str, game: &str) -> (tempfile::TempDir, PathBuf) {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().canonicalize().unwrap().join("Game Files");
            fs::create_dir(&root).unwrap();
            let dir = root.join("OMWSE");
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("offline.toml"), replay::PROFILE).unwrap();
            fs::write(root.join("MyGUIEngine.dll"), "fixture").unwrap();
            let exe = root.join("Start Harness.exe");
            script(&exe, client);
            script(&root.join("openmw.exe"), game);
            (tmp, exe)
        }

        const CLIENT: &str = r#"
            test "$#" -eq 3
            test "$1" = dialogue
            test "$2" = "$(pwd -P)/OMWSE"
            test "$3" = "$2/offline.toml"
            test ! -e "$2/session.active"
            echo 'Dialogue ready. Ctrl+C to stop.'
            exec sleep 4
        "#;
        const TIME: Duration = Duration::from_secs(2);

        #[test]
        fn launcher_uses_its_own_directory_and_preserves_arguments() {
            let (_tmp, exe) = fixture(
                CLIENT,
                r#"
                test "$(cat OMWSE/session.active)" = v1
                test "$#" -eq 4
                test "$1" = --start
                test "$2" = 'a ; $ b'
                test "$3" = --replace
                test "$4" = config
                echo ok > finished
            "#,
            );
            launch(
                &exe,
                &args(&["--", "--start", "a ; $ b", "--replace", "config"]),
                TIME,
            )
            .unwrap();
            let root = exe.parent().unwrap();
            assert!(root.join("finished").is_file());
            assert!(!root.join("OMWSE/session.active").exists());
            assert!(lock(&root.join("OMWSE")).is_ok());
        }

        #[test]
        fn profile_file_and_readiness_fail_closed() {
            for client in ["exit 2", "echo 'not ready'; exec sleep 4", "exec sleep 4"] {
                let (_tmp, exe) = fixture(client, "touch ran");
                assert!(launch(&exe, &[], Duration::from_millis(150)).is_err());
                let root = exe.parent().unwrap();
                assert!(!root.join("ran").exists());
                assert!(!root.join("OMWSE/session.active").exists());
            }
            let (_tmp, exe) = fixture("touch client", "touch ran");
            let root = exe.parent().unwrap();
            let file = root.join("OMWSE/offline.toml");
            fs::write(&file, include_str!("../profiles/litellm.example.toml")).unwrap();
            assert!(launch(&exe, &[], TIME).is_err());
            fs::write(&file, replay::PROFILE).unwrap();
            let engine = root.join("openmw.exe");
            fs::remove_file(&engine).unwrap();
            symlink(&exe, &engine).unwrap();
            assert!(launch(&exe, &[], TIME).is_err());
            assert!(!root.join("client").exists());
        }

        #[test]
        fn client_failure_disarms_ui_without_terminating_game() {
            let (_tmp, exe) = fixture(
                r#"
                echo 'Dialogue ready.'
                while test ! -e opened; do sleep 0.02; done
                exit 3
            "#,
                r#"
                test -e OMWSE/session.active
                touch opened
                n=0
                while test -e OMWSE/session.active && test "$n" -lt 100; do
                    n=$((n+1))
                    sleep 0.02
                done
                test ! -e OMWSE/session.active
                touch finished
            "#,
            );
            assert_eq!(launch(&exe, &[], TIME), Err(CLIENT_FAILURE));
            assert!(exe.parent().unwrap().join("finished").exists());
        }

        #[test]
        fn failed_game_launch_or_exit_removes_marker() {
            let (_tmp, exe) = fixture(CLIENT, "exit 7");
            let root = exe.parent().unwrap();
            assert!(launch(&exe, &[], TIME).is_err());
            assert!(!root.join("OMWSE/session.active").exists());
            fs::set_permissions(root.join("openmw.exe"), fs::Permissions::from_mode(0o600))
                .unwrap();
            assert!(launch(&exe, &[], TIME).is_err());
            assert!(!root.join("OMWSE/session.active").exists());
        }
    }
}
