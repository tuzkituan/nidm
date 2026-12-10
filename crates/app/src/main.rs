// No console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod clipboard;
#[cfg(target_os = "linux")]
mod details;
mod fmt;
#[cfg(target_os = "linux")]
mod gtk_ui;
mod icon;
#[cfg(not(target_os = "linux"))]
mod slint_ui;
mod tray;

use std::path::Path;

use anyhow::Result;
use nidm_core::ipc::{self, Message};
use nidm_core::{AddRequest, Event, Manager, Paths};

fn main() -> Result<()> {
    let urls: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with('-')).collect();
    // Started on login: stay in the tray.
    let hidden = std::env::args().any(|a| a == autostart::HIDDEN);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()?;
    let _guard = rt.enter();

    let listener = match ipc::listen() {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            // Already running: hand over and leave.
            return rt.block_on(async {
                if urls.is_empty() && !hidden {
                    ipc::send(&Message::Show).await?;
                }
                for url in urls {
                    ipc::send(&Message::Add(AddRequest {
                        url,
                        ..Default::default()
                    }))
                    .await?;
                }
                Ok(())
            });
        }
        Err(e) => return Err(e.into()),
    };

    let manager = Manager::open(Paths::system());
    for url in urls {
        manager.add(AddRequest {
            url,
            ..Default::default()
        });
    }
    rt.spawn(notify_events(manager.clone()));

    #[cfg(target_os = "linux")]
    gtk_ui::run(manager.clone(), listener, hidden);
    #[cfg(not(target_os = "linux"))]
    slint_ui::run(manager.clone(), listener, hidden)?;

    manager.save();
    Ok(())
}

async fn notify_events(manager: Manager) {
    let mut rx = manager.subscribe();
    loop {
        let (summary, body) = match rx.recv().await {
            Ok(Event::Finished { name, .. }) => ("Download complete", name),
            Ok(Event::Failed { name, error, .. }) => ("Download failed", format!("{name}: {error}")),
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(_) => return,
        };
        // show() blocks on D-Bus.
        std::thread::spawn(move || {
            let _ = notify_rust::Notification::new()
                .appname("NIDM")
                .summary(summary)
                .body(&body)
                .icon("folder-download")
                .show();
        });
    }
}

pub fn open_path(path: &Path) {
    #[cfg(target_os = "linux")]
    let cmd = "xdg-open";
    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(target_os = "windows")]
    let cmd = "explorer";
    if let Err(e) = std::process::Command::new(cmd).arg(path).spawn() {
        eprintln!("nidm: opening {}: {e}", path.display());
    }
}
