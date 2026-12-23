//! Reads the mouse's battery level through hidraw.
//!
//! The query is read-only and leaves the kernel's mouse driver attached.
//! Protocol: <https://github.com/jonkristian/pulsar-x3-python> (MIT).

use std::ffi::c_ulong;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

const VENDOR: u32 = 0x3710;
/// The mouse on its cable. Listed first because then it is charging, and the
/// receiver may still be plugged in.
const WIRED: [u32; 2] = [0x3409, 0x3410];
const RECEIVERS: [u32; 2] = [0x5402, 0x5403];
/// The USB interface that answers configuration queries.
const INTERFACE: u32 = 3;

const PAYLOAD: usize = 64;
/// hidraw puts a report number (0 here) in front of the payload.
const REPORT: usize = PAYLOAD + 1;
const BATTERY_COMMAND: [u8; 3] = [0x08, 0x81, 0x01];

const SET_FEATURE: usize = 0x06;
const GET_FEATURE: usize = 0x07;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reading {
    Level {
        percent: u8,
        charging: bool,
    },
    /// The receiver is there, but the mouse gave no usable answer.
    NoAnswer,
    NoPermission,
    NotConnected,
}

pub fn read_battery() -> Reading {
    let Some((path, product)) = find_device(Path::new("/sys")) else {
        return Reading::NotConnected;
    };
    let device = match OpenOptions::new().read(true).write(true).open(path) {
        Ok(device) => device,
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Reading::NoPermission,
        Err(_) => return Reading::NoAnswer,
    };
    for _ in 0..3 {
        if let Ok(Some(percent)) = query(&device) {
            return Reading::Level {
                percent,
                charging: WIRED.contains(&product),
            };
        }
        sleep(Duration::from_millis(100));
    }
    Reading::NoAnswer
}

fn query(device: &File) -> io::Result<Option<u8>> {
    feature(device, SET_FEATURE, &mut battery_query())?;
    sleep(Duration::from_millis(50));
    let mut reply = [0; REPORT];
    let n = feature(device, GET_FEATURE, &mut reply)?;
    Ok(battery_percent(&reply[..n.min(REPORT)]))
}

unsafe extern "C" {
    fn ioctl(fd: i32, request: c_ulong, ...) -> i32;
}

/// `HIDIOCSFEATURE` / `HIDIOCGFEATURE` from linux/hidraw.h.
const fn feature_request(nr: usize) -> c_ulong {
    ((3 << 30) | (REPORT << 16) | ((b'H' as usize) << 8) | nr) as c_ulong
}

fn feature(device: &File, nr: usize, report: &mut [u8; REPORT]) -> io::Result<usize> {
    // The request type is c_ulong on glibc and c_int on musl; both read the
    // low 32 bits, which hold the whole request.
    // SAFETY: the request encodes REPORT as the buffer size, which is exactly
    // the length of `report`, and the buffer outlives the call.
    let n = unsafe { ioctl(device.as_raw_fd(), feature_request(nr), report.as_mut_ptr()) };
    if n < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(n as usize)
    }
}

fn battery_query() -> [u8; REPORT] {
    let mut report = [0; REPORT];
    let payload = &mut report[1..];
    payload[1..4].copy_from_slice(&BATTERY_COMMAND);
    let checksum: u16 = payload[..PAYLOAD - 2].iter().map(|&b| u16::from(b)).sum();
    payload[PAYLOAD - 2..].copy_from_slice(&checksum.to_le_bytes());
    report
}

/// The reply repeats the command, then carries the percentage.
fn battery_percent(reply: &[u8]) -> Option<u8> {
    if reply.get(2..5)? != BATTERY_COMMAND {
        return None;
    }
    // A mouse at 0% could not answer, so 0 means "unknown".
    reply.get(7).copied().filter(|p| (1..=100).contains(p))
}

fn find_device(sysfs: &Path) -> Option<(PathBuf, u32)> {
    let nodes = fs::read_dir(sysfs.join("class/hidraw")).ok()?;
    nodes
        .flatten()
        .filter_map(|node| {
            let (rank, product) = matching_product(&node.path())?;
            Some((rank, Path::new("/dev").join(node.file_name()), product))
        })
        .min()
        .map(|(_, path, product)| (path, product))
}

fn matching_product(node: &Path) -> Option<(usize, u32)> {
    let hid = fs::canonicalize(node.join("device")).ok()?;
    let uevent = fs::read_to_string(hid.join("uevent")).ok()?;
    let id = uevent.lines().find_map(|l| l.strip_prefix("HID_ID="))?;
    let mut parts = id.split(':').skip(1).map(|p| u32::from_str_radix(p, 16));
    let vendor = parts.next()?.ok()?;
    let product = parts.next()?.ok()?;
    let rank = WIRED.iter().chain(&RECEIVERS).position(|&p| p == product)?;
    let interface = fs::read_to_string(hid.parent()?.join("bInterfaceNumber")).ok()?;
    let interface = u32::from_str_radix(interface.trim(), 16).ok()?;
    (vendor == VENDOR && interface == INTERFACE).then_some((rank, product))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// Captured from a Pulsar X3 on a 1K Dongle (3710:5402).
    const REPLY_90: [u8; 16] = [0, 1, 8, 0x81, 1, 0, 0, 0x5a, 0, 0, 0, 0, 0, 0, 0, 0];

    #[test]
    fn builds_the_query() {
        let q = battery_query();
        assert_eq!(q[..6], [0, 0, 0x08, 0x81, 0x01, 0]);
        assert_eq!(q[63..], [0x8a, 0x00]);
    }

    #[test]
    fn request_numbers_match_the_kernel_header() {
        assert_eq!(feature_request(SET_FEATURE), 0xC041_4806);
        assert_eq!(feature_request(GET_FEATURE), 0xC041_4807);
    }

    #[test]
    fn reads_a_real_reply() {
        assert_eq!(battery_percent(&REPLY_90), Some(90));
    }

    #[test]
    fn rejects_unusable_replies() {
        let with = |i: usize, v: u8| {
            let mut r = REPLY_90;
            r[i] = v;
            battery_percent(&r)
        };
        assert_eq!(with(7, 0), None);
        assert_eq!(with(7, 101), None);
        assert_eq!(with(3, 0x82), None, "reply to another command");
        assert_eq!(battery_percent(&REPLY_90[..6]), None);
        assert_eq!(battery_percent(&[]), None);
    }

    fn add_node(root: &Path, name: &str, id: &str, interface: &str) {
        let usb = root.join("devices").join(name);
        let hid = usb.join("hid");
        fs::create_dir_all(&hid).unwrap();
        fs::write(hid.join("uevent"), format!("DRIVER=x\nHID_ID={id}\n")).unwrap();
        fs::write(usb.join("bInterfaceNumber"), format!("{interface}\n")).unwrap();
        let node = root.join("class/hidraw").join(name);
        fs::create_dir_all(&node).unwrap();
        symlink(&hid, node.join("device")).unwrap();
    }

    #[test]
    fn picks_the_query_interface_and_prefers_the_cable() {
        let root = std::env::temp_dir().join(format!("pulsar-battery-{}", std::process::id()));
        assert_eq!(find_device(&root), None);
        add_node(&root, "hidraw0", "0003:0000046D:0000C52B", "03");
        add_node(&root, "hidraw1", "0003:00003710:00005402", "00");
        assert_eq!(find_device(&root), None);
        add_node(&root, "hidraw2", "0003:00003710:00005402", "03");
        assert_eq!(find_device(&root), Some(("/dev/hidraw2".into(), 0x5402)));
        add_node(&root, "hidraw3", "0003:00003710:00003409", "03");
        assert_eq!(find_device(&root), Some(("/dev/hidraw3".into(), 0x3409)));
        fs::remove_dir_all(root).unwrap();
    }
}
