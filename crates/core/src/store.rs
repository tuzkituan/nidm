use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Where state and settings are kept.
#[derive(Debug, Clone)]
pub struct Paths {
    pub state: PathBuf,
    pub settings: PathBuf,
}

impl Paths {
    pub fn system() -> Self {
        let dirs = directories::ProjectDirs::from("", "", "nidm").expect("no home directory");
        Self {
            state: dirs.data_dir().join("downloads.json"),
            settings: dirs.config_dir().join("settings.json"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Schedule {
    pub enabled: bool,
    /// "HH:MM"
    pub start: String,
    pub stop: String,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            enabled: false,
            start: "01:00".into(),
            stop: "07:00".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub download_dir: PathBuf,
    /// Connections per download.
    pub connections: usize,
    pub max_concurrent: usize,
    /// KiB/s across all downloads, 0 for no limit.
    pub speed_limit_kib: u64,
    pub schedule: Schedule,
    pub watch_clipboard: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let download_dir = directories::UserDirs::new()
            .and_then(|d| d.download_dir().map(Path::to_path_buf))
            .or_else(|| directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            download_dir,
            connections: 8,
            max_concurrent: 3,
            speed_limit_kib: 0,
            schedule: Schedule::default(),
            watch_clipboard: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum Status {
    Queued,
    Running,
    Paused,
    Done,
    Failed(String),
}

/// A download as the browser extension, the CLI or the UI asks for it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AddRequest {
    pub url: String,
    /// Extra request headers such as Cookie, Referer and User-Agent.
    pub headers: Vec<(String, String)>,
    pub file_name: Option<String>,
}

/// Byte range `[start, end)`, downloaded up to `pos`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Segment {
    pub start: u64,
    pub end: u64,
    pub pos: u64,
}

impl Segment {
    pub fn remaining(&self) -> u64 {
        self.end.saturating_sub(self.pos)
    }
    pub fn done(&self) -> u64 {
        self.pos - self.start
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub id: u64,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub dir: PathBuf,
    pub file_name: String,
    /// The name was given by the caller, so the server's name is ignored.
    pub fixed_name: bool,
    pub probed: bool,
    pub size: Option<u64>,
    pub resumable: bool,
    pub validator: Option<String>,
    pub segments: Vec<Segment>,
    pub status: Status,
}

impl Record {
    pub fn path(&self) -> PathBuf {
        self.dir.join(&self.file_name)
    }
    pub fn part_path(&self) -> PathBuf {
        self.dir.join(format!("{}.part", self.file_name))
    }
}

pub fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Writes through a temporary file so a crash never leaves half a file.
pub fn save<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(tmp, path)?;
    Ok(())
}
