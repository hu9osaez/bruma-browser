//! Files that only their owner can read and that are never half written.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub const OWNER_ONLY: u32 = 0o600;

/// Replaces the content of `file` with `what`. When it fails the file stays as it was.
pub fn replace(file: &Path, what: impl AsRef<[u8]>) -> io::Result<()> {
    let new = file.with_extension("new");
    fs::create_dir_all(file.parent().unwrap_or(file))?;
    let mut options = OpenOptions::new();
    options
        .write(true)
        .create(true)
        .truncate(true)
        .mode(OWNER_ONLY);
    let mut open = options.open(&new)?;
    open.write_all(what.as_ref())?;
    // Without it a power cut can leave the new name with nothing inside.
    open.sync_all()?;
    fs::rename(new, file)
}

/// Parses `file`, or returns `None` when it does not exist. A file that makes no sense gets another name, in case
/// something can be recovered from it. After an error the file still has what it had, so nobody may replace it.
pub fn read<T>(
    file: &Path,
    parse: impl FnOnce(&serde_json::Value) -> Option<T>,
) -> io::Result<Option<T>> {
    let text = match fs::read(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        text => text?,
    };
    let value = serde_json::from_slice(&text).ok();
    let read = value.and_then(|value| parse(&value));
    if read.is_none() {
        fs::rename(file, file.with_extension("broken"))?;
    }
    Ok(read)
}
