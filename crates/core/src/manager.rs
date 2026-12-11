use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use crate::download::{self, Job, Segments};
use crate::limit::Limiter;
use crate::probe::{probe, sanitize, url_name};
use crate::schedule::{in_window, parse_time};
use crate::store::{self, AddRequest, Paths, Record, Segment, Settings, Status};

const TICK: Duration = Duration::from_millis(500);
/// Speed is averaged over this many ticks.
const SAMPLES: usize = 6;

/// A download as the UI shows it.
#[derive(Debug, Clone)]
pub struct Item {
    pub id: u64,
    pub name: String,
    pub path: PathBuf,
    pub url: String,
    pub size: Option<u64>,
    pub done: u64,
    /// Bytes per second.
    pub speed: u64,
    pub status: Status,
    pub resumable: bool,
}

impl Item {
    /// Finished, but the file is no longer on disk.
    pub fn deleted(&self) -> bool {
        self.status == Status::Done && !self.path.exists()
    }
}

/// One part of a download and the connection fetching it.
#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    pub start: u64,
    pub end: u64,
    pub pos: u64,
    /// A connection is receiving this part right now.
    pub active: bool,
}

#[derive(Debug, Clone)]
pub enum Event {
    Finished { id: u64, name: String, path: PathBuf },
    Failed { id: u64, name: String, error: String },
}

/// Owns every download. Cheap to clone; needs a Tokio runtime.
#[derive(Clone)]
pub struct Manager {
    inner: Arc<Inner>,
}

struct Inner {
    paths: Paths,
    client: Client,
    limiter: Arc<Limiter>,
    events: broadcast::Sender<Event>,
    state: Mutex<State>,
}

struct State {
    settings: Settings,
    entries: Vec<Entry>,
    next_id: u64,
    schedule_open: bool,
}

struct Entry {
    rec: Record,
    segs: Arc<Mutex<Segments>>,
    task: Option<JoinHandle<()>>,
    samples: VecDeque<(Instant, u64)>,
    speed: u64,
}

impl Entry {
    fn done(&self) -> u64 {
        self.segs.lock().unwrap().list.iter().map(Segment::done).sum()
    }
    fn stop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    next_id: u64,
    downloads: Vec<Record>,
}

impl Manager {
    pub fn open(paths: Paths) -> Self {
        let settings: Settings = store::load(&paths.settings);
        let saved: Saved = store::load(&paths.state);
        let entries = saved
            .downloads
            .into_iter()
            .map(|mut rec| {
                if rec.status == Status::Running {
                    rec.status = Status::Paused;
                }
                let segs = Arc::new(Mutex::new(Segments::new(rec.segments.clone())));
                Entry {
                    rec,
                    segs,
                    task: None,
                    samples: VecDeque::new(),
                    speed: 0,
                }
            })
            .collect::<Vec<_>>();
        let next_id = entries
            .iter()
            .map(|e| e.rec.id + 1)
            .max()
            .unwrap_or(0)
            .max(saved.next_id);
        let client = Client::builder()
            .user_agent(concat!("nidm/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .build()
            .expect("building the HTTP client");
        let limiter = Arc::new(Limiter::new(settings.speed_limit_kib * 1024));
        let schedule_open = schedule_open(&settings);
        let inner = Arc::new(Inner {
            paths,
            client,
            limiter,
            events: broadcast::channel(64).0,
            state: Mutex::new(State {
                settings,
                entries,
                next_id,
                schedule_open,
            }),
        });
        tokio::spawn(tick_loop(Arc::downgrade(&inner)));
        let m = Self { inner };
        m.pump();
        m
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.inner.state.lock().unwrap()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.inner.events.subscribe()
    }

    pub fn settings(&self) -> Settings {
        self.lock().settings.clone()
    }

    pub fn set_settings(&self, settings: Settings) {
        self.inner.limiter.set_rate(settings.speed_limit_kib * 1024);
        if let Err(e) = store::save(&self.inner.paths.settings, &settings) {
            eprintln!("nidm: saving settings: {e:#}");
        }
        {
            let mut st = self.lock();
            st.settings = settings;
        }
        self.tick(0);
        self.pump();
    }

    /// False while the schedule is enabled and outside its window.
    pub fn schedule_open(&self) -> bool {
        self.lock().schedule_open
    }

    pub fn add(&self, req: AddRequest) -> u64 {
        let id = {
            let mut st = self.lock();
            let id = st.next_id;
            st.next_id += 1;
            let fixed_name = req.file_name.as_deref().is_some_and(|n| !n.trim().is_empty());
            let file_name = match &req.file_name {
                Some(n) if fixed_name => sanitize(n),
                _ => url_name(&req.url),
            };
            let rec = Record {
                id,
                url: req.url,
                headers: req.headers,
                dir: st.settings.download_dir.clone(),
                file_name,
                fixed_name,
                probed: false,
                size: None,
                resumable: false,
                validator: None,
                segments: Vec::new(),
                status: Status::Queued,
            };
            st.entries.push(Entry {
                rec,
                segs: Arc::new(Mutex::new(Segments::new(Vec::new()))),
                task: None,
                samples: VecDeque::new(),
                speed: 0,
            });
            self.persist(&st);
            id
        };
        self.pump();
        id
    }

    pub fn pause(&self, id: u64) {
        let mut st = self.lock();
        if let Some(e) = st.entries.iter_mut().find(|e| e.rec.id == id)
            && matches!(e.rec.status, Status::Running | Status::Queued)
        {
            e.stop();
            e.rec.status = Status::Paused;
            self.persist(&st);
        }
    }

    /// Queues a paused or failed download again.
    pub fn resume(&self, id: u64) {
        {
            let mut st = self.lock();
            if let Some(e) = st.entries.iter_mut().find(|e| e.rec.id == id)
                && matches!(e.rec.status, Status::Paused | Status::Failed(_))
            {
                e.rec.status = Status::Queued;
                self.persist(&st);
            }
        }
        self.pump();
    }

    pub fn pause_all(&self) {
        let ids: Vec<u64> = self.lock().entries.iter().map(|e| e.rec.id).collect();
        ids.into_iter().for_each(|id| self.pause(id));
    }

    pub fn resume_all(&self) {
        let ids: Vec<u64> = self.lock().entries.iter().map(|e| e.rec.id).collect();
        ids.into_iter().for_each(|id| self.resume(id));
    }

    /// Removes a download from the list; with `delete_files`, also its file.
    pub fn remove(&self, id: u64, delete_files: bool) {
        {
            let mut st = self.lock();
            let Some(idx) = st.entries.iter().position(|e| e.rec.id == id) else {
                return;
            };
            let mut e = st.entries.remove(idx);
            e.stop();
            let _ = fs::remove_file(e.rec.part_path());
            if delete_files {
                let _ = fs::remove_file(e.rec.path());
            }
            self.persist(&st);
        }
        self.pump();
    }

    pub fn snapshot(&self) -> Vec<Item> {
        self.lock()
            .entries
            .iter()
            .map(|e| Item {
                id: e.rec.id,
                name: e.rec.file_name.clone(),
                path: e.rec.path(),
                url: e.rec.url.clone(),
                size: e.rec.size,
                done: e.done(),
                speed: e.speed,
                status: e.rec.status.clone(),
                resumable: e.rec.resumable,
            })
            .collect()
    }

    /// The parts of a download in file order, for a per-connection view.
    pub fn connections(&self, id: u64) -> Vec<Connection> {
        let st = self.lock();
        let Some(e) = st.entries.iter().find(|e| e.rec.id == id) else {
            return Vec::new();
        };
        let running = e.rec.status == Status::Running;
        let segs = e.segs.lock().unwrap();
        let mut out: Vec<Connection> = segs
            .list
            .iter()
            .enumerate()
            .map(|(i, s)| Connection {
                start: s.start,
                end: s.end,
                pos: s.pos,
                active: running && s.remaining() > 0 && segs.owned.get(i).copied().unwrap_or(false),
            })
            .collect();
        out.sort_by_key(|c| c.start);
        out
    }

    /// Writes the download list now, e.g. before quitting.
    pub fn save(&self) {
        let st = self.lock();
        self.persist(&st);
    }

    fn persist(&self, st: &State) {
        let saved = Saved {
            next_id: st.next_id,
            downloads: st
                .entries
                .iter()
                .map(|e| Record {
                    segments: e.segs.lock().unwrap().list.clone(),
                    ..e.rec.clone()
                })
                .collect(),
        };
        if let Err(e) = store::save(&self.inner.paths.state, &saved) {
            eprintln!("nidm: saving downloads: {e:#}");
        }
    }

    /// Starts queued downloads while there is a free slot.
    fn pump(&self) {
        let mut st = self.lock();
        if !st.schedule_open {
            return;
        }
        let max = st.settings.max_concurrent.max(1);
        let mut running = st.entries.iter().filter(|e| e.rec.status == Status::Running).count();
        for e in st.entries.iter_mut() {
            if running >= max {
                break;
            }
            if e.rec.status != Status::Queued {
                continue;
            }
            running += 1;
            e.rec.status = Status::Running;
            e.samples.clear();
            let id = e.rec.id;
            let m = self.clone();
            // The state lock is held until the handle is stored, so `finish`
            // cannot run before that.
            e.task = Some(tokio::spawn(async move {
                let result = m.execute(id).await;
                m.finish(id, result);
            }));
        }
    }

    async fn execute(&self, id: u64) -> Result<PathBuf> {
        let (rec, segs, connections) = {
            let st = self.lock();
            let e = st
                .entries
                .iter()
                .find(|e| e.rec.id == id)
                .ok_or_else(|| anyhow!("removed"))?;
            (e.rec.clone(), e.segs.clone(), st.settings.connections)
        };
        let p = probe(&self.inner.client, &rec.url, &rec.headers).await?;
        let fresh = !rec.probed
            || !rec.resumable
            || !p.resumable
            || p.size != rec.size
            || p.validator != rec.validator
            || !rec.part_path().exists();

        let rec = if fresh {
            let mut st = self.lock();
            let taken: Vec<PathBuf> = st
                .entries
                .iter()
                .filter(|e| e.rec.id != id)
                .map(|e| e.rec.path())
                .collect();
            let e = st
                .entries
                .iter_mut()
                .find(|e| e.rec.id == id)
                .ok_or_else(|| anyhow!("removed"))?;
            if !e.rec.probed {
                let wanted = if e.rec.fixed_name {
                    e.rec.file_name.clone()
                } else {
                    p.file_name.clone()
                };
                e.rec.file_name = unique_name(&e.rec.dir, &wanted, &taken);
            }
            e.rec.probed = true;
            e.rec.size = p.size;
            e.rec.resumable = p.resumable;
            e.rec.validator = p.validator.clone();
            let end = p.size.unwrap_or(u64::MAX);
            *segs.lock().unwrap() = Segments::new(vec![Segment { start: 0, end, pos: 0 }]);
            let rec = e.rec.clone();
            self.persist(&st);
            rec
        } else {
            rec
        };

        let part = rec.part_path();
        fs::create_dir_all(&rec.dir).with_context(|| format!("creating {}", rec.dir.display()))?;
        let file = if fresh {
            let f = File::create(&part).with_context(|| format!("creating {}", part.display()))?;
            if let (true, Some(size)) = (rec.resumable, rec.size) {
                f.set_len(size).context("reserving disk space")?;
            }
            f
        } else {
            OpenOptions::new()
                .write(true)
                .open(&part)
                .with_context(|| format!("opening {}", part.display()))?
        };

        download::run(Job {
            client: self.inner.client.clone(),
            limiter: self.inner.limiter.clone(),
            url: p.url,
            headers: rec.headers.clone(),
            file: Arc::new(file),
            segments: segs,
            resumable: rec.resumable,
            connections,
        })
        .await?;

        let path = rec.path();
        fs::rename(&part, &path).with_context(|| format!("renaming to {}", path.display()))?;
        Ok(path)
    }

    fn finish(&self, id: u64, result: Result<PathBuf>) {
        let event = {
            let mut st = self.lock();
            let Some(e) = st.entries.iter_mut().find(|e| e.rec.id == id) else {
                return;
            };
            if e.rec.status != Status::Running {
                return;
            }
            e.task = None;
            e.speed = 0;
            let name = e.rec.file_name.clone();
            let event = match result {
                Ok(path) => {
                    e.rec.status = Status::Done;
                    if e.rec.size.is_none() {
                        e.rec.size = Some(e.done());
                    }
                    Event::Finished { id, name, path }
                }
                Err(err) => {
                    let error = format!("{err:#}");
                    e.rec.status = Status::Failed(error.clone());
                    Event::Failed { id, name, error }
                }
            };
            self.persist(&st);
            event
        };
        let _ = self.inner.events.send(event);
        self.pump();
    }

    /// Updates speeds, applies the schedule and saves progress.
    fn tick(&self, n: u64) {
        let opened = {
            let mut st = self.lock();
            let now = Instant::now();
            for e in st.entries.iter_mut() {
                if e.rec.status != Status::Running {
                    e.speed = 0;
                    e.samples.clear();
                    continue;
                }
                let done = e.done();
                e.samples.push_back((now, done));
                if e.samples.len() > SAMPLES {
                    e.samples.pop_front();
                }
                let (t0, d0) = e.samples[0];
                let dt = now.duration_since(t0).as_secs_f64();
                e.speed = if dt > 0.0 {
                    (done.saturating_sub(d0) as f64 / dt) as u64
                } else {
                    0
                };
            }
            let open = schedule_open(&st.settings);
            let changed = open != st.schedule_open;
            st.schedule_open = open;
            if changed && !open {
                // Back to the queue so they continue in the next window.
                for e in st.entries.iter_mut().filter(|e| e.rec.status == Status::Running) {
                    e.stop();
                    e.rec.status = Status::Queued;
                }
                self.persist(&st);
            } else if n.is_multiple_of(4) && st.entries.iter().any(|e| e.rec.status == Status::Running) {
                self.persist(&st);
            }
            changed && open
        };
        if opened {
            self.pump();
        }
    }
}

async fn tick_loop(inner: Weak<Inner>) {
    let mut interval = tokio::time::interval(TICK);
    for n in 1.. {
        interval.tick().await;
        let Some(inner) = inner.upgrade() else { return };
        Manager { inner }.tick(n);
    }
}

fn schedule_open(settings: &Settings) -> bool {
    let s = &settings.schedule;
    if !s.enabled {
        return true;
    }
    match (parse_time(&s.start), parse_time(&s.stop)) {
        (Some(start), Some(stop)) => in_window(chrono::Local::now().time(), start, stop),
        _ => true,
    }
}

/// `name`, or `name (1).ext`, `name (2).ext`... whichever is free on disk
/// and not used by another download.
fn unique_name(dir: &Path, name: &str, taken: &[PathBuf]) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    (0..)
        .map(|i| {
            if i == 0 {
                name.to_owned()
            } else {
                format!("{stem} ({i}){ext}")
            }
        })
        .find(|n| {
            let path = dir.join(n);
            !path.exists() && !dir.join(format!("{n}.part")).exists() && !taken.contains(&path)
        })
        .unwrap()
}
