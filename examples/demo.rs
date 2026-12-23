//! Shows the tray icon with made-up readings, for trying it without a mouse.

use std::time::Duration;

use pulsar_battery::device::Reading::{self, *};
use pulsar_battery::tray::{Backend, Timing, run};

struct Demo(usize);

const fn level(percent: u8) -> Reading {
    Level {
        percent,
        charging: false,
    }
}

const READINGS: [Reading; 7] = [
    level(90),
    level(21),
    level(20),
    level(19),
    NoAnswer,
    Level {
        percent: 45,
        charging: true,
    },
    NotConnected,
];

impl Backend for Demo {
    fn read_battery(&mut self) -> Reading {
        self.0 += 1;
        READINGS[(self.0 - 1) % READINGS.len()]
    }

    fn can_update(&self) -> bool {
        true
    }

    fn newer_version(&mut self) -> Result<Option<String>, String> {
        Ok(Some("9.9.9".into()))
    }

    fn install_update(&mut self) -> Result<(), String> {
        Err("this is only a demo".into())
    }
}

fn main() {
    let step = Duration::from_secs(3);
    let timing = Timing {
        read: step,
        read_retry: step,
        first_update_check: step,
        update_check: step * 100,
        update_check_retry: step,
    };
    run(&mut Demo(0), &timing).unwrap();
}
