// No console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clipboard;
mod fmt;
mod icon;
mod tray;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use anyhow::Result;
use nidm_core::ipc::{self, Message};
use nidm_core::schedule::parse_time;
use nidm_core::{AddRequest, Event, Item, Manager, Paths, Status};
use slint::{ComponentHandle, Model, SharedString, Timer, TimerMode, VecModel, Weak};

slint::include_modules!();

fn main() -> Result<()> {
    let urls: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with('-')).collect();
    let rt = tokio::runtime::Runtime::new()?;
    let _guard = rt.enter();

    let listener = match ipc::listen() {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            // Already running: hand over and leave.
            return rt.block_on(async {
                if urls.is_empty() {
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

    let window = MainWindow::new()?;
    window.set_app_icon(slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
        &icon::rgba(64),
        64,
        64,
    )));
    let model = Rc::new(VecModel::<Row>::default());
    window.set_rows(model.clone().into());
    wire_callbacks(&window, &manager);

    rt.spawn(ipc::serve(listener, {
        let manager = manager.clone();
        let weak = window.as_weak();
        move |msg| {
            if let Message::Add(req) = msg {
                manager.add(req);
            }
            show(&weak);
        }
    }));
    rt.spawn(notify_events(manager.clone()));

    // Refresh the list a few times a second.
    let refresh = Timer::default();
    refresh.start(TimerMode::Repeated, Duration::from_millis(300), {
        let (manager, weak, model) = (manager.clone(), window.as_weak(), model.clone());
        move || {
            if let Some(w) = weak.upgrade() {
                refresh_rows(&w, &manager, &model);
            }
        }
    });
    refresh_rows(&window, &manager, &model);

    let watcher = RefCell::new(clipboard::Watcher::new());
    let clip_timer = Timer::default();
    clip_timer.start(TimerMode::Repeated, Duration::from_secs(1), {
        let (manager, weak) = (manager.clone(), window.as_weak());
        move || {
            let Some(url) = watcher.borrow_mut().poll() else { return };
            let Some(w) = weak.upgrade() else { return };
            let known = manager.snapshot().iter().any(|i| i.url == url);
            if manager.settings().watch_clipboard && !known {
                w.set_offer_url(url.into());
                let _ = w.show();
            }
        }
    });

    let tray = tray::Tray::new()
        .map_err(|e| eprintln!("nidm: no tray icon: {e:#}"))
        .ok();
    let tray_timer = Timer::default();
    if let Some(tray) = tray {
        let (manager, weak) = (manager.clone(), window.as_weak());
        tray_timer.start(TimerMode::Repeated, Duration::from_millis(200), move || {
            while let Some(action) = tray.poll() {
                match action {
                    tray::Action::Show => show(&weak),
                    tray::Action::ResumeAll => manager.resume_all(),
                    tray::Action::PauseAll => manager.pause_all(),
                    tray::Action::Quit => {
                        let _ = slint::quit_event_loop();
                    }
                }
            }
        });
    }

    // Closing the window hides it; the app keeps downloading until Quit.
    window.show()?;
    slint::run_event_loop_until_quit()?;
    manager.save();
    Ok(())
}

fn wire_callbacks(w: &MainWindow, manager: &Manager) {
    let m = manager.clone();
    w.on_add(move |url, name| {
        let url = url.trim();
        if !url.is_empty() {
            let name = name.trim();
            m.add(AddRequest {
                url: url.to_owned(),
                file_name: (!name.is_empty()).then(|| name.to_owned()),
                ..Default::default()
            });
        }
    });
    let m = manager.clone();
    w.on_pause(move |id| m.pause(id as u64));
    let m = manager.clone();
    w.on_resume(move |id| m.resume(id as u64));
    let m = manager.clone();
    w.on_remove(move |id, delete| m.remove(id as u64, delete));
    let m = manager.clone();
    w.on_pause_all(move || m.pause_all());
    let m = manager.clone();
    w.on_resume_all(move || m.resume_all());
    let m = manager.clone();
    w.on_open_file(move |id| {
        if let Some(it) = m.snapshot().into_iter().find(|i| i.id == id as u64) {
            open_path(&it.path);
        }
    });
    let m = manager.clone();
    w.on_open_folder(move |id| {
        if let Some(dir) = m
            .snapshot()
            .into_iter()
            .find(|i| i.id == id as u64)
            .and_then(|i| i.path.parent().map(Path::to_path_buf))
        {
            open_path(&dir);
        }
    });

    let (m, weak) = (manager.clone(), w.as_weak());
    w.on_accept_offer(move || {
        let Some(w) = weak.upgrade() else { return };
        m.add(AddRequest {
            url: w.get_offer_url().into(),
            ..Default::default()
        });
        w.set_offer_url(SharedString::new());
    });

    let (m, weak) = (manager.clone(), w.as_weak());
    w.on_open_settings(move || {
        let Some(w) = weak.upgrade() else { return };
        let s = m.settings();
        w.set_s_dir(s.download_dir.display().to_string().into());
        w.set_s_connections(s.connections as i32);
        w.set_s_max(s.max_concurrent as i32);
        w.set_s_limit(s.speed_limit_kib as i32);
        w.set_s_schedule(s.schedule.enabled);
        w.set_s_start(s.schedule.start.into());
        w.set_s_stop(s.schedule.stop.into());
        w.set_s_clipboard(s.watch_clipboard);
        w.set_s_error(SharedString::new());
        w.set_settings_open(true);
    });

    let (m, weak) = (manager.clone(), w.as_weak());
    w.on_save_settings(move || {
        let Some(w) = weak.upgrade() else { return };
        let (start, stop) = (w.get_s_start().trim().to_owned(), w.get_s_stop().trim().to_owned());
        let dir = w.get_s_dir().trim().to_owned();
        let error = if dir.is_empty() {
            "Choose a download folder."
        } else if w.get_s_schedule() && (parse_time(&start).is_none() || parse_time(&stop).is_none()) {
            "Times must look like 01:30."
        } else {
            ""
        };
        if !error.is_empty() {
            w.set_s_error(error.into());
            return;
        }
        let mut s = m.settings();
        s.download_dir = dir.into();
        s.connections = w.get_s_connections().max(1) as usize;
        s.max_concurrent = w.get_s_max().max(1) as usize;
        s.speed_limit_kib = w.get_s_limit().max(0) as u64;
        s.schedule.enabled = w.get_s_schedule();
        s.schedule.start = start;
        s.schedule.stop = stop;
        s.watch_clipboard = w.get_s_clipboard();
        m.set_settings(s);
        w.set_settings_open(false);
    });
}

fn refresh_rows(w: &MainWindow, manager: &Manager, model: &VecModel<Row>) {
    let items = manager.snapshot();
    let open = manager.schedule_open();
    let rows: Vec<Row> = items.iter().map(|it| row(it, open)).collect();
    if model.row_count() == rows.len() {
        for (i, r) in rows.into_iter().enumerate() {
            if model.row_data(i).as_ref() != Some(&r) {
                model.set_row_data(i, r);
            }
        }
    } else {
        model.set_vec(rows);
    }

    let running: Vec<&Item> = items.iter().filter(|i| i.status == Status::Running).collect();
    let mut footer = if running.is_empty() {
        format!("{} downloads", items.len())
    } else {
        let speed: u64 = running.iter().map(|i| i.speed).sum();
        format!("{} downloading at {}/s", running.len(), fmt::bytes(speed))
    };
    if !open {
        footer += &format!(", waiting for the schedule ({})", manager.settings().schedule.start);
    }
    w.set_footer(footer.into());
}

fn row(it: &Item, schedule_open: bool) -> Row {
    let done = it.status == Status::Done;
    let (progress, percent) = match it.size {
        Some(size) if size > 0 => (it.done as f32 / size as f32, format!("{}%", it.done * 100 / size)),
        _ => (if done { 1.0 } else { 0.0 }, String::new()),
    };
    let size = match it.size {
        Some(size) if done => fmt::bytes(size),
        Some(size) => format!("{} / {}", fmt::bytes(it.done), fmt::bytes(size)),
        None if it.done > 0 => fmt::bytes(it.done),
        None => String::new(),
    };
    let running = it.status == Status::Running;
    let speed = if running && it.speed > 0 {
        format!("{}/s", fmt::bytes(it.speed))
    } else {
        String::new()
    };
    let eta = match it.size {
        Some(size) if running && it.speed > 0 => fmt::duration(size.saturating_sub(it.done) / it.speed),
        _ => String::new(),
    };
    let (status, state, detail) = match &it.status {
        Status::Queued if schedule_open => ("Queued", 0, String::new()),
        Status::Queued => ("Scheduled", 0, String::new()),
        Status::Running if it.done == 0 => ("Connecting", 1, String::new()),
        Status::Running => ("Downloading", 1, String::new()),
        Status::Paused => ("Paused", 2, String::new()),
        Status::Done => ("Complete", 3, String::new()),
        Status::Failed(e) => ("Error", 4, e.clone()),
    };
    Row {
        id: it.id as i32,
        name: it.name.as_str().into(),
        size: size.into(),
        progress,
        percent: percent.into(),
        speed: speed.into(),
        eta: eta.into(),
        status: status.into(),
        state,
        detail: detail.into(),
    }
}

fn show(weak: &Weak<MainWindow>) {
    let _ = weak.upgrade_in_event_loop(|w| {
        let _ = w.show();
    });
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
                .appname("nidm")
                .summary(summary)
                .body(&body)
                .icon("folder-download")
                .show();
        });
    }
}

fn open_path(path: &Path) {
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
