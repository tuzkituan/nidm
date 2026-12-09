//! Details of one download: status, a map of the file's parts and the
//! connections fetching them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use nidm_core::{Connection, Item, Manager, Status};

use crate::fmt;

pub fn show(parent: &impl IsA<gtk::Widget>, manager: Manager, id: u64) {
    let Some(item) = manager.snapshot().into_iter().find(|i| i.id == id) else {
        return;
    };

    let value = |title: &str| {
        let label = gtk::Label::builder().css_classes(["dim-label", "numeric"]).build();
        let row = adw::ActionRow::builder().title(title).build();
        row.add_suffix(&label);
        (row, label)
    };
    let address = adw::ActionRow::builder()
        .title("Address")
        .subtitle(glib::markup_escape_text(&item.url).as_str())
        .subtitle_selectable(true)
        .css_classes(["property"])
        .build();
    let (status_row, status) = value("Status");
    let (size_row, size) = value("File Size");
    let (done_row, done) = value("Downloaded");
    let (speed_row, speed) = value("Speed");
    let (eta_row, eta) = value("Time Left");
    let (resume_row, resume) = value("Resumable");
    let info = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    for row in [
        &address,
        &status_row,
        &size_row,
        &done_row,
        &speed_row,
        &eta_row,
        &resume_row,
    ] {
        info.append(row);
    }

    // The whole file left to right: downloaded bytes filled in, with a mark
    // where each active connection is writing.
    let parts: Rc<RefCell<(Vec<Connection>, Option<u64>)>> = Rc::default();
    let map = gtk::DrawingArea::builder().content_height(16).build();
    map.set_draw_func({
        let parts = parts.clone();
        move |area, cr, w, h| {
            let (conns, size) = &*parts.borrow();
            let (w, h) = (w as f64, h as f64);
            let fg = area.color();
            let accent = adw::StyleManager::default().accent_color_rgba();
            rounded(cr, w, h, 4.0);
            cr.clip();
            cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 0.12);
            cr.paint().ok();
            let Some(size) = size.filter(|&s| s > 0) else { return };
            let x = |b: u64| b as f64 / size as f64 * w;
            cr.set_source_rgba(accent.red() as f64, accent.green() as f64, accent.blue() as f64, 1.0);
            for c in conns {
                cr.rectangle(x(c.start), 0.0, (x(c.pos) - x(c.start)).max(0.0), h);
            }
            cr.fill().ok();
            cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 0.9);
            for c in conns.iter().filter(|c| c.active) {
                cr.rectangle(x(c.pos) - 1.0, 0.0, 2.0, h);
            }
            cr.fill().ok();
        }
    });
    let conn_list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let conn_rows: RefCell<Vec<(adw::ActionRow, gtk::Label)>> = RefCell::default();

    let toggle = gtk::Button::new();
    toggle.connect_clicked({
        let manager = manager.clone();
        move |_| match manager.snapshot().into_iter().find(|i| i.id == id).map(|i| i.status) {
            Some(Status::Running | Status::Queued) => manager.pause(id),
            Some(Status::Paused | Status::Failed(_)) => manager.resume(id),
            _ => {}
        }
    });

    let heading = |text: &str| {
        gtk::Label::builder()
            .label(text)
            .xalign(0.0)
            .css_classes(["heading"])
            .build()
    };
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(6)
        .margin_bottom(24)
        .margin_start(18)
        .margin_end(18)
        .build();
    body.append(&info);
    body.append(&heading("Connections"));
    body.append(&map);
    body.append(&conn_list);
    let view = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.pack_start(&toggle);
    view.add_top_bar(&header);
    view.set_content(Some(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&body)
            .build(),
    ));
    let dialog = adw::Dialog::builder()
        .title(&item.name)
        .content_width(520)
        .child(&view)
        .build();

    let update = move || {
        let Some(it) = manager.snapshot().into_iter().find(|i| i.id == id) else {
            return false;
        };
        let conns = manager.connections(id);
        fill(&it, &status, &size, &done, &speed, &eta, &resume, &toggle);
        let shown: Vec<&Connection> = conns
            .iter()
            .filter(|c| c.end != u64::MAX || it.size.is_none())
            .collect();
        let mut rows = conn_rows.borrow_mut();
        while rows.len() < shown.len() {
            let label = gtk::Label::builder().css_classes(["dim-label"]).build();
            let row = adw::ActionRow::builder()
                .title(format!("Connection {}", rows.len() + 1))
                .build();
            row.add_suffix(&label);
            conn_list.append(&row);
            rows.push((row, label));
        }
        for (i, (row, label)) in rows.iter().enumerate() {
            let Some(c) = shown.get(i) else {
                row.set_visible(false);
                continue;
            };
            row.set_visible(true);
            let got = fmt::bytes(c.pos - c.start);
            row.set_subtitle(&if c.end == u64::MAX {
                got
            } else {
                format!("{got} of {}", fmt::bytes(c.end - c.start))
            });
            label.set_label(if c.active {
                "Receiving"
            } else if c.pos >= c.end {
                "Done"
            } else {
                "Waiting"
            });
        }
        conn_list.set_visible(!shown.is_empty());
        *parts.borrow_mut() = (conns, it.size);
        map.queue_draw();
        true
    };
    update();

    let open = Rc::new(Cell::new(true));
    dialog.connect_closed({
        let open = open.clone();
        move |_| open.set(false)
    });
    glib::timeout_add_local(Duration::from_millis(400), move || {
        if open.get() && update() {
            glib::ControlFlow::Continue
        } else {
            glib::ControlFlow::Break
        }
    });
    dialog.present(Some(parent));
}

#[allow(clippy::too_many_arguments)]
fn fill(
    it: &Item,
    status: &gtk::Label,
    size: &gtk::Label,
    done: &gtk::Label,
    speed: &gtk::Label,
    eta: &gtk::Label,
    resume: &gtk::Label,
    toggle: &gtk::Button,
) {
    let running = it.status == Status::Running;
    status.set_label(match &it.status {
        Status::Queued => "Queued",
        Status::Running if it.done == 0 => "Connecting",
        Status::Running => "Receiving data",
        Status::Paused => "Paused",
        Status::Done => "Completed",
        Status::Failed(e) => e,
    });
    size.set_label(&it.size.map(fmt::bytes).unwrap_or_else(|| "Unknown".into()));
    done.set_label(&match it.size {
        Some(s) if s > 0 => format!("{} ({:.1}%)", fmt::bytes(it.done), it.done as f64 * 100.0 / s as f64),
        _ => fmt::bytes(it.done),
    });
    speed.set_label(&if running && it.speed > 0 {
        format!("{}/s", fmt::bytes(it.speed))
    } else {
        "–".into()
    });
    eta.set_label(&match it.size {
        Some(s) if running && it.speed > 0 => fmt::duration(s.saturating_sub(it.done) / it.speed),
        _ => "–".into(),
    });
    // Known only after the first connection.
    resume.set_label(if it.size.is_none() && it.done == 0 {
        "–"
    } else if it.resumable {
        "Yes"
    } else {
        "No"
    });
    let (label, visible, suggested) = match it.status {
        Status::Running | Status::Queued => ("_Pause", true, false),
        Status::Paused => ("_Resume", true, true),
        Status::Failed(_) => ("_Retry", true, true),
        Status::Done => ("", false, false),
    };
    toggle.set_use_underline(true);
    toggle.set_label(label);
    toggle.set_visible(visible);
    if suggested {
        toggle.add_css_class("suggested-action")
    } else {
        toggle.remove_css_class("suggested-action")
    }
}

fn rounded(cr: &gtk::cairo::Context, w: f64, h: f64, r: f64) {
    use std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(w - r, r, r, -PI / 2.0, 0.0);
    cr.arc(w - r, h - r, r, 0.0, PI / 2.0);
    cr.arc(r, h - r, r, PI / 2.0, PI);
    cr.arc(r, r, r, PI, 3.0 * PI / 2.0);
    cr.close_path();
}
