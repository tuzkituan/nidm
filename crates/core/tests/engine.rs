//! End-to-end tests against a local HTTP server.

use std::convert::Infallible;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use nidm_core::{AddRequest, Item, Manager, Paths, Settings, Status};

const CHUNK: usize = 16 * 1024;

struct Server {
    data: Mutex<(Bytes, String)>,
    /// Start offsets of every ranged request, the 0-0 probe included.
    starts: Mutex<Vec<u64>>,
}

fn content(len: usize, seed: u64) -> Bytes {
    let mut x = seed | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect::<Vec<_>>()
        .into()
}

fn chunks(bytes: Bytes, delay: Duration) -> Body {
    let stream = futures_util::stream::unfold(bytes, move |rest| async move {
        if rest.is_empty() {
            return None;
        }
        tokio::time::sleep(delay).await;
        let mut rest = rest;
        let chunk = rest.split_to(CHUNK.min(rest.len()));
        Some((Ok::<_, Infallible>(chunk), rest))
    });
    Body::from_stream(stream)
}

fn ranged(s: &Server, headers: &HeaderMap, delay: Duration) -> Response {
    let (data, etag) = s.data.lock().unwrap().clone();
    let len = data.len() as u64;
    let range = headers.get(header::RANGE).and_then(|v| {
        let (a, b) = v.to_str().ok()?.strip_prefix("bytes=")?.split_once('-')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?.min(len - 1)))
    });
    let builder = Response::builder()
        .header(header::ETAG, etag)
        .header(header::ACCEPT_RANGES, "bytes");
    match range {
        Some((a, b)) => {
            s.starts.lock().unwrap().push(a);
            builder
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_RANGE, format!("bytes {a}-{b}/{len}"))
                .header(header::CONTENT_LENGTH, b - a + 1)
                .body(chunks(data.slice(a as usize..=b as usize), delay))
                .unwrap()
        }
        None => builder
            .header(header::CONTENT_LENGTH, len)
            .body(chunks(data, delay))
            .unwrap(),
    }
}

async fn serve(data: Bytes) -> (String, Arc<Server>) {
    let s = Arc::new(Server {
        data: Mutex::new((data, "\"v1\"".into())),
        starts: Mutex::new(Vec::new()),
    });
    let app = Router::new()
        .route(
            "/file.bin",
            get(|State(s): State<Arc<Server>>, h: HeaderMap| async move { ranged(&s, &h, Duration::from_millis(1)) }),
        )
        .route(
            "/slow.bin",
            get(|State(s): State<Arc<Server>>, h: HeaderMap| async move { ranged(&s, &h, Duration::from_millis(40)) }),
        )
        // No range support and no Content-Length: size unknown until the end.
        .route(
            "/stream.bin",
            get(|State(s): State<Arc<Server>>| async move {
                let data = s.data.lock().unwrap().0.clone();
                Response::new(chunks(data, Duration::from_millis(1)))
            }),
        )
        .route(
            "/cookie.bin",
            get(|State(s): State<Arc<Server>>, h: HeaderMap| async move {
                if h.get(header::COOKIE).and_then(|v| v.to_str().ok()) != Some("session=abc") {
                    return Response::builder()
                        .status(StatusCode::FORBIDDEN)
                        .body(Body::empty())
                        .unwrap();
                }
                ranged(&s, &h, Duration::ZERO)
            }),
        )
        .with_state(s.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, s)
}

fn manager(dir: &Path, tweak: impl FnOnce(&mut Settings)) -> Manager {
    let m = Manager::open(Paths {
        state: dir.join("state.json"),
        settings: dir.join("settings.json"),
    });
    let mut s = Settings {
        download_dir: dir.join("dl"),
        ..Settings::default()
    };
    tweak(&mut s);
    m.set_settings(s);
    m
}

fn item(m: &Manager, id: u64) -> Item {
    m.snapshot().into_iter().find(|i| i.id == id).unwrap()
}

async fn wait_for(m: &Manager, id: u64, secs: u64, done: impl Fn(&Item) -> bool) -> Item {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        let it = item(m, id);
        if let Status::Failed(e) = &it.status {
            panic!("download failed: {e}");
        }
        if done(&it) {
            return it;
        }
        assert!(Instant::now() < deadline, "timed out: {it:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn finished(m: &Manager, id: u64) -> Item {
    wait_for(m, id, 30, |i| i.status == Status::Done).await
}

fn add(m: &Manager, url: String) -> u64 {
    m.add(AddRequest {
        url,
        ..AddRequest::default()
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn segmented_download_matches_source() {
    let data = content(5 * 1024 * 1024 + 123, 1);
    let (base, server) = serve(data.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path(), |_| {});
    let id = add(&m, format!("{base}/file.bin"));
    let it = finished(&m, id).await;

    assert_eq!(it.name, "file.bin");
    assert_eq!(it.size, Some(data.len() as u64));
    assert_eq!(std::fs::read(&it.path).unwrap(), data);
    assert!(!dir.path().join("dl/file.bin.part").exists());
    let starts = server.starts.lock().unwrap().clone();
    assert!(
        starts.iter().filter(|&&s| s > 0).count() >= 4,
        "expected several connections: {starts:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unknown_size_without_ranges() {
    let data = content(700_000, 2);
    let (base, _) = serve(data.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path(), |_| {});
    let id = add(&m, format!("{base}/stream.bin"));
    let it = finished(&m, id).await;
    assert!(!it.resumable);
    assert_eq!(it.size, Some(data.len() as u64));
    assert_eq!(std::fs::read(&it.path).unwrap(), data);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pause_quit_and_resume_after_restart() {
    let data = content(3 * 1024 * 1024, 3);
    let (base, server) = serve(data.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    let id = {
        let m = manager(dir.path(), |s| s.connections = 4);
        let id = add(&m, format!("{base}/slow.bin"));
        wait_for(&m, id, 20, |i| i.done > 1024 * 1024).await;
        m.pause(id);
        m.save();
        assert_eq!(item(&m, id).status, Status::Paused);
        id
    };
    // A new manager stands in for the app restarting.
    server.starts.lock().unwrap().clear();
    let m = Manager::open(Paths {
        state: dir.path().join("state.json"),
        settings: dir.path().join("settings.json"),
    });
    let it = item(&m, id);
    assert_eq!(it.status, Status::Paused);
    assert!(it.done > 1024 * 1024);
    m.resume(id);
    let it = finished(&m, id).await;
    assert_eq!(std::fs::read(&it.path).unwrap(), data);
    let starts = server.starts.lock().unwrap().clone();
    assert!(
        !starts.iter().any(|&s| s > 0 && s < 4096),
        "re-downloaded the start: {starts:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn changed_file_restarts_from_zero() {
    let (base, server) = serve(content(3 * 1024 * 1024, 4)).await;
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path(), |s| s.connections = 4);
    let id = add(&m, format!("{base}/slow.bin"));
    wait_for(&m, id, 20, |i| i.done > 512 * 1024).await;
    m.pause(id);

    let new = content(2 * 1024 * 1024, 5);
    *server.data.lock().unwrap() = (new.clone(), "\"v2\"".into());
    m.resume(id);
    let it = finished(&m, id).await;
    assert_eq!(it.size, Some(new.len() as u64));
    assert_eq!(std::fs::read(&it.path).unwrap(), new);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn speed_limit_holds() {
    let data = content(3 * 1024 * 1024, 6);
    let (base, _) = serve(data.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path(), |s| s.speed_limit_kib = 1024);
    let t = Instant::now();
    let id = add(&m, format!("{base}/file.bin"));
    finished(&m, id).await;
    let secs = t.elapsed().as_secs_f64();
    // 3 MiB at 1 MiB/s.
    assert!((2.7..3.6).contains(&secs), "took {secs:.2}s");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn queue_respects_max_concurrent() {
    let (base, _) = serve(content(1024 * 1024, 7)).await;
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path(), |s| {
        s.max_concurrent = 1;
        s.connections = 2;
    });
    let ids: Vec<u64> = (0..3).map(|_| add(&m, format!("{base}/slow.bin"))).collect();
    let mut max_seen = 0;
    while !ids.iter().all(|&id| item(&m, id).status == Status::Done) {
        let running = m.snapshot().iter().filter(|i| i.status == Status::Running).count();
        max_seen = max_seen.max(running);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(max_seen, 1);
    let mut names: Vec<String> = ids.iter().map(|&id| item(&m, id).name).collect();
    names.sort();
    assert_eq!(names, ["slow (1).bin", "slow (2).bin", "slow.bin"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sends_browser_headers() {
    let data = content(300_000, 8);
    let (base, _) = serve(data.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    let m = manager(dir.path(), |_| {});
    let id = m.add(AddRequest {
        url: format!("{base}/cookie.bin"),
        headers: vec![("Cookie".into(), "session=abc".into())],
        file_name: Some("named.dat".into()),
    });
    let it = finished(&m, id).await;
    assert_eq!(it.name, "named.dat");
    assert_eq!(std::fs::read(&it.path).unwrap(), data);
}
