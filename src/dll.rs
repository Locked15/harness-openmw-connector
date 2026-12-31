//! Blocking native entry point. The host owns the event loop and stop signal.
use std::{
    panic::catch_unwind,
    path::{Path, PathBuf},
};

/// Run a single text-only dialogue session. Return 0 on stop, -1 on error,
/// and -2 for a caught Rust panic. No signal handlers are installed.
///
/// # Safety
/// The directory must be readable for `size` bytes throughout the call.
/// Callbacks must remain valid, return promptly and never unwind.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omwse_dialogue_v1(
    directory: *const u8,
    size: usize,
    live: i32,
    is_running: Option<extern "C" fn() -> i32>,
    ready: Option<extern "C" fn()>,
) -> i32 {
    catch_unwind(|| {
        let (Some(running), Some(ready)) = (is_running, ready) else {
            return -1;
        };
        if directory.is_null() || !(1..=131072).contains(&size) {
            return -1;
        }
        // SAFETY: bounded slice of the caller's UTF-8 bytes.
        let bytes = unsafe { std::slice::from_raw_parts(directory, size) };
        let Ok(value) = std::str::from_utf8(bytes) else {
            return -1;
        };
        let dir = Path::new(value);
        if !dir.is_absolute()
            || dir.file_name() != Some("OMWSE".as_ref())
            || value.contains('\0')
            || crate::compatibility::check().is_err()
        {
            return -1;
        }
        let profile: PathBuf = match live {
            0 => dir.join("offline.toml"),
            #[cfg(target_os = "macos")]
            1 => match std::env::var_os("OMWSE_PROFILE") {
                Some(path) if Path::new(&path).is_absolute() => path.into(),
                _ => return -1,
            },
            _ => return -1,
        };
        let Some(file) = profile.to_str() else {
            return -1;
        };
        if !profile.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return -1;
        }
        match crate::dialogue::serve_library(dir, file, live == 1, running, ready) {
            Ok(()) => 0,
            Err(_) => -1,
        }
    })
    .unwrap_or(-2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static READY: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn ready() {
        READY.fetch_add(1, Ordering::SeqCst);
    }
    extern "C" fn stop() -> i32 {
        0
    }

    #[test]
    fn offline_lifecycle() {
        let call = |s: &[u8], mode| unsafe {
            omwse_dialogue_v1(s.as_ptr(), s.len(), mode, Some(stop), Some(ready))
        };
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("OMWSE");
        std::fs::create_dir(&dir).unwrap();
        let path = dir.to_str().unwrap().as_bytes();
        for bad in [b"OMWSE".as_slice(), b"\xff", path] {
            assert_eq!(call(bad, 0), -1)
        }
        std::fs::write(dir.join("offline.toml"), crate::replay::PROFILE).unwrap();
        assert_eq!(call(path, 2), -1);
        #[cfg(not(target_os = "macos"))]
        assert_eq!(call(path, 1), -1);
        assert_eq!(READY.load(Ordering::SeqCst), 0);
        for n in 1..=2 {
            assert_eq!(call(path, 0), 0);
            assert!(dir.join("ui.txt").is_file());
            assert_eq!(READY.load(Ordering::SeqCst), n);
        }
    }
}
