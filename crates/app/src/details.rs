//! Details of one download in its own window: progress, a map of the file's
//! parts and the connections fetching them.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use nidm_core::{Connection, Item, Manager, Status};

use crate::fmt;

thread_local! {
    /// One window per download; opening it again brings it to the front.
    static OPEN: RefCell<HashMap<u64, adw::Window>> = RefCell::default();
}

pub fn show(parent: &impl IsA<gtk::Window>, manager: Manager, id: u64) {
    if let Some(w) = OPEN.with_borrow(|m| m.get(&id).cloned()) {
        w.present();
        return;
    }
    let Some(item) = manager.snapshot().into_iter().find(|i| i.id == id) else {
        return;
    };

    // Summary: amount, percent, bar, speed and time left.
    let amount = label(&["title-4", "numeric"]);
    amount.set_hexpand(true);
    let percent = label(&["title-4", "numeric", "dim-label"]);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    top.append(&amount);
    top.append(&percent);
    let progress = gtk::ProgressBar::new();
    let rate = label(&["dim-label", "numeric"]);

    // Facts that rarely change, as a compact key/value grid.
    let address = label(&[]);
    address.set_wrap(true);
    address.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    // Long links would push everything else out of the window.
    address.set_lines(3);
    address.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    address.set_selectable(true);
    address.set_hexpand(true);
    address.set_label(&item.url);
    address.set_tooltip_text(Some(&item.url));
    let size = label(&["numeric"]);
    let resume = label(&[]);
    let facts = gtk::Grid::builder().row_spacing(8).column_spacing(18).build();
    for (row, (key, value)) in [("Address", &address), ("File size", &size), ("Resumable", &resume)]
        .into_iter()
        .enumerate()
    {
        let k = label(&["dim-label"]);
        k.set_label(key);
        k.set_valign(gtk::Align::Start);
        facts.attach(&k, 0, row as i32, 1, 1);
        facts.attach(value, 1, row as i32, 1, 1);
    }

    // The whole file left to right: downloaded bytes filled in, with a mark
    // where each active connection is writing.
    let parts: Rc<RefCell<(Vec<Connection>, Option<u64>)>> = Rc::default();
    let map = gtk::DrawingArea::builder().content_height(14).build();
    map.set_draw_func({
        let parts = parts.clone();
        move |area, cr, w, h| draw_map(area, cr, w as f64, h as f64, &parts.borrow())
    });
    let table = gtk::Grid::builder().row_spacing(4).column_spacing(18).build();
    for (col, title) in ["#", "Downloaded", "State"].into_iter().enumerate() {
        let l = label(&["caption-heading", "dim-label"]);
        l.set_label(title);
        table.attach(&l, col as i32, 0, 1, 1);
    }
    let table_rows: RefCell<Vec<[gtk::Label; 3]>> = RefCell::default();
    let connections_heading = label(&["heading"]);
    connections_heading.set_label("Connections");

    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .margin_top(12)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    body.append(&top);
    body.append(&progress);
    body.append(&rate);
    body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    body.append(&facts);
    body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    body.append(&connections_heading);
    body.append(&map);
    body.append(&table);

    let title = adw::WindowTitle::new(&item.name, "");
    let toggle = gtk::Button::new();
    toggle.set_use_underline(true);
    toggle.connect_clicked({
        let manager = manager.clone();
        move |_| match manager.snapshot().into_iter().find(|i| i.id == id).map(|i| i.status) {
            Some(Status::Running | Status::Queued) => manager.pause(id),
            Some(Status::Paused | Status::Failed(_)) => manager.resume(id),
            _ => {}
        }
    });
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&title));
    header.pack_start(&toggle);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(760)
            .child(&body)
            .build(),
    ));
    let window = adw::Window::builder()
        .title(&item.name)
        .default_width(520)
        .transient_for(parent)
        .content(&view)
        .build();

    let focus = toggle.clone();
    let update = move || {
        let Some(it) = manager.snapshot().into_iter().find(|i| i.id == id) else {
            return false;
        };
        let running = it.status == Status::Running;
        title.set_subtitle(&status_text(&it));
        match it.size {
            Some(s) if s > 0 => {
                amount.set_label(&format!("{} of {}", fmt::bytes(it.done), fmt::bytes(s)));
                percent.set_label(&format!("{:.1}%", it.done as f64 * 100.0 / s as f64));
                progress.set_fraction(it.done as f64 / s as f64);
            }
            _ => {
                amount.set_label(&fmt::bytes(it.done));
                percent.set_label("");
                if running {
                    progress.pulse();
                }
            }
        }
        rate.set_label(&match it.size {
            _ if !running || it.speed == 0 => String::new(),
            Some(s) => format!(
                "{}/s · {} left",
                fmt::bytes(it.speed),
                fmt::duration(s.saturating_sub(it.done) / it.speed)
            ),
            None => format!("{}/s", fmt::bytes(it.speed)),
        });
        rate.set_visible(!rate.label().is_empty());
        size.set_label(&it.size.map(fmt::bytes).unwrap_or_else(|| "Unknown".into()));
        // Known only after the first connection.
        resume.set_label(if it.size.is_none() && it.done == 0 {
            "Not known yet"
        } else if it.resumable {
            "Yes"
        } else {
            "No"
        });
        set_toggle(&toggle, &it.status);

        let conns = manager.connections(id);
        let mut rows = table_rows.borrow_mut();
        while rows.len() < conns.len() {
            let r = rows.len() as i32 + 1;
            let cells = [label(&["numeric", "dim-label"]), label(&["numeric"]), label(&[])];
            for (col, cell) in cells.iter().enumerate() {
                table.attach(cell, col as i32, r, 1, 1);
            }
            rows.push(cells);
        }
        for (i, [num, got, state]) in rows.iter().enumerate() {
            let Some(c) = conns.get(i) else {
                [num, got, state].iter().for_each(|l| l.set_visible(false));
                continue;
            };
            [num, got, state].iter().for_each(|l| l.set_visible(true));
            num.set_label(&(i + 1).to_string());
            let done = fmt::bytes(c.pos - c.start);
            got.set_label(&if c.end == u64::MAX {
                done
            } else {
                format!("{done} of {}", fmt::bytes(c.end - c.start))
            });
            state.set_label(if c.active {
                "Receiving"
            } else if c.pos >= c.end {
                "Done"
            } else {
                "Waiting"
            });
        }
        let any = !conns.is_empty();
        connections_heading.set_visible(any);
        map.set_visible(any && it.size.is_some());
        table.set_visible(any);
        *parts.borrow_mut() = (conns, it.size);
        map.queue_draw();
        true
    };
    update();

    let open = Rc::new(Cell::new(true));
    window.connect_close_request({
        let open = open.clone();
        move |_| {
            open.set(false);
            OPEN.with_borrow_mut(|m| m.remove(&id));
            glib::Propagation::Proceed
        }
    });
    glib::timeout_add_local(Duration::from_millis(400), move || {
        if open.get() && update() {
            glib::ControlFlow::Continue
        } else {
            glib::ControlFlow::Break
        }
    });
    OPEN.with_borrow_mut(|m| m.insert(id, window.clone()));
    // Otherwise focus lands on the selectable address, selecting it or showing a caret.
    GtkWindowExt::set_focus(&window, Some(&focus));
    window.present();
}

fn label(classes: &[&str]) -> gtk::Label {
    let l = gtk::Label::builder().xalign(0.0).build();
    for c in classes {
        l.add_css_class(c);
    }
    l
}

fn status_text(it: &Item) -> String {
    match &it.status {
        Status::Queued => "Queued".into(),
        Status::Running if it.done == 0 => "Connecting".into(),
        Status::Running => "Receiving data".into(),
        Status::Paused => "Paused".into(),
        Status::Done if it.deleted() => "File deleted".into(),
        Status::Done => "Completed".into(),
        Status::Failed(e) => e.clone(),
    }
}

fn set_toggle(toggle: &gtk::Button, status: &Status) {
    let (label, suggested) = match status {
        Status::Running | Status::Queued => ("_Pause", false),
        Status::Paused => ("_Resume", true),
        Status::Failed(_) => ("_Retry", true),
        Status::Done => ("", false),
    };
    toggle.set_label(label);
    toggle.set_visible(!label.is_empty());
    if suggested {
        toggle.add_css_class("suggested-action");
    } else {
        toggle.remove_css_class("suggested-action");
    }
}

fn draw_map(area: &gtk::DrawingArea, cr: &gtk::cairo::Context, w: f64, h: f64, parts: &(Vec<Connection>, Option<u64>)) {
    let (conns, size) = parts;
    let fg = area.color();
    let accent = adw::StyleManager::default().accent_color_rgba();
    rounded(cr, w, h, 4.0);
    cr.clip();
    cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 0.12);
    cr.paint().ok();
    let Some(size) = size.filter(|&s| s > 0) else {
        return;
    };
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

fn rounded(cr: &gtk::cairo::Context, w: f64, h: f64, r: f64) {
    use std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(w - r, r, r, -PI / 2.0, 0.0);
    cr.arc(w - r, h - r, r, 0.0, PI / 2.0);
    cr.arc(r, h - r, r, PI / 2.0, PI);
    cr.arc(r, r, r, PI, 3.0 * PI / 2.0);
    cr.close_path();
}
