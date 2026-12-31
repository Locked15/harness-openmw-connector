//! An explicit per-world opt-in is required before writing dialogue to disk.
use crate::{memory::Memory, replay::Result};
use std::fs::File;
#[cfg(unix)]
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::Path,
};

pub fn open(name: Option<&str>) -> Result<(Memory, Option<File>)> {
    let Some(name) = name else {
        return Ok((Memory::open(":memory:")?, None));
    };
    #[cfg(unix)]
    {
        persistent(Path::new(".local"), name)
    }
    #[cfg(not(unix))]
    {
        let _ = name;
        Err("private world storage unavailable".into())
    }
}

#[cfg(unix)]
fn persistent(base: &Path, name: &str) -> Result<(Memory, Option<File>)> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err("invalid world identifier".into());
    }
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    let dir = base.join("worlds");
    for folder in [base, dir.as_path()] {
        if !folder.try_exists()? {
            fs::DirBuilder::new().mode(0o700).create(folder)?;
        }
        let meta = folder.symlink_metadata()?;
        if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
            return Err("world storage requires a private directory (0700)".into());
        }
    }
    let path = dir.join(format!("{name}.sqlite"));
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.uid() != uid || meta.mode() & 0o777 != 0o600 || meta.nlink() != 1 {
        return Err("invalid world file".into());
    }
    drop(file);
    // Keep advisory process exclusion independent of SQLite's own locks.
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path.with_extension("lock"))?;
    lock.try_lock()?;
    let mut db = Memory::open(&path)?;
    db.load_checkpoint(None)?;
    Ok((db, Some(lock)))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn only_a_matching_game_save_can_recall_across_sessions() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join(".local");
        assert!(persistent(&root, "../other").is_err());
        {
            let (mut memory, _lock) = persistent(&root, "a")?;
            assert!(persistent(&root, "a").is_err());
            memory.remember_turn("merchant", "Q1", "A1")?;
            memory.save("save1")?;
            memory.remember_turn("merchant", "Q2", "A2")?;
        }
        let (mut memory, _lock) = persistent(&root, "a")?;
        assert!(memory.last_turn("merchant")?.is_none());
        memory.load_checkpoint(Some("save1"))?;
        assert_eq!(memory.last_turn("merchant")?.unwrap().1, "A1");
        memory.load_checkpoint(Some("unknown"))?;
        assert!(memory.last_turn("merchant")?.is_none());
        Ok(())
    }
}
