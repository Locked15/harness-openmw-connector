//! Immutable per-request directories negotiated by the library and UI host.
use super::{Connection, Memory, Result, backoff, encode_response, snapshot};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

const FEATURE: &[u8] = b"transactions-v2\n";

fn ordinary(path: &Path, directory: bool) -> io::Result<bool> {
    let meta = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Ok(false);
        }
    }
    Ok(if directory {
        meta.is_dir()
    } else {
        meta.is_file()
    })
}

fn create(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    tmp.write_all(bytes)?;
    tmp.flush()?;
    tmp.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}

fn session(root: &Path) -> io::Result<Option<PathBuf>> {
    let path = root.join("session.active");
    match ordinary(&path, false) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Ok(false) => return Ok(None),
        result => {
            result?;
        }
    }
    let token = snapshot(&path)?;
    Ok(
        (token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| root.join(format!("transactions-{token}"))),
    )
}

fn newest(dir: &Path) -> io::Result<u64> {
    let mut highest = 0;
    for entry in dir.read_dir()? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if let Ok(id) = name.parse::<u64>()
            && id > highest
            && id.to_string() == name
            && entry.file_type()?.is_dir()
        {
            highest = id;
        }
    }
    Ok(highest)
}

pub(super) struct Transport {
    previous: Option<PathBuf>,
    pinned: Option<PathBuf>,
    highest: u64,
    retired: bool,
}

impl Transport {
    pub(super) fn prepare(root: &Path) -> io::Result<Self> {
        let path = root.join("features.v2");
        match ordinary(&path, false) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => create(&path, FEATURE)?,
            Ok(true) if snapshot(&path)?.as_bytes() == FEATURE => (),
            _ => return Err(io::ErrorKind::InvalidData.into()),
        }
        // The launcher publishes a new token only after the ready callback.
        Ok(Self {
            previous: session(root)?,
            pinned: None,
            highest: 0,
            retired: false,
        })
    }

    pub(super) fn poll(
        &mut self,
        connection: &mut Connection,
        memory: &mut Memory,
        stamp: &mut String,
    ) -> Result<()> {
        match self.step(connection, memory, stamp) {
            Err(err)
                if self.pinned.is_some()
                    && (backoff(err.as_ref(), 0).is_some()
                        || err.downcast_ref::<io::Error>().is_some_and(|e| {
                            matches!(
                                e.kind(),
                                io::ErrorKind::NotFound
                                    | io::ErrorKind::AlreadyExists
                                    | io::ErrorKind::NotADirectory
                                    | io::ErrorKind::InvalidData
                            )
                        })) =>
            {
                Ok(())
            }
            other => other,
        }
    }

    fn step(
        &mut self,
        connection: &mut Connection,
        memory: &mut Memory,
        stamp: &mut String,
    ) -> Result<()> {
        let root = &connection.dir;
        let active = session(root)?;
        if self.pinned.is_none() {
            match &active {
                Some(path) if active != self.previous && path.symlink_metadata().is_ok() => {
                    self.pinned = active.clone();
                    connection.adapter.pending = None;
                }
                _ => return connection.standalone(memory, stamp),
            }
        }
        let base = self.pinned.as_ref().unwrap();
        if active != self.pinned || !ordinary(base, true)? {
            return Ok(());
        }
        let id = newest(base)?;
        if id == 0 || id < self.highest {
            return Ok(());
        }
        let adapter = &mut connection.adapter;
        if id > self.highest {
            self.highest = id;
            self.retired = false;
            adapter.pending = None;
        }
        if self.retired {
            return Ok(());
        }
        let number = id.to_string();
        let dir = base.join(&number);
        let input = dir.join("request.txt");
        let output = dir.join("response.txt");
        if !ordinary(&dir, true)? || !ordinary(&input, false)? {
            return Ok(());
        }
        match output.symlink_metadata() {
            Ok(_) => {
                self.retired = true;
                adapter.pending = None;
                return Ok(());
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
        let body = snapshot(&input)?;
        if body.lines().next() != Some(number.as_str()) {
            self.retired = true;
            return Ok(());
        }
        adapter.poll_snapshot(&dir, memory, body, |_, key, index, text, control| {
            if key != number
                || session(root)?.as_ref() != Some(base)
                || !ordinary(base, true)?
                || !ordinary(&dir, true)?
                || !ordinary(&input, false)?
                || newest(base)? != id
            {
                return Err(io::ErrorKind::NotFound.into());
            }
            create(
                &output,
                encode_response(key, index, text, control).as_bytes(),
            )
        })?;
        self.retired = adapter.pending.is_none();
        Ok(())
    }
}
