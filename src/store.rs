//! Reading and writing the JSON files in the data folder. A file that cannot
//! be read is put aside instead of being overwritten by the next save, and
//! the last good copy is used.

use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};

fn sibling(dir: &Path, name: &str, tag: &str) -> PathBuf {
    let stem = name.strip_suffix(".json").unwrap_or(name);
    dir.join(format!("{stem}.{tag}.json"))
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    serde_json::from_slice(bytes).map_err(|e| e.to_string())
}

/// The file, else its last good copy, else the default. Changes nothing.
pub fn load<T: DeserializeOwned + Default>(dir: &Path, name: &str) -> T {
    let file = dir.join(name);
    if !file.exists() {
        return T::default();
    }
    read(&file)
        .or_else(|_| read(&sibling(dir, name, "backup")))
        .unwrap_or_default()
}

/// Like [`load`], for the start of the app: keeps a copy of a good file and
/// puts a damaged one aside. `what` names it in the message for the user.
pub fn load_checked<T: DeserializeOwned + Default>(
    dir: &Path,
    name: &str,
    what: &str,
) -> (T, Option<String>) {
    let file = dir.join(name);
    if !file.exists() {
        return (T::default(), None);
    }
    let backup = sibling(dir, name, "backup");
    match read(&file) {
        Ok(v) => {
            let _ = std::fs::copy(&file, &backup);
            (v, None)
        }
        Err(e) => {
            let damaged = sibling(dir, name, "damaged");
            let kept = match std::fs::copy(&file, &damaged) {
                Ok(_) => format!(
                    " The damaged file was kept as {}.",
                    damaged.file_name().unwrap_or_default().to_string_lossy()
                ),
                Err(_) => String::new(),
            };
            let (v, used) = match read(&backup) {
                Ok(v) => (v, "The last good copy is used."),
                Err(_) => (T::default(), "PulseForge starts with a new one."),
            };
            let note = format!("{what} could not be read ({e}). {used}{kept}");
            (v, Some(note))
        }
    }
}

/// Writes the file in one step: a temporary file, on the disk, then renamed.
pub fn save(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{name}.tmp"));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, dir.join(name))
}

/// [`save`] for a full path.
pub fn save_path(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => save(dir, &name.to_string_lossy(), bytes),
        _ => Err(std::io::ErrorKind::InvalidInput.into()),
    }
}

/// Deletes the file and its last good copy. Missing files are fine.
pub fn remove(path: &Path) -> std::io::Result<()> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(std::io::ErrorKind::InvalidInput.into());
    };
    let backup = sibling(dir, &name.to_string_lossy(), "backup");
    for file in [backup.as_path(), path] {
        match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_file_is_kept_and_the_last_good_copy_used() {
        let dir = std::env::temp_dir().join(format!("pulseforge-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        type Data = Vec<u32>;
        let load = || load_checked::<Data>(&dir, "history.json", "The battery history");
        assert_eq!(load(), (vec![], None));
        save(&dir, "history.json", b"[1,2,3]").unwrap();
        assert_eq!(load(), (vec![1, 2, 3], None));
        // Cut short, as after a power cut.
        std::fs::write(dir.join("history.json"), b"[1,2,").unwrap();
        let (v, note) = load();
        assert_eq!(v, vec![1, 2, 3]);
        assert!(note.unwrap().contains("history.damaged.json"));
        assert_eq!(super::load::<Data>(&dir, "history.json"), vec![1, 2, 3]);
        save(&dir, "history.json", b"[1,2,3,4]").unwrap();
        assert_eq!(load(), (vec![1, 2, 3, 4], None));
        assert_eq!(
            std::fs::read(dir.join("history.damaged.json")).unwrap(),
            b"[1,2,"
        );
        // Removing means removing: the copy must not bring it back.
        remove(&dir.join("history.json")).unwrap();
        assert_eq!(load(), (vec![], None));
        assert!(!dir.join("history.backup.json").exists());
        remove(&dir.join("history.json")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
