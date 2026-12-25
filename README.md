# pulsar-battery-icon

A tiny KDE tray icon for the battery level of the Pulsar X3 mouse. It reads the
level through the USB receiver, shows it when you hover over the icon, and sends
one notification when the battery reaches 20%.

- Written in Rust, one static file, about 3 MB of memory.
- Reads the battery every 5 minutes and sleeps in between. Click the icon to
  read it right away.
- Hides behind the tray's arrow while the mouse is not connected.

## Install

```
curl -fsSL https://raw.githubusercontent.com/wolfedme/pulsar-battery-icon/main/install.sh | sh
```

This installs the program to `/opt/pulsar-battery`, starts it now and at login,
and adds a udev rule so it can read the battery without root. It asks for your
password for the folder and the rule. Running it again replaces an older
version, even while that one is running.

Run it as your normal user, without `sudo`.

`/opt/pulsar-battery/pulsar-battery uninstall` removes everything.

To install by hand instead, download `pulsar-battery` from the
[latest release](https://github.com/wolfedme/pulsar-battery-icon/releases/latest)
and run `chmod +x pulsar-battery && ./pulsar-battery install`.

## Updates

The app asks GitHub for a new release once a day. When there is one, its menu
shows "Update to version ...". One click installs it and restarts the icon, with
no password needed. `/opt/pulsar-battery/pulsar-battery update` does the same.

Releases are signed. The app only installs a release that was signed with the
same key as itself.

## Supported devices

| USB ID | Device | Tested |
| --- | --- | --- |
| 3710:5402 | Pulsar 1K Dongle | battery reading |
| 3710:5403 | Pulsar X3 receiver | no |
| 3710:3409, 3710:3410 | Pulsar X3 on its cable | no |

If the level looks wrong, `pulsar-battery status` prints the current reading.

## Development

`cargo run --example demo` shows the icon with made-up readings, no mouse needed.

### Releasing

1. Raise `version` in `Cargo.toml` and run `cargo build` to update `Cargo.lock`.
2. On the default branch, start the **Release** workflow in the Actions tab.

The workflow needs the repository secret `RELEASE_KEY`, an Ed25519 private key
made with `openssl genpkey -algorithm ed25519`. Keep a copy: installed apps
reject releases signed with any other key.

The battery protocol was worked out by
[pulsar-x3-python](https://github.com/jonkristian/pulsar-x3-python) (MIT).
