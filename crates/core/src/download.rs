//! Fetches one file over several connections into a `.part` file.
//!
//! Every worker owns one segment. When a worker finishes, it takes an
//! unowned unfinished segment or splits the largest running one in half, so
//! all connections stay busy until the end. A fresh download starts as a
//! single segment and the workers split it as they start.

use std::fs::File;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use reqwest::{Client, StatusCode, header};
use tokio::task::JoinSet;

use crate::limit::Limiter;
use crate::probe::request;
use crate::store::Segment;

/// Segments smaller than twice this are not split further.
const MIN_SPLIT: u64 = 256 * 1024;
const RETRIES: u32 = 5;

pub struct Segments {
    pub list: Vec<Segment>,
    /// A worker is fetching this segment.
    pub owned: Vec<bool>,
}

impl Segments {
    pub fn new(list: Vec<Segment>) -> Self {
        let owned = vec![false; list.len()];
        Self { list, owned }
    }

    fn claim(&mut self) -> Option<usize> {
        self.owned.resize(self.list.len(), false);
        if let Some(i) = (0..self.list.len()).find(|&i| !self.owned[i] && self.list[i].remaining() > 0) {
            self.owned[i] = true;
            return Some(i);
        }
        let (i, rem) = (0..self.list.len())
            .filter(|&i| self.owned[i])
            .map(|i| (i, self.list[i].remaining()))
            .max_by_key(|&(_, r)| r)?;
        if rem < 2 * MIN_SPLIT {
            return None;
        }
        let s = &mut self.list[i];
        let mid = s.pos + rem / 2;
        let new = Segment {
            start: mid,
            end: s.end,
            pos: mid,
        };
        s.end = mid;
        self.list.push(new);
        self.owned.push(true);
        Some(self.list.len() - 1)
    }

    fn release_all(&mut self) {
        self.owned.iter_mut().for_each(|o| *o = false);
    }
}

pub struct Job {
    pub client: Client,
    pub limiter: Arc<Limiter>,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub file: Arc<File>,
    pub segments: Arc<Mutex<Segments>>,
    pub resumable: bool,
    pub connections: usize,
}

pub async fn run(job: Job) -> Result<()> {
    let job = Arc::new(job);
    job.segments.lock().unwrap().release_all();
    let workers = if job.resumable { job.connections.max(1) } else { 1 };
    let mut set = JoinSet::new();
    for _ in 0..workers {
        let job = job.clone();
        set.spawn(async move {
            loop {
                let Some(i) = job.segments.lock().unwrap().claim() else {
                    return Ok(());
                };
                fetch_segment(&job, i).await?;
            }
        });
    }
    while let Some(res) = set.join_next().await {
        if let Err(e) = res.map_err(anyhow::Error::from).and_then(|r| r) {
            set.abort_all();
            return Err(e);
        }
    }
    let segs = job.segments.lock().unwrap();
    if segs.list.iter().any(|s| s.remaining() > 0) {
        bail!("download ended before the file was complete");
    }
    job.file.sync_all().context("flushing the file")?;
    Ok(())
}

async fn fetch_segment(job: &Job, i: usize) -> Result<()> {
    let mut attempt = 0;
    loop {
        let before = job.segments.lock().unwrap().list[i].pos;
        match stream_segment(job, i).await {
            Ok(()) => return Ok(()),
            Err(_) if job.resumable && attempt < RETRIES => {
                let progressed = job.segments.lock().unwrap().list[i].pos > before;
                attempt = if progressed { 1 } else { attempt + 1 };
                tokio::time::sleep(Duration::from_secs(1 << (attempt - 1).min(4))).await;
            }
            Err(e) => return Err(e),
        }
    }
}

async fn stream_segment(job: &Job, i: usize) -> Result<()> {
    let (pos, end) = {
        let s = job.segments.lock().unwrap().list[i];
        (s.pos, s.end)
    };
    if pos >= end {
        return Ok(());
    }
    let mut req = request(&job.client, &job.url, &job.headers);
    if job.resumable {
        req = req.header(header::RANGE, format!("bytes={pos}-{}", end - 1));
    }
    let mut resp = req.send().await?.error_for_status()?;
    if job.resumable && resp.status() != StatusCode::PARTIAL_CONTENT {
        bail!("server ignored the range request ({})", resp.status());
    }
    while let Some(chunk) = resp.chunk().await? {
        job.limiter.acquire(chunk.len()).await;
        // Write while holding the lock so a split never lands inside bytes
        // that are still being written, and the saved position never runs
        // ahead of the data on disk.
        let mut segs = job.segments.lock().unwrap();
        let s = &mut segs.list[i];
        let n = (chunk.len() as u64).min(s.remaining()) as usize;
        write_at(&job.file, &chunk[..n], s.pos).context("writing to disk")?;
        s.pos += n as u64;
        if s.remaining() == 0 {
            return Ok(());
        }
    }
    let mut segs = job.segments.lock().unwrap();
    let s = &mut segs.list[i];
    if job.resumable {
        return Err(anyhow!("connection closed at byte {} of {}", s.pos, s.end));
    }
    if s.end != u64::MAX {
        bail!("connection closed at byte {} of {}", s.pos, s.end);
    }
    // Size unknown: the stream's end is the file's end.
    s.end = s.pos;
    Ok(())
}

#[cfg(unix)]
fn write_at(file: &File, buf: &[u8], offset: u64) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.write_all_at(buf, offset)
}

#[cfg(windows)]
fn write_at(file: &File, mut buf: &[u8], mut offset: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let n = file.seek_write(buf, offset)?;
        buf = &buf[n..];
        offset += n as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claim_splits_largest_owned_segment() {
        let mb = 1024 * 1024;
        let mut s = Segments::new(vec![Segment {
            start: 0,
            end: 8 * mb,
            pos: 0,
        }]);
        assert_eq!(s.claim(), Some(0));
        assert_eq!(s.claim(), Some(1));
        assert_eq!(s.list[0].end, 4 * mb);
        assert_eq!(
            s.list[1],
            Segment {
                start: 4 * mb,
                end: 8 * mb,
                pos: 4 * mb
            }
        );
        assert_eq!(s.claim(), Some(2));
        assert_eq!(s.list[1].end, 6 * mb);
        let covered: u64 = s.list.iter().map(|x| x.end - x.start).sum();
        assert_eq!(covered, 8 * mb);
    }

    #[test]
    fn claim_prefers_unowned_and_stops_on_small_segments() {
        let mut s = Segments::new(vec![
            Segment {
                start: 0,
                end: 100,
                pos: 100,
            },
            Segment {
                start: 100,
                end: 300_000,
                pos: 100,
            },
        ]);
        assert_eq!(s.claim(), Some(1));
        assert_eq!(s.claim(), None);
    }
}
