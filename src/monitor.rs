//! Decides what the tray shows and when to alert.

use crate::device::Reading;

pub const LOW: u8 = 20;
/// The alert is armed again from here, so a level that wavers around the
/// threshold does not alert twice.
const REARM: u8 = 25;

#[derive(Debug, Default)]
pub struct Monitor {
    last_percent: Option<u8>,
    alerted: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct View {
    pub icon: String,
    pub text: String,
    pub visibility: Visibility,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Visibility {
    /// Plasma tucks the icon behind the tray's arrow.
    Hidden,
    Normal,
    Urgent,
}

impl Monitor {
    /// Returns what to show, and the percentage to alert about, if any.
    pub fn update(&mut self, reading: Reading) -> (View, Option<u8>) {
        let mut alert = None;
        let view = match reading {
            Reading::Level { percent, charging } => {
                self.last_percent = Some(percent);
                let low = percent <= LOW && !charging;
                if low && !self.alerted {
                    self.alerted = true;
                    alert = Some(percent);
                } else if charging || percent >= REARM {
                    self.alerted = false;
                }
                View {
                    icon: level_icon(percent, charging),
                    text: format!("{percent}%{}", if charging { ", charging" } else { "" }),
                    visibility: if low {
                        Visibility::Urgent
                    } else {
                        Visibility::Normal
                    },
                }
            }
            Reading::NoAnswer => View {
                icon: self
                    .last_percent
                    .map_or("battery-missing".into(), |p| level_icon(p, false)),
                text: match self.last_percent {
                    Some(p) => format!("Asleep or off, last seen at {p}%"),
                    None => "Asleep or off".into(),
                },
                visibility: Visibility::Normal,
            },
            Reading::NoPermission => View {
                icon: "battery-missing".into(),
                text: "No permission to read the battery, please install again".into(),
                visibility: Visibility::Normal,
            },
            Reading::NotConnected => View {
                icon: "battery-missing".into(),
                text: "Not connected".into(),
                visibility: Visibility::Hidden,
            },
        };
        (view, alert)
    }
}

/// A battery icon from the desktop theme, so it follows light and dark mode.
fn level_icon(percent: u8, charging: bool) -> String {
    let step = (u32::from(percent) + 5) / 10 * 10;
    format!(
        "battery-{step:03}{}",
        if charging { "-charging" } else { "" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(percent: u8) -> Reading {
        Reading::Level {
            percent,
            charging: false,
        }
    }

    fn charging(percent: u8) -> Reading {
        Reading::Level {
            percent,
            charging: true,
        }
    }

    fn alerts(readings: &[Reading]) -> Vec<Option<u8>> {
        let mut m = Monitor::default();
        readings.iter().map(|&r| m.update(r).1).collect()
    }

    #[test]
    fn alerts_once_at_twenty_percent() {
        assert_eq!(
            alerts(&[level(21), level(20), level(19), level(5)]),
            [None, Some(20), None, None]
        );
    }

    #[test]
    fn alerts_when_first_seen_low() {
        assert_eq!(alerts(&[level(12)]), [Some(12)]);
    }

    #[test]
    fn wavering_or_sleeping_does_not_alert_again() {
        assert_eq!(
            alerts(&[
                level(20),
                level(21),
                Reading::NoAnswer,
                Reading::NotConnected,
                level(20)
            ]),
            [Some(20), None, None, None, None]
        );
    }

    #[test]
    fn alerts_again_after_a_charge() {
        assert_eq!(
            alerts(&[level(20), level(80), level(20)]),
            [Some(20), None, Some(20)]
        );
        assert_eq!(
            alerts(&[level(20), charging(15), level(18)]),
            [Some(20), None, Some(18)]
        );
    }

    #[test]
    fn shows_level_and_charging() {
        let mut m = Monitor::default();
        let (view, _) = m.update(level(90));
        assert_eq!(
            (view.icon.as_str(), view.text.as_str()),
            ("battery-090", "90%")
        );
        assert_eq!(view.visibility, Visibility::Normal);
        let (view, _) = m.update(charging(15));
        assert_eq!(
            (view.icon.as_str(), view.text.as_str()),
            ("battery-020-charging", "15%, charging")
        );
        assert_eq!(view.visibility, Visibility::Normal);
        assert_eq!(m.update(level(20)).0.visibility, Visibility::Urgent);
    }

    #[test]
    fn keeps_the_last_level_while_asleep() {
        let mut m = Monitor::default();
        assert_eq!(m.update(Reading::NoAnswer).0.icon, "battery-missing");
        m.update(level(64));
        let (view, _) = m.update(Reading::NoAnswer);
        assert_eq!(view.icon, "battery-060");
        assert_eq!(view.text, "Asleep or off, last seen at 64%");
        assert_eq!(
            m.update(Reading::NotConnected).0.visibility,
            Visibility::Hidden
        );
    }

    #[test]
    fn every_level_has_a_theme_icon() {
        assert_eq!(level_icon(1, false), "battery-000");
        assert_eq!(level_icon(5, false), "battery-010");
        assert_eq!(level_icon(94, false), "battery-090");
        assert_eq!(level_icon(100, true), "battery-100-charging");
    }
}
