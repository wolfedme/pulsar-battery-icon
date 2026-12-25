#!/bin/sh
# Installs the latest release of pulsar-battery-icon, or replaces an older one:
#   curl -fsSL https://raw.githubusercontent.com/wolfedme/pulsar-battery-icon/main/install.sh | sh
set -eu

main() {
  if [ "$(uname -s) $(uname -m)" != "Linux x86_64" ]; then
    echo "Error: there is only a build for 64-bit Intel/AMD Linux" >&2
    exit 1
  fi
  dir=$(mktemp -d)
  trap 'rm -rf "$dir"' EXIT
  echo "Downloading the latest release"
  curl -fsSL -o "$dir/pulsar-battery" \
    https://github.com/wolfedme/pulsar-battery-icon/releases/latest/download/pulsar-battery
  chmod +x "$dir/pulsar-battery"
  "$dir/pulsar-battery" install
}

# Called last, so that a partly downloaded script does nothing.
main
