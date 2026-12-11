//! The GNOME UI: GTK 4 and libadwaita.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib, pango};
use nidm_core::ipc::{self, Listener, Message};
use nidm_core::schedule::parse_time;
use nidm_core::{AddRequest, Item, Manager, Status};

use crate::{autostart, clipboard, details, fmt, open_path, tray};

const APP_ID: &str = "io.github.tuzkituan.nidm";

type Handler = Box<dyn Fn(&Rc<Ui>)>;

pub fn run(manager: Manager, listener: Listener, hidden: bool) {
    let (show_tx, show_rx) = async_channel::unbounded::<()>();
    tokio::spawn(ipc::serve(listener, {
        let manager = manager.clone();
        move |msg| {
            if let Message::Add(req) = msg {
                manager.add(req);
            }
            let _ = show_tx.try_send(());
        }
    }));

    // Single instance is handled by our own socket, which the browser host
    // also uses, so GApplication's D-Bus uniqueness is off.
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let show_rx = RefCell::new(Some(show_rx));
    app.connect_activate(move |app| {
        let ui = Ui::build(app, manager.clone(), hidden);
        if let Some(rx) = show_rx.borrow_mut().take() {
            glib::spawn_future_local(async move {
                while rx.recv().await.is_ok() {
                    ui.window.present();
                }
            });
        }
    });
    // URLs were already queued; keep GTK from parsing them as files.
    app.run_with_args::<&str>(&[]);
}

struct Ui {
    app: adw::Application,
    window: adw::ApplicationWindow,
    title: adw::WindowTitle,
    toasts: adw::ToastOverlay,
    stack: gtk::Stack,
    list: gtk::ListBox,
    rows: RefCell<HashMap<u64, RowWidgets>>,
    manager: Manager,
}

struct RowWidgets {
    row: gtk::ListBoxRow,
    name: gtk::Label,
    status: gtk::Label,
    progress: gtk::ProgressBar,
    action: gtk::Button,
}

impl Ui {
    fn build(app: &adw::Application, manager: Manager, hidden: bool) -> Rc<Self> {
        let title = adw::WindowTitle::new("NIDM", "");
        let header = adw::HeaderBar::new();
        header.set_title_widget(Some(&title));
        let add = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text("Add Download")
            .action_name("app.add")
            .build();
        header.pack_start(&add);

        let downloads = gio::Menu::new();
        downloads.append(Some("_Resume All"), Some("app.resume-all"));
        downloads.append(Some("_Pause All"), Some("app.pause-all"));
        let general = gio::Menu::new();
        general.append(Some("_Preferences"), Some("app.preferences"));
        general.append(Some("_About NIDM"), Some("app.about"));
        general.append(Some("_Quit"), Some("app.quit"));
        let menu = gio::Menu::new();
        menu.append_section(None, &downloads);
        menu.append_section(None, &general);
        header.pack_end(
            &gtk::MenuButton::builder()
                .icon_name("open-menu-symbolic")
                .menu_model(&menu)
                .primary(true)
                .tooltip_text("Main Menu")
                .build(),
        );

        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .valign(gtk::Align::Start)
            .build();
        list.add_css_class("boxed-list");
        let clamp = adw::Clamp::builder()
            .maximum_size(900)
            .child(&list)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&clamp)
            .build();
        let empty = adw::StatusPage::builder()
            .icon_name("folder-download-symbolic")
            .title("No Downloads")
            .description("Add a link with the + button, copy one, or send it from your browser")
            .build();
        let stack = gtk::Stack::new();
        stack.add_named(&empty, Some("empty"));
        stack.add_named(&scrolled, Some("list"));

        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&stack));
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&toasts));

        gtk::Window::set_default_icon_name(APP_ID);
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("NIDM")
            .default_width(720)
            .default_height(540)
            .content(&view)
            .build();
        // Closing hides the window; downloads go on until Quit.
        window.connect_close_request(|w| {
            w.set_visible(false);
            glib::Propagation::Stop
        });

        let ui = Rc::new(Self {
            app: app.clone(),
            window,
            title,
            toasts,
            stack,
            list,
            rows: RefCell::default(),
            manager,
        });
        ui.add_actions();
        // Clicking a row opens the file when finished, otherwise its details.
        let weak = Rc::downgrade(&ui);
        ui.list.connect_row_activated(move |_, row| {
            let (Some(ui), Ok(id)) = (weak.upgrade(), row.widget_name().parse()) else {
                return;
            };
            match ui.item(id).map(|i| i.status) {
                Some(Status::Done) => ui.primary_action(id),
                Some(_) => details::show(&ui.window, ui.manager.clone(), id),
                None => {}
            }
        });
        ui.start_timers();
        ui.refresh();
        if !hidden {
            ui.window.present();
        }
        ui
    }

    fn add_actions(self: &Rc<Self>) {
        let action = |name: &str, accels: &[&str], f: Handler| {
            let a = gio::SimpleAction::new(name, None);
            let ui = self.clone();
            a.connect_activate(move |_, _| f(&ui));
            self.app.add_action(&a);
            self.app.set_accels_for_action(&format!("app.{name}"), accels);
        };
        action("add", &["<Control>n"], Box::new(|ui| ui.add_dialog(None)));
        action("resume-all", &[], Box::new(|ui| ui.manager.resume_all()));
        action("pause-all", &[], Box::new(|ui| ui.manager.pause_all()));
        action("preferences", &["<Control>comma"], Box::new(|ui| ui.preferences()));
        action("about", &[], Box::new(|ui| ui.about()));
        action("quit", &["<Control>q"], Box::new(|ui| ui.app.quit()));
        self.app.set_accels_for_action("window.close", &["<Control>w"]);
    }

    fn start_timers(self: &Rc<Self>) {
        let ui = self.clone();
        glib::timeout_add_local(Duration::from_millis(300), move || {
            ui.refresh();
            glib::ControlFlow::Continue
        });

        let ui = self.clone();
        let watcher = RefCell::new(clipboard::Watcher::new());
        glib::timeout_add_local(Duration::from_secs(1), move || {
            if let Some(url) = watcher.borrow_mut().poll() {
                let known = ui.manager.snapshot().iter().any(|i| i.url == url);
                if ui.manager.settings().watch_clipboard && !known {
                    ui.offer(url);
                }
            }
            glib::ControlFlow::Continue
        });

        match tray::Tray::new() {
            Ok(tray) => {
                let ui = self.clone();
                glib::timeout_add_local(Duration::from_millis(200), move || {
                    while let Some(action) = tray.poll() {
                        match action {
                            tray::Action::Show => ui.window.present(),
                            tray::Action::ResumeAll => ui.manager.resume_all(),
                            tray::Action::PauseAll => ui.manager.pause_all(),
                            tray::Action::Quit => ui.app.quit(),
                        }
                    }
                    glib::ControlFlow::Continue
                });
            }
            Err(e) => eprintln!("nidm: no tray icon: {e:#}"),
        }
    }

    fn item(&self, id: u64) -> Option<Item> {
        self.manager.snapshot().into_iter().find(|i| i.id == id)
    }

    fn refresh(self: &Rc<Self>) {
        let items = self.manager.snapshot();
        let open = self.manager.schedule_open();
        let mut rows = self.rows.borrow_mut();
        rows.retain(|id, w| {
            let keep = items.iter().any(|i| i.id == *id);
            if !keep {
                self.list.remove(&w.row);
            }
            keep
        });
        for it in &items {
            let w = rows.entry(it.id).or_insert_with(|| {
                let w = self.new_row(it.id);
                // Newest at the top.
                self.list.prepend(&w.row);
                w
            });
            update_row(w, it, open);
        }
        self.stack
            .set_visible_child_name(if items.is_empty() { "empty" } else { "list" });

        let running: Vec<&Item> = items.iter().filter(|i| i.status == Status::Running).collect();
        let mut subtitle = if running.is_empty() {
            String::new()
        } else {
            let speed: u64 = running.iter().map(|i| i.speed).sum();
            format!("{} downloading at {}/s", running.len(), fmt::bytes(speed))
        };
        if !open {
            subtitle = format!("Waiting until {}", self.manager.settings().schedule.start);
        }
        self.title.set_subtitle(&subtitle);
    }

    fn new_row(self: &Rc<Self>, id: u64) -> RowWidgets {
        let name = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::Middle)
            .build();
        name.add_css_class("heading");
        let status = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        status.add_css_class("dim-label");
        status.add_css_class("caption");
        status.add_css_class("numeric");
        let labels = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        labels.append(&name);
        labels.append(&status);

        let action = icon_button("media-playback-pause-symbolic", "Pause");
        let folder = icon_button("folder-open-symbolic", "Show in Folder");
        let remove = icon_button("user-trash-symbolic", "Remove");
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        top.append(&labels);
        top.append(&action);
        top.append(&folder);
        top.append(&remove);

        let progress = gtk::ProgressBar::new();
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(10)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(14)
            .margin_end(10)
            .build();
        content.append(&top);
        content.append(&progress);
        let row = gtk::ListBoxRow::builder().child(&content).name(id.to_string()).build();

        let ui = self.clone();
        action.connect_clicked(move |_| ui.primary_action(id));
        let ui = self.clone();
        folder.connect_clicked(move |_| ui.show_in_folder(id));
        let ui = self.clone();
        remove.connect_clicked(move |_| ui.confirm_remove(id));

        RowWidgets {
            row,
            name,
            status,
            progress,
            action,
        }
    }

    /// Pause, resume, retry or open, depending on the state.
    fn primary_action(&self, id: u64) {
        let Some(it) = self.item(id) else { return };
        match it.status {
            Status::Running | Status::Queued => self.manager.pause(id),
            Status::Paused | Status::Failed(_) => self.manager.resume(id),
            Status::Done if it.deleted() => {
                self.toasts.add_toast(adw::Toast::new("The file was deleted"));
            }
            Status::Done => {
                gtk::FileLauncher::new(Some(&gio::File::for_path(&it.path))).launch(
                    Some(&self.window),
                    gio::Cancellable::NONE,
                    |_| {},
                );
            }
        }
    }

    fn show_in_folder(&self, id: u64) {
        let Some(it) = self.item(id) else { return };
        if it.path.exists() {
            // Opens the file manager with the file selected.
            gtk::FileLauncher::new(Some(&gio::File::for_path(&it.path))).open_containing_folder(
                Some(&self.window),
                gio::Cancellable::NONE,
                |_| {},
            );
        } else if let Some(dir) = it.path.parent() {
            open_path(dir);
        }
    }

    fn confirm_remove(&self, id: u64) {
        let Some(it) = self.item(id) else { return };
        let dialog = adw::AlertDialog::new(Some("Remove Download?"), Some(&it.name));
        dialog.add_responses(&[("cancel", "_Cancel"), ("remove", "_Remove")]);
        dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let delete = gtk::CheckButton::with_label("Also delete the file");
        // Unfinished downloads always lose their partial file.
        if it.status == Status::Done {
            dialog.set_extra_child(Some(&delete));
        }
        let manager = self.manager.clone();
        dialog.connect_response(None, move |_, response| {
            if response == "remove" {
                manager.remove(id, delete.is_active());
            }
        });
        dialog.present(Some(&self.window));
    }

    fn add_dialog(&self, url: Option<String>) {
        let dialog = adw::AlertDialog::new(Some("Add Download"), None);
        dialog.add_responses(&[("cancel", "_Cancel"), ("add", "_Download")]);
        dialog.set_response_appearance("add", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("add"));
        dialog.set_close_response("cancel");

        let url_row = adw::EntryRow::builder().title("URL").activates_default(true).build();
        let name_row = adw::EntryRow::builder()
            .title("File Name (optional)")
            .activates_default(true)
            .build();
        let fields = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        fields.add_css_class("boxed-list");
        fields.append(&url_row);
        fields.append(&name_row);
        dialog.set_extra_child(Some(&fields));

        dialog.set_response_enabled("add", false);
        url_row.connect_changed({
            let dialog = dialog.clone();
            move |row| dialog.set_response_enabled("add", !row.text().trim().is_empty())
        });
        if let Some(url) = url {
            url_row.set_text(&url);
        }

        let manager = self.manager.clone();
        dialog.connect_response(None, move |_, response| {
            let url = url_row.text().trim().to_owned();
            if response != "add" || url.is_empty() {
                return;
            }
            let name = name_row.text().trim().to_owned();
            manager.add(AddRequest {
                url,
                file_name: (!name.is_empty()).then_some(name),
                ..Default::default()
            });
        });
        dialog.present(Some(&self.window));
    }

    fn offer(&self, url: String) {
        self.window.present();
        let dialog = adw::AlertDialog::new(Some("Download Copied Link?"), Some(&url));
        dialog.add_responses(&[("ignore", "_Ignore"), ("download", "_Download")]);
        dialog.set_response_appearance("download", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("download"));
        dialog.set_close_response("ignore");
        let manager = self.manager.clone();
        dialog.connect_response(None, move |_, response| {
            if response == "download" {
                manager.add(AddRequest {
                    url: url.clone(),
                    ..Default::default()
                });
            }
        });
        dialog.present(Some(&self.window));
    }

    fn preferences(self: &Rc<Self>) {
        let s = self.manager.settings();

        let dir = Rc::new(RefCell::new(s.download_dir.clone()));
        let folder = adw::ActionRow::builder()
            .title("Download Folder")
            .subtitle(s.download_dir.display().to_string())
            .activatable(true)
            .build();
        folder.add_suffix(&gtk::Image::from_icon_name("folder-open-symbolic"));
        folder.connect_activated({
            let (ui, dir) = (self.clone(), dir.clone());
            move |row| {
                let chooser = gtk::FileDialog::builder()
                    .title("Download Folder")
                    .initial_folder(&gio::File::for_path(&*dir.borrow()))
                    .build();
                let (row, dir) = (row.clone(), dir.clone());
                chooser.select_folder(Some(&ui.window), gio::Cancellable::NONE, move |res| {
                    if let Some(path) = res.ok().and_then(|f| f.path()) {
                        row.set_subtitle(&path.display().to_string());
                        *dir.borrow_mut() = path;
                    }
                });
            }
        });
        let connections = spin_row("Connections per File", None, 1.0, 32.0, 1.0, s.connections as f64);
        let max = spin_row("Simultaneous Downloads", None, 1.0, 10.0, 1.0, s.max_concurrent as f64);
        let limit = spin_row(
            "Speed Limit",
            Some("KiB/s, 0 for no limit"),
            0.0,
            1_000_000.0,
            128.0,
            s.speed_limit_kib as f64,
        );
        let downloads = adw::PreferencesGroup::builder().title("Downloads").build();
        downloads.add(&folder);
        downloads.add(&connections);
        downloads.add(&max);
        downloads.add(&limit);

        let schedule = adw::ExpanderRow::builder()
            .title("Only Download During Set Hours")
            .subtitle("Queued downloads wait outside this window")
            .show_enable_switch(true)
            .enable_expansion(s.schedule.enabled)
            .build();
        let start = adw::EntryRow::builder()
            .title("Start (HH:MM)")
            .text(&s.schedule.start)
            .build();
        let stop = adw::EntryRow::builder()
            .title("Stop (HH:MM)")
            .text(&s.schedule.stop)
            .build();
        schedule.add_row(&start);
        schedule.add_row(&stop);
        let schedule_group = adw::PreferencesGroup::builder().title("Schedule").build();
        schedule_group.add(&schedule);

        let clipboard = adw::SwitchRow::builder()
            .title("Offer Copied Links")
            .subtitle("Ask to download links to files you copy")
            .active(s.watch_clipboard)
            .build();
        let general = adw::PreferencesGroup::builder().title("General").build();
        general.add(&clipboard);
        let login = adw::SwitchRow::builder()
            .title("Start on Login")
            .subtitle("Open in the tray when you log in")
            .active(autostart::enabled())
            .build();
        general.add(&login);

        let page = adw::PreferencesPage::new();
        page.add(&downloads);
        page.add(&schedule_group);
        page.add(&general);
        let dialog = adw::PreferencesDialog::new();
        dialog.add(&page);

        // Applied when the dialog closes, like other GNOME preferences.
        let ui = self.clone();
        dialog.connect_closed(move |_| {
            let mut new = ui.manager.settings();
            new.download_dir = dir.borrow().clone();
            new.connections = connections.value() as usize;
            new.max_concurrent = max.value() as usize;
            new.speed_limit_kib = limit.value() as u64;
            new.watch_clipboard = clipboard.is_active();
            if login.is_active() != autostart::enabled()
                && let Err(e) = autostart::set(login.is_active())
            {
                ui.toasts
                    .add_toast(adw::Toast::new(&format!("Start on login not changed: {e}")));
            }
            let (from, to) = (start.text().trim().to_owned(), stop.text().trim().to_owned());
            if parse_time(&from).is_some() && parse_time(&to).is_some() {
                new.schedule.enabled = schedule.enables_expansion();
                new.schedule.start = from;
                new.schedule.stop = to;
            } else if schedule.enables_expansion() {
                ui.toasts
                    .add_toast(adw::Toast::new("Schedule not saved: times must look like 01:30"));
            }
            ui.manager.set_settings(new);
        });
        dialog.present(Some(&self.window));
    }

    fn about(&self) {
        adw::AboutDialog::builder()
            .application_name("NIDM")
            .application_icon(APP_ID)
            .version(env!("CARGO_PKG_VERSION"))
            .comments("Download manager with segmented, resumable downloads")
            .license_type(gtk::License::MitX11)
            .build()
            .present(Some(&self.window));
    }
}

fn update_row(w: &RowWidgets, it: &Item, schedule_open: bool) {
    w.name.set_label(&it.name);
    w.status.set_label(&status_line(it, schedule_open));
    let failed = matches!(it.status, Status::Failed(_)) || it.deleted();
    if failed != w.status.has_css_class("error") {
        if failed {
            w.status.add_css_class("error");
        } else {
            w.status.remove_css_class("error");
        }
    }
    let (icon, tip) = match it.status {
        Status::Running | Status::Queued => ("media-playback-pause-symbolic", "Pause"),
        Status::Paused => ("media-playback-start-symbolic", "Resume"),
        Status::Failed(_) => ("view-refresh-symbolic", "Retry"),
        Status::Done => ("", ""),
    };
    if w.action.icon_name().as_deref() != Some(icon) && !icon.is_empty() {
        w.action.set_icon_name(icon);
        w.action.set_tooltip_text(Some(tip));
    }
    let done = it.status == Status::Done;
    w.action.set_visible(!done);
    w.progress.set_visible(!done);
    match it.size {
        Some(size) if size > 0 => w.progress.set_fraction(it.done as f64 / size as f64),
        _ if it.status == Status::Running => w.progress.pulse(),
        _ => w.progress.set_fraction(0.0),
    }
}

fn status_line(it: &Item, schedule_open: bool) -> String {
    let amount = match it.size {
        Some(size) => format!("{} of {}", fmt::bytes(it.done), fmt::bytes(size)),
        None => fmt::bytes(it.done),
    };
    match &it.status {
        Status::Running if it.done == 0 => "Connecting…".into(),
        Status::Running => {
            let mut parts = vec![amount];
            if it.speed > 0 {
                parts.push(format!("{}/s", fmt::bytes(it.speed)));
                if let Some(size) = it.size {
                    parts.push(format!(
                        "{} left",
                        fmt::duration(size.saturating_sub(it.done) / it.speed)
                    ));
                }
            }
            parts.join(" · ")
        }
        Status::Queued if schedule_open => "Queued".into(),
        Status::Queued => "Waiting for the schedule".into(),
        Status::Paused if it.done == 0 => "Paused".into(),
        Status::Paused => format!("Paused · {amount}"),
        Status::Done if it.deleted() => "File deleted".into(),
        Status::Done => format!("Completed · {}", fmt::bytes(it.size.unwrap_or(it.done))),
        Status::Failed(e) => e.clone(),
    }
}

fn icon_button(icon: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tip)
        .valign(gtk::Align::Center)
        .build();
    b.add_css_class("flat");
    b.add_css_class("circular");
    b
}

fn spin_row(title: &str, subtitle: Option<&str>, min: f64, max: f64, step: f64, value: f64) -> adw::SpinRow {
    let row = adw::SpinRow::with_range(min, max, step);
    row.set_title(title);
    if let Some(s) = subtitle {
        row.set_subtitle(s);
    }
    row.set_value(value);
    row
}
