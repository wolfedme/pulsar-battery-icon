//! Sets the app up: program, login autostart, and the rule that lets the user
//! at the screen read the battery without root.
//!
//! The program's folder belongs to the user, so updates need no password. That
//! is safe because nothing in it ever runs as root.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::process::{start_tray, stop_tray, user_id};

pub const PROGRAM: &str = "/opt/pulsar-battery/pulsar-battery";

const RULE_PATH: &str = "/etc/udev/rules.d/70-pulsar-battery.rules";
/// Opens only the interface that answers queries, not the ones that carry
/// mouse input. The number must stay below 73, where "uaccess" is applied.
const RULE: &str = include_str!("70-pulsar-battery.rules");

struct Paths {
    program: PathBuf,
    autostart: PathBuf,
    /// Where version 0.1.0 installed itself.
    old_program: PathBuf,
}

impl Paths {
    fn new(program: &Path, home: &Path, config: Option<PathBuf>) -> Self {
        let config = config
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".config"));
        Self {
            program: program.into(),
            autostart: config.join("autostart/pulsar-battery.desktop"),
            old_program: home.join(".local/bin/pulsar-battery"),
        }
    }

    fn current() -> io::Result<Self> {
        // As root the files would end up in root's home.
        if user_id()? == 0 {
            return Err(io::Error::other(
                "run this without sudo, it asks for your password itself",
            ));
        }
        let home = env::home_dir().ok_or_else(|| io::Error::other("no home directory"))?;
        let config = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
        Ok(Self::new(Path::new(PROGRAM), &home, config))
    }

    fn folder(&self) -> &Path {
        self.program.parent().expect("has a parent")
    }

    fn write(&self, program: &Path) -> io::Result<()> {
        // Rename, because a running program cannot be overwritten in place.
        let new = self.program.with_extension("new");
        fs::copy(program, &new)?;
        fs::set_permissions(&new, fs::Permissions::from_mode(0o755))?;
        fs::rename(new, &self.program)?;
        fs::create_dir_all(self.autostart.parent().expect("has a parent"))?;
        fs::write(&self.autostart, desktop_entry(&self.program))
    }
}

fn desktop_entry(program: &Path) -> String {
    // Quoting rules of the desktop entry specification.
    let mut exec = String::new();
    for c in program.display().to_string().chars() {
        match c {
            '"' | '`' | '$' => exec.extend(['\\', '\\', c]),
            '\\' => exec.push_str("\\\\\\\\"),
            '%' => exec.push_str("%%"),
            c => exec.push(c),
        }
    }
    format!(
        "[Desktop Entry]\nType=Application\nName=Pulsar Battery\n\
         Comment=Battery level of the Pulsar X3 in the tray\n\
         Exec=\"{exec}\"\nIcon=battery\nNoDisplay=true\n"
    )
}

pub fn install() -> io::Result<()> {
    let paths = Paths::current()?;
    let source = env::current_exe()?;
    create_folder(paths.folder())?;
    paths.write(&source)?;
    println!("Installed {}", paths.program.display());
    println!("Starts at login through {}", paths.autostart.display());

    if fs::read_to_string(RULE_PATH).is_ok_and(|rule| rule == RULE) {
        println!("Permission rule is already in place");
    } else {
        println!("Adding the permission rule {RULE_PATH} (needs sudo)");
        let mut tee = Command::new("sudo")
            .args(["tee", RULE_PATH])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()?;
        tee.stdin
            .take()
            .expect("is piped")
            .write_all(RULE.as_bytes())?;
        check(tee.wait()?.success(), "could not write the permission rule")?;
        reload_rules()?;
    }

    stop_tray()?;
    if remove(&paths.old_program)? {
        println!("Removed the old copy {}", paths.old_program.display());
    }
    start_tray(&paths.program)?;
    println!("Started. Look for the battery icon in the tray.");
    Ok(())
}

fn create_folder(folder: &Path) -> io::Result<()> {
    let user = user_id()?;
    match fs::metadata(folder) {
        Ok(m) if m.uid() == user => return Ok(()),
        // Taking the folder over would let one user run code as another.
        Ok(m) if m.uid() != 0 => {
            let message = format!("{} belongs to another user", folder.display());
            return Err(io::Error::other(message));
        }
        _ => {}
    }
    println!("Creating {} (needs sudo)", folder.display());
    let status = Command::new("sudo")
        .args(["install", "-d", "-m", "755", "-o", &user.to_string()])
        .arg(folder)
        .status()?;
    check(status.success(), "could not create the program folder")
}

pub fn uninstall() -> io::Result<()> {
    let paths = Paths::current()?;
    stop_tray()?;
    for file in [&paths.autostart, &paths.old_program] {
        if remove(file)? {
            println!("Removed {}", file.display());
        }
    }
    if paths.folder().exists() || Path::new(RULE_PATH).exists() {
        let folder = paths.folder().display();
        println!("Removing {folder} and {RULE_PATH} (needs sudo)");
        let status = Command::new("sudo")
            .args(["rm", "-rf", RULE_PATH])
            .arg(paths.folder())
            .status()?;
        check(status.success(), "could not remove them")?;
        reload_rules()?;
    }
    println!("Done.");
    Ok(())
}

/// Returns whether there was a file to remove.
fn remove(file: &Path) -> io::Result<bool> {
    match fs::remove_file(file) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn reload_rules() -> io::Result<()> {
    let steps: [&[&str]; 3] = [
        &["udevadm", "control", "--reload"],
        &["udevadm", "trigger", "--subsystem-match=hidraw"],
        &["udevadm", "settle", "--timeout=5"],
    ];
    for step in steps {
        check(
            Command::new("sudo").args(step).status()?.success(),
            "could not reload the rules, unplug the receiver and plug it in again",
        )?;
    }
    Ok(())
}

fn check(ok: bool, message: &str) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other(message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_program_and_autostart_and_can_repeat() {
        let home = env::temp_dir().join(format!("pulsar-battery-home-{}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        let source = home.join("download");
        fs::write(&source, "v1").unwrap();
        let paths = Paths::new(&home.join("opt/pulsar-battery"), &home, None);
        fs::create_dir_all(paths.folder()).unwrap();
        paths.write(&source).unwrap();
        fs::write(&source, "v2").unwrap();
        paths.write(&source).unwrap();
        assert_eq!(fs::read_to_string(&paths.program).unwrap(), "v2");
        let entry =
            fs::read_to_string(home.join(".config/autostart/pulsar-battery.desktop")).unwrap();
        assert!(entry.contains(&format!("Exec=\"{}\"", paths.program.display())));
        // Installing again from the installed copy must not destroy it.
        paths.write(&paths.program).unwrap();
        assert_eq!(fs::read_to_string(&paths.program).unwrap(), "v2");
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn escapes_special_characters_in_the_path() {
        let entry = desktop_entry(Path::new("/home/a $b/100%/x"));
        assert!(entry.contains(r#"Exec="/home/a \\$b/100%%/x""#));
    }
}
