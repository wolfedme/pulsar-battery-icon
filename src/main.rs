use std::env;
use std::error::Error;
use std::fs::{File, TryLockError};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use pulsar_battery::device::{self, Reading};
use pulsar_battery::tray::{self, Backend, Exit, Timing};
use pulsar_battery::{install, process, update};

const USAGE: &str = "\
Usage: pulsar-battery [COMMAND]

Without a command it shows the tray icon.

  install     install or replace the app, start it now and at login
  uninstall   undo install
  update      install the latest release
  status      print the battery reading once
  --version   print the version";

const HOUR: Duration = Duration::from_secs(60 * 60);
const TIMING: Timing = Timing {
    // A battery that lasts days does not need more.
    read: Duration::from_secs(5 * 60),
    read_retry: Duration::from_secs(60),
    first_update_check: Duration::from_secs(60),
    update_check: HOUR.saturating_mul(24),
    update_check_retry: HOUR,
};

/// Update work runs in a short-lived second process, so the memory that
/// networking takes is gone again afterwards.
const CHECK_UPDATE: &str = "check-update";
const DOWNLOAD_UPDATE: &str = "download-update";

struct App {
    installed: bool,
}

impl App {
    fn helper(&self, command: &str) -> Result<String, String> {
        let output = Command::new(install::PROGRAM)
            .arg(command)
            .output()
            .map_err(|e| e.to_string())?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).trim().into())
        } else {
            let error = String::from_utf8_lossy(&output.stderr);
            Err(error.trim().trim_start_matches("Error: ").into())
        }
    }
}

impl Backend for App {
    fn read_battery(&mut self) -> Reading {
        device::read_battery()
    }

    fn can_update(&self) -> bool {
        self.installed && update::is_available()
    }

    fn newer_version(&mut self) -> Result<Option<String>, String> {
        let version = self.helper(CHECK_UPDATE)?;
        Ok((!version.is_empty()).then_some(version))
    }

    fn install_update(&mut self) -> Result<(), String> {
        self.helper(DOWNLOAD_UPDATE).map(|_| ())
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    match env::args().nth(1).as_deref() {
        None => show_tray()?,
        Some("status") => println!("{:?}", device::read_battery()),
        Some("install") => install::install()?,
        Some("uninstall") => install::uninstall()?,
        Some("update") => match update::update(installed_program()?)? {
            Some(version) => {
                process::stop_tray()?;
                process::start_tray(Path::new(install::PROGRAM))?;
                println!("Updated to version {version}");
            }
            None => println!("Version {} is up to date", env!("CARGO_PKG_VERSION")),
        },
        Some(CHECK_UPDATE) => println!("{}", update::newer_version()?.unwrap_or_default()),
        Some(DOWNLOAD_UPDATE) => {
            update::update(installed_program()?)?;
        }
        Some("--version") => println!("{}", env!("CARGO_PKG_VERSION")),
        Some("--help" | "-h") => println!("{USAGE}"),
        Some(other) => return Err(format!("unknown command {other}\n\n{USAGE}").into()),
    }
    Ok(())
}

fn is_installed() -> bool {
    env::current_exe().is_ok_and(|exe| exe == Path::new(install::PROGRAM))
}

fn installed_program() -> Result<&'static Path, &'static str> {
    if is_installed() {
        Ok(Path::new(install::PROGRAM))
    } else {
        Err("only the installed app can update itself, run install first")
    }
}

fn show_tray() -> Result<(), Box<dyn Error>> {
    let dir = env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
    // Held until the process ends, so a second start does not add a second icon.
    let lock = File::create(PathBuf::from(dir).join("pulsar-battery.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            println!("pulsar-battery is already running");
            return Ok(());
        }
        Err(TryLockError::Error(e)) => return Err(e.into()),
    }
    let mut app = App {
        installed: is_installed(),
    };
    match tray::run(&mut app, &TIMING)? {
        Exit::Quit => Ok(()),
        // Becomes the new version in place. The lock closes on the way.
        Exit::Updated => Err(Command::new(install::PROGRAM).exec().into()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}
