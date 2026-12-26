//! Free mode: a folder the user already syncs between computers (iCloud Drive, Dropbox,
//! Syncthing…).
//!
//! ```text
//! <folder>/keyfile.json          master key wrapped by the recovery phrase
//! <folder>/devices/<device>.log  one line per batch: "<seq> <base64>\n"
//! ```
//!
//! Each device only ever appends to its own file, so two computers never write the same file and
//! the sync services never make "conflicted copies". A line still being copied by the sync service
//! has no final newline yet and is left for the next read; a gap in the numbering stops the reading
//! of that device until the missing lines arrive.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::STANDARD as B64, Engine};

use super::{valid_device_id, Cursor, Envelope, Reading, Transport};
use crate::crypto::KeyFile;
use crate::{SyncError, SyncResult};

pub const FOLDER_SCOPE: &str = "folder";

pub struct FolderTransport {
    root: PathBuf,
}

impl FolderTransport {
    pub fn new(root: impl Into<PathBuf>) -> SyncResult<Self> {
        let root = root.into();
        fs::create_dir_all(root.join("devices"))?;
        Ok(FolderTransport { root })
    }

    fn log_path(&self, device: &str) -> SyncResult<PathBuf> {
        if !valid_device_id(device) {
            return Err(SyncError::Invalid(format!("device id {device:?}")));
        }
        Ok(self.root.join("devices").join(format!("{device}.log")))
    }

    /// Complete lines of one log, in order, stopping at the first malformed line or gap.
    fn read_log(path: &Path, device: &str) -> SyncResult<Vec<Envelope>> {
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e.into()),
        };
        let complete = match text.rfind('\n') {
            Some(i) => &text[..=i],
            None => return Ok(vec![]),
        };
        let mut out = Vec::new();
        for line in complete.lines() {
            let Some((seq, data)) = line.split_once(' ') else {
                break;
            };
            let (Ok(seq), Ok(sealed)) = (seq.parse::<u64>(), B64.decode(data)) else {
                break;
            };
            if seq != out.len() as u64 {
                break;
            }
            out.push(Envelope {
                device: device.to_string(),
                seq,
                sealed,
            });
        }
        Ok(out)
    }
}

impl Transport for FolderTransport {
    fn scope(&self) -> String {
        FOLDER_SCOPE.to_string()
    }

    fn key_file(&self) -> SyncResult<Option<KeyFile>> {
        match fs::read(self.root.join("keyfile.json")) {
            Ok(b) => Ok(Some(serde_json::from_slice(&b)?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn put_key_file(&mut self, kf: &KeyFile) -> SyncResult<()> {
        let tmp = self.root.join("keyfile.json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(kf)?)?;
        fs::rename(tmp, self.root.join("keyfile.json"))?;
        Ok(())
    }

    fn next_seq(&self, device: &str) -> SyncResult<u64> {
        Ok(Self::read_log(&self.log_path(device)?, device)?.len() as u64)
    }

    fn append(&mut self, env: &Envelope) -> SyncResult<()> {
        let path = self.log_path(&env.device)?;
        if env.seq != self.next_seq(&env.device)? {
            return Err(SyncError::Invalid(format!(
                "out of order batch {} for {}",
                env.seq, env.device
            )));
        }
        let mut f = OpenOptions::new().create(true).append(true).open(path)?;
        f.write_all(format!("{} {}\n", env.seq, B64.encode(&env.sealed)).as_bytes())?;
        f.sync_all()?;
        Ok(())
    }

    fn read_since(&self, cursor: &Cursor) -> SyncResult<Reading> {
        let mut out = Vec::new();
        for entry in fs::read_dir(self.root.join("devices"))? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            let Some(device) = name.strip_suffix(".log") else {
                continue;
            };
            if !valid_device_id(device) {
                continue;
            }
            let from = cursor.get(device).copied().unwrap_or(0);
            out.extend(
                Self::read_log(&self.log_path(device)?, device)?
                    .into_iter()
                    .filter(|e| e.seq >= from),
            );
        }
        out.sort_by(|a, b| (&a.device, a.seq).cmp(&(&b.device, b.seq)));
        Ok(Reading {
            batches: out,
            generation: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{KdfParams, Key};

    fn env(device: &str, seq: u64, b: &[u8]) -> Envelope {
        Envelope {
            device: device.into(),
            seq,
            sealed: b.to_vec(),
        }
    }

    #[test]
    fn appends_and_reads_back_per_device_from_the_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = FolderTransport::new(dir.path()).unwrap();
        t.append(&env("a", 0, b"a0")).unwrap();
        t.append(&env("a", 1, b"a1")).unwrap();
        t.append(&env("b", 0, b"b0")).unwrap();
        assert_eq!(t.next_seq("a").unwrap(), 2);
        assert!(t.append(&env("a", 5, b"x")).is_err());

        let all = t.read_since(&Cursor::new()).unwrap().batches;
        assert_eq!(
            all,
            vec![env("a", 0, b"a0"), env("a", 1, b"a1"), env("b", 0, b"b0")]
        );
        let cursor = Cursor::from([("a".to_string(), 1)]);
        assert_eq!(
            t.read_since(&cursor).unwrap().batches,
            vec![env("a", 1, b"a1"), env("b", 0, b"b0")]
        );
    }

    #[test]
    fn ignores_a_line_still_being_copied_and_stops_at_gaps() {
        let dir = tempfile::tempdir().unwrap();
        let t = FolderTransport::new(dir.path()).unwrap();
        let log = dir.path().join("devices/c.log");
        fs::write(
            &log,
            format!("0 {}\n2 {}\n", B64.encode("c0"), B64.encode("c2")),
        )
        .unwrap();
        assert_eq!(
            t.read_since(&Cursor::new()).unwrap().batches,
            vec![env("c", 0, b"c0")]
        );
        fs::write(
            &log,
            format!("0 {}\n1 {}", B64.encode("c0"), B64.encode("c1")),
        )
        .unwrap();
        assert_eq!(
            t.read_since(&Cursor::new()).unwrap().batches,
            vec![env("c", 0, b"c0")]
        );
    }

    #[test]
    fn skips_files_that_are_not_device_logs() {
        let dir = tempfile::tempdir().unwrap();
        let t = FolderTransport::new(dir.path()).unwrap();
        fs::write(
            dir.path().join("devices/a (conflicted copy).log"),
            "0 eA==\n",
        )
        .unwrap();
        fs::write(dir.path().join("devices/.DS_Store"), "x").unwrap();
        assert!(t.read_since(&Cursor::new()).unwrap().batches.is_empty());
        assert!(t.next_seq("../evil").is_err());
    }

    #[test]
    fn stores_the_key_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = FolderTransport::new(dir.path()).unwrap();
        assert!(t.key_file().unwrap().is_none());
        let kf = KeyFile::wrap(
            &Key::random().unwrap(),
            "frase de recuperacao longa",
            KdfParams::insecure_for_tests(),
        )
        .unwrap();
        t.put_key_file(&kf).unwrap();
        assert_eq!(t.key_file().unwrap(), Some(kf));
    }
}
