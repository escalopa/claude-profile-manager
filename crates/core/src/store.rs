//! JSON files under the tool's data dir, written atomically and serialized
//! across processes (the CLI and the UI may run at the same time).

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

use serde::{de::DeserializeOwned, Serialize};

use crate::error::{Error, IoContext, Result};

pub struct Store {
    dir: PathBuf,
}

/// Held while a read-modify-write is in progress. Dropping it releases the lock.
pub struct Lock(#[allow(dead_code)] File);

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Takes an exclusive, cross-process lock on the store.
    pub fn lock(&self) -> Result<Lock> {
        fs::create_dir_all(&self.dir).at(&self.dir)?;
        let path = self.path(".lock");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .at(&path)?;
        file.lock().at(&path)?;
        Ok(Lock(file))
    }

    /// Reads `name`, or returns `T::default()` if it does not exist yet.
    pub fn read<T: DeserializeOwned + Default>(&self, name: &str) -> Result<T> {
        let path = self.path(name);
        match fs::read(&path) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|source| Error::Json { path, source })
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(e).at(path),
        }
    }

    /// Writes `name` atomically: a temp file in the same dir, then rename.
    pub fn write<T: Serialize>(&self, name: &str, value: &T) -> Result<()> {
        fs::create_dir_all(&self.dir).at(&self.dir)?;
        let path = self.path(name);
        let tmp = self.path(&format!(".{name}.{}.tmp", std::process::id()));
        let mut bytes = serde_json::to_vec_pretty(value).expect("model types always serialize");
        bytes.push(b'\n');
        fs::write(&tmp, &bytes).at(&tmp)?;
        fs::rename(&tmp, &path).at(&path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Profile, Registry};

    #[test]
    fn missing_file_reads_default() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("nested"));
        let reg: Registry = store.read("profiles.json").unwrap();
        assert_eq!(reg.version, 1);
        assert!(reg.profiles.is_empty());
    }

    #[test]
    fn roundtrip_and_no_temp_left() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        let _lock = store.lock().unwrap();
        let mut reg = Registry::default();
        reg.profiles.push(Profile {
            slug: "work".into(),
            name: "Work".into(),
            color: None,
            created_at: chrono::Utc::now(),
            note: None,
            signed_in_at: None,
        });
        store.write("profiles.json", &reg).unwrap();
        let back: Registry = store.read("profiles.json").unwrap();
        assert_eq!(back.profiles, reg.profiles);
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn corrupt_file_is_an_error_not_data_loss() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        fs::write(store.path("profiles.json"), b"{not json").unwrap();
        let err = store.read::<Registry>("profiles.json").unwrap_err();
        assert!(matches!(err, Error::Json { .. }));
    }
}
