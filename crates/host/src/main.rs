//! Native messaging host: the browser extension sends one download per
//! message and this forwards it to the running nidm, starting it if needed.
//!
//! Wire format (Chrome and Firefox): 4-byte native-endian length, then JSON.

use std::io::{self, Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use nidm_core::AddRequest;
use nidm_core::ipc::{self, Message};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Download {
    url: String,
    filename: Option<String>,
    referrer: Option<String>,
    cookies: Option<String>,
    user_agent: Option<String>,
}

fn main() {
    let reply = match run() {
        Ok(()) => json!({ "ok": true }),
        Err(e) => json!({ "ok": false, "error": format!("{e:#}") }),
    };
    let _ = write_message(&reply);
}

fn run() -> Result<()> {
    let d: Download = serde_json::from_slice(&read_message()?).context("bad message")?;
    if !(d.url.starts_with("http://") || d.url.starts_with("https://")) {
        bail!("only http and https links are supported");
    }
    let headers = [
        ("Cookie", d.cookies),
        ("Referer", d.referrer),
        ("User-Agent", d.user_agent),
    ]
    .into_iter()
    .filter_map(|(k, v)| v.filter(|v| !v.is_empty()).map(|v| (k.to_owned(), v)))
    .collect();
    let file_name = d.filename.and_then(|f| {
        // Browsers may send a full path; only the name matters.
        let name = f.rsplit(['/', '\\']).next().unwrap_or("").to_owned();
        (!name.is_empty()).then_some(name)
    });
    let msg = Message::Add(AddRequest {
        url: d.url,
        headers,
        file_name,
    });

    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    rt.block_on(async {
        if ipc::send(&msg).await.is_ok() {
            return Ok(());
        }
        launch_app()?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            tokio::time::sleep(Duration::from_millis(200)).await;
            match ipc::send(&msg).await {
                Ok(()) => return Ok(()),
                Err(e) if Instant::now() > deadline => return Err(e.context("nidm did not start")),
                Err(_) => {}
            }
        }
    })
}

/// Starts `nidm` from next to this binary, or from PATH.
fn launch_app() -> Result<()> {
    let exe = format!("nidm{}", std::env::consts::EXE_SUFFIX);
    let sibling = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(&exe)));
    let program = sibling
        .filter(|p| p.exists())
        .map(Into::into)
        .unwrap_or_else(|| exe.into());
    let mut cmd = Command::new::<std::ffi::OsString>(program);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // Its own process group, so the browser closing this host leaves it running.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    cmd.spawn().context("starting nidm")?;
    Ok(())
}

fn read_message() -> Result<Vec<u8>> {
    let mut stdin = io::stdin().lock();
    let mut len = [0u8; 4];
    stdin.read_exact(&mut len)?;
    let len = u32::from_ne_bytes(len) as usize;
    if len > 1024 * 1024 {
        bail!("message too large");
    }
    let mut buf = vec![0; len];
    stdin.read_exact(&mut buf)?;
    Ok(buf)
}

fn write_message(value: &serde_json::Value) -> io::Result<()> {
    let body = serde_json::to_vec(value)?;
    let mut out = io::stdout().lock();
    out.write_all(&(body.len() as u32).to_ne_bytes())?;
    out.write_all(&body)?;
    out.flush()
}
