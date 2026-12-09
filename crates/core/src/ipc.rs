//! One running app per user: later `nidm <url>` calls and the browser's
//! native messaging host hand their requests to it over a local socket.

use std::io;

use anyhow::{Result, bail};
pub use interprocess::local_socket::tokio::Listener;
use interprocess::local_socket::tokio::{Stream, prelude::*};
use interprocess::local_socket::{GenericFilePath, GenericNamespaced, ListenerOptions, Name};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::store::AddRequest;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Message {
    Add(AddRequest),
    /// Bring the window to the front.
    Show,
}

fn name() -> io::Result<Name<'static>> {
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default();
    let sock = format!("nidm-{user}.sock");
    if GenericNamespaced::is_supported() {
        sock.to_ns_name::<GenericNamespaced>()
    } else {
        std::env::temp_dir().join(sock).to_fs_name::<GenericFilePath>()
    }
}

/// Sends `msg` to the running app. Fails when none is running.
pub async fn send(msg: &Message) -> Result<()> {
    let conn = Stream::connect(name()?).await?;
    let mut line = serde_json::to_string(msg)?;
    line.push('\n');
    (&conn).write_all(line.as_bytes()).await?;
    let mut reply = String::new();
    BufReader::new(&conn).read_line(&mut reply).await?;
    if reply.trim() != "ok" {
        bail!("the running nidm did not accept the request");
    }
    Ok(())
}

/// Claims the socket. Fails with `AddrInUse` while another app holds it.
pub fn listen() -> io::Result<Listener> {
    ListenerOptions::new().name(name()?).create_tokio()
}

/// Accepts messages until the listener fails, calling `handle` for each.
pub async fn serve(listener: Listener, handle: impl Fn(Message) + Send + Sync + Clone + 'static) {
    loop {
        let Ok(conn) = listener.accept().await else { continue };
        let handle = handle.clone();
        tokio::spawn(async move {
            let mut line = String::new();
            if BufReader::new(&conn).read_line(&mut line).await.is_err() {
                return;
            }
            let reply: &[u8] = match serde_json::from_str::<Message>(&line) {
                Ok(msg) => {
                    handle(msg);
                    b"ok\n"
                }
                Err(_) => b"bad request\n",
            };
            let _ = (&conn).write_all(reply).await;
        });
    }
}
