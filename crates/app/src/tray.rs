//! Tray icon with a small menu. On Linux it uses StatusNotifierItem over
//! D-Bus, which GNOME shows only with the AppIndicator extension.

use anyhow::Result;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

#[derive(Clone, Copy)]
pub enum Action {
    Show,
    ResumeAll,
    PauseAll,
    Quit,
}

pub struct Tray {
    _icon: TrayIcon,
    items: Vec<(MenuId, Action)>,
}

impl Tray {
    pub fn new() -> Result<Self> {
        let entries = [
            ("Show NIDM", Action::Show),
            ("Resume all", Action::ResumeAll),
            ("Pause all", Action::PauseAll),
            ("Quit", Action::Quit),
        ];
        let menu = Menu::new();
        let mut items = Vec::new();
        for (i, (label, action)) in entries.into_iter().enumerate() {
            if i == entries.len() - 1 {
                menu.append(&PredefinedMenuItem::separator())?;
            }
            let item = MenuItem::new(label, true, None);
            menu.append(&item)?;
            items.push((item.id().clone(), action));
        }
        let icon = TrayIconBuilder::new()
            .with_tooltip("NIDM")
            .with_title("NIDM")
            .with_icon({
                let img = crate::icon::tray();
                Icon::from_rgba(img.rgba, img.width, img.height)?
            })
            .with_menu(Box::new(menu))
            .build()?;
        Ok(Self { _icon: icon, items })
    }

    pub fn poll(&self) -> Option<Action> {
        let event = MenuEvent::receiver().try_recv().ok()?;
        self.items.iter().find(|(id, _)| *id == event.id).map(|&(_, a)| a)
    }
}
