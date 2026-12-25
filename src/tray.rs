//! The tray icon, its menu, and the loop that keeps it current.

use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use ksni::blocking::TrayMethods;
use ksni::menu::StandardItem;
use ksni::{Category, MenuItem, Status, ToolTip};
use zbus::zvariant::Value;

use crate::device::Reading;
use crate::monitor::{Monitor, View, Visibility};

const NAME: &str = "Pulsar X3";

/// What the tray needs from the outside. The demo and tests fake it.
pub trait Backend {
    fn read_battery(&mut self) -> Reading;
    /// False hides everything about updates.
    fn can_update(&self) -> bool;
    fn newer_version(&mut self) -> Result<Option<String>, String>;
    /// Installs the newer version. The tray closes once this succeeds.
    fn install_update(&mut self) -> Result<(), String>;
}

pub struct Timing {
    pub read: Duration,
    /// While there is no level to show.
    pub read_retry: Duration,
    /// Leaves time for the network to come up after login.
    pub first_update_check: Duration,
    pub update_check: Duration,
    pub update_check_retry: Duration,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Exit {
    Quit,
    /// A new version is in place and should be started.
    Updated,
}

enum Event {
    Refresh,
    Update,
    Quit,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Update {
    Disabled,
    Unknown,
    UpToDate,
    CheckFailed,
    Available(String),
}

impl Update {
    fn label(&self) -> Option<String> {
        let current = env!("CARGO_PKG_VERSION");
        Some(match self {
            Self::Disabled => return None,
            Self::Unknown => format!("Check for updates (version {current})"),
            Self::UpToDate => format!("Up to date (version {current})"),
            Self::CheckFailed => "Could not check for updates, try again".into(),
            Self::Available(version) => format!("Update to version {version}"),
        })
    }

    /// Many themes draw the update icon in a warning colour, so it only appears
    /// when there is something to install.
    fn icon(&self) -> &'static str {
        match self {
            Self::Available(_) => "system-software-update",
            Self::UpToDate => "dialog-ok-apply",
            Self::Disabled | Self::Unknown | Self::CheckFailed => "edit-find",
        }
    }
}

struct Tray {
    view: View,
    update: Update,
    events: Sender<Event>,
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "pulsar-battery".into()
    }

    fn category(&self) -> Category {
        Category::Hardware
    }

    fn title(&self) -> String {
        format!("{NAME} battery")
    }

    fn status(&self) -> Status {
        match self.view.visibility {
            Visibility::Hidden => Status::Passive,
            Visibility::Normal => Status::Active,
            Visibility::Urgent => Status::NeedsAttention,
        }
    }

    fn icon_name(&self) -> String {
        self.view.icon.clone()
    }

    fn attention_icon_name(&self) -> String {
        self.view.icon.clone()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: NAME.into(),
            description: self.view.text.clone(),
            ..Default::default()
        }
    }

    /// Clicking the icon reads the battery right away.
    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.events.send(Event::Refresh);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items = vec![
            StandardItem {
                label: format!("{NAME}: {}", self.view.text),
                enabled: false,
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            item("Refresh now".into(), "view-refresh", || Event::Refresh),
        ];
        if let Some(label) = self.update.label() {
            items.push(item(label, self.update.icon(), || Event::Update));
        }
        items.push(item("Quit".into(), "application-exit", || Event::Quit));
        items
    }
}

fn item(label: String, icon: &str, event: fn() -> Event) -> MenuItem<Tray> {
    StandardItem {
        label,
        icon_name: icon.into(),
        activate: Box::new(move |tray: &mut Tray| {
            let _ = tray.events.send(event());
        }),
        ..Default::default()
    }
    .into()
}

/// Shows the icon until the user quits or a new version takes over.
pub fn run(backend: &mut impl Backend, timing: &Timing) -> Result<Exit, ksni::Error> {
    let mut monitor = Monitor::default();
    let mut reading = backend.read_battery();
    let (mut view, mut alert) = monitor.update(reading);
    let mut update = if backend.can_update() {
        Update::Unknown
    } else {
        Update::Disabled
    };
    let mut next_check = Instant::now() + timing.first_update_check;

    let (events, inbox) = mpsc::channel();
    let tray = Tray {
        view: view.clone(),
        update: update.clone(),
        events,
    };
    // At login the app can start before Plasma's tray does.
    let handle = tray.assume_sni_available(true).spawn()?;

    let exit = loop {
        if let Some(percent) = alert.take() {
            let text = format!("{NAME} is at {percent}%. Time to charge it.");
            notify("battery-caution", "Mouse battery low", &text);
        }

        let mut wait = if matches!(reading, Reading::Level { .. }) {
            timing.read
        } else {
            timing.read_retry
        };
        if update != Update::Disabled {
            wait = wait.min(next_check.saturating_duration_since(Instant::now()));
        }

        let mut new_update = update.clone();
        let mut check = update != Update::Disabled;
        match inbox.recv_timeout(wait) {
            Ok(Event::Quit) | Err(RecvTimeoutError::Disconnected) => break Exit::Quit,
            Ok(Event::Update) if matches!(update, Update::Available(_)) => {
                match backend.install_update() {
                    Ok(()) => break Exit::Updated,
                    Err(e) => notify("dialog-error", "Update failed", &e),
                }
                check = false;
            }
            Ok(Event::Update) => {}
            Ok(Event::Refresh) | Err(RecvTimeoutError::Timeout) => {
                check &= Instant::now() >= next_check;
            }
        }
        if check {
            let (result, delay) = match backend.newer_version() {
                Ok(Some(version)) => (Update::Available(version), timing.update_check),
                Ok(None) => (Update::UpToDate, timing.update_check),
                Err(_) => (Update::CheckFailed, timing.update_check_retry),
            };
            new_update = result;
            next_check = Instant::now() + delay;
        }

        reading = backend.read_battery();
        let new_view;
        (new_view, alert) = monitor.update(reading);
        if (&new_view, &new_update) != (&view, &update) {
            (view, update) = (new_view, new_update);
            handle.update(|tray| {
                tray.view = view.clone();
                tray.update = update.clone();
            });
        }
    };
    handle.shutdown().wait();
    Ok(exit)
}

fn notify(icon: &str, summary: &str, body: &str) {
    if let Err(e) = try_notify(icon, summary, body) {
        eprintln!("cannot show a notification ({summary}): {e}");
    }
}

/// Connects only for the moment it takes, as notifications are rare.
fn try_notify(icon: &str, summary: &str, body: &str) -> zbus::Result<()> {
    let hints: HashMap<&str, Value> = HashMap::new();
    let actions: Vec<&str> = Vec::new();
    zbus::blocking::Connection::session()?.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &(NAME, 0u32, icon, summary, body, actions, hints, -1i32),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_update_icon_only_for_an_update() {
        let icon = "system-software-update";
        assert_eq!(Update::Available("1.0.0".into()).icon(), icon);
        for quiet in [Update::Unknown, Update::UpToDate, Update::CheckFailed] {
            assert_ne!(quiet.icon(), icon);
        }
    }
}
