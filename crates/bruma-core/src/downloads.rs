//! The files that were downloaded, for the list of the next runs, and how the lists say how big they are.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::disk;
use crate::lasting::Lasting;

const FILE: &str = "downloads.json";
/// The older ones leave the list, and their files stay.
pub const MOST: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    /// Where it was saved. Somebody may have moved it since.
    pub path: PathBuf,
    /// Its address, or the one of the page that made it. `None` when neither is of the web.
    pub from: Option<String>,
    /// In bytes.
    pub size: u64,
    /// When it started, in milliseconds since 1970.
    pub at: i64,
}

/// The newest is the first. After an error the file still has what it had, so nobody may replace it.
pub fn read(folder: &Path) -> io::Result<Vec<Finished>> {
    let kept = disk::read(&folder.join(FILE), from_json)?;
    Ok(kept.unwrap_or_default())
}

pub fn write(folder: &Path, files: &[Lasting<Finished>]) -> io::Result<()> {
    let files = files.iter().take(MOST).map(|one| to_json(one));
    let files = json!({ "files": files.collect::<Vec<_>>() });
    disk::replace(&folder.join(FILE), &files.to_string())
}

/// `{"path": "/Users/ana/Downloads/a.zip", "from": "https://a.test/a.zip", "size": 5, "at": 1800000000000}`
fn to_json(one: &Finished) -> Value {
    json!({ "path": one.path.to_string_lossy(), "from": one.from, "size": one.size, "at": one.at })
}

/// One that makes no sense only loses itself.
fn from_json(value: &Value) -> Option<Vec<Finished>> {
    let files = value["files"].as_array()?.iter();
    let read = |one: &Value| {
        Some(Finished {
            path: one["path"].as_str()?.into(),
            from: one["from"].as_str().map(Into::into),
            size: one["size"].as_u64()?,
            at: one["at"].as_i64()?,
        })
    };
    Some(files.filter_map(read).take(MOST).collect())
}

/// As the Finder says it.
pub fn size(bytes: u64) -> String {
    let mut amount = bytes as f64 / 1000.0;
    let mut units = ["KB", "MB", "GB"].into_iter().peekable();
    let mut unit = units.next().unwrap_or_default();
    // From here on it would be written as 1000.
    while amount >= 999.5 && units.peek().is_some() {
        amount /= 1000.0;
        unit = units.next().unwrap_or_default();
    }
    if bytes < 1000 {
        format!("{bytes} bytes")
    } else if unit == "KB" || amount >= 99.95 {
        format!("{amount:.0} {unit}")
    } else {
        let amount = format!("{amount:.1}").replace('.', ",");
        format!("{} {unit}", amount.trim_end_matches(",0"))
    }
}

pub fn left(time: Duration) -> String {
    let seconds = time.as_secs_f64().ceil() as u64;
    let (n, unit) = match seconds {
        0..60 => (seconds.max(1), "s"),
        60..3600 => (seconds.div_ceil(60), "min"),
        _ => (seconds.div_ceil(3600), "h"),
    };
    let verb = if n == 1 { "queda" } else { "quedan" };
    format!("{verb} {n} {unit}")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn file(number: i64) -> Lasting<Finished> {
        Lasting::was_kept(Finished {
            path: format!("/Downloads/{number}.zip").into(),
            from: (number % 2 == 0).then(|| format!("https://a.test/{number}")),
            size: 5,
            at: number,
        })
    }

    #[test]
    fn come_back_the_next_time_but_not_all_of_them() {
        let folder = std::env::temp_dir().join(format!("bruma-downloads-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(read(&folder).unwrap(), []);
        let all: Vec<_> = (0..MOST as i64 + 5).map(file).collect();
        write(&folder, &all).unwrap();
        let wanted: Vec<_> = all[..MOST].iter().map(|one| (**one).clone()).collect();
        assert_eq!(read(&folder).unwrap(), wanted);
        let some = r#"{"files": [{"path": 1}, 7, {"path": "/a", "size": 1, "at": 2, "new": 3}]}"#;
        fs::write(folder.join(FILE), some).unwrap();
        assert_eq!(read(&folder).unwrap().len(), 1);
        fs::write(folder.join(FILE), "nothing").unwrap();
        assert_eq!(read(&folder).unwrap(), []);
        assert!(folder.join("downloads.broken").exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn sizes_are_short() {
        for (bytes, text) in [
            (0, "0 bytes"),
            (999, "999 bytes"),
            (1_000, "1 KB"),
            (999_600, "1 MB"),
            (12_340_000, "12,3 MB"),
            (99_960_000, "100 MB"),
            (5_000_000_000_000, "5000 GB"),
        ] {
            assert_eq!(size(bytes), text);
        }
    }

    #[test]
    fn the_time_left_is_rounded_up() {
        for (seconds, text) in [
            (0.0, "queda 1 s"),
            (9.2, "quedan 10 s"),
            (61.0, "quedan 2 min"),
            (3600.0, "queda 1 h"),
        ] {
            assert_eq!(left(Duration::from_secs_f64(seconds)), text);
        }
    }
}
