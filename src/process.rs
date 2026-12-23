//! Finds, stops and starts the tray icon's process.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

const NAME: &str = "pulsar-battery";
const SIGTERM: i32 = 15;

unsafe extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
}

pub fn user_id() -> io::Result<u32> {
    Ok(fs::metadata("/proc/self")?.uid())
}

/// Stops this user's running tray icon, wherever it was started from.
pub fn stop_tray() -> io::Result<()> {
    let user = user_id()?;
    let running = |pid: i32| is_tray(&Path::new("/proc").join(pid.to_string()), user);
    let pids: Vec<i32> = fs::read_dir("/proc")?
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .filter(|&pid| running(pid))
        .collect();
    for &pid in &pids {
        // SAFETY: kill takes plain integers and touches no memory of ours.
        unsafe { kill(pid, SIGTERM) };
    }
    for _ in 0..30 {
        if !pids.iter().any(|&pid| running(pid)) {
            return Ok(());
        }
        sleep(Duration::from_millis(100));
    }
    Err(io::Error::other(
        "the running tray icon does not stop, choose Quit in its menu and try again",
    ))
}

/// The tray icon is the only mode that runs without arguments, so this never
/// matches an `install` or `update` that is in progress.
fn is_tray(process: &Path, user: u32) -> bool {
    let read = |file| fs::read(process.join(file)).unwrap_or_default();
    fs::metadata(process).is_ok_and(|m| m.uid() == user)
        && read("comm").trim_ascii() == NAME.as_bytes()
        && read("cmdline").iter().filter(|&&b| b == 0).count() == 1
}

/// Starts the tray icon so that it outlives the terminal.
pub fn start_tray(program: &Path) -> io::Result<()> {
    Command::new(program)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    Ok(())
}
