#!/bin/sh
# Writes release.txt and release.txt.sig, which the updater checks.
# Usage: sign-release.sh VERSION PROGRAM PRIVATE_KEY_FILE
set -eu
printf 'pulsar-battery-icon release\nversion %s\nsha256 %s\n' \
  "$1" "$(sha256sum "$2" | cut -d ' ' -f 1)" > release.txt
openssl pkeyutl -sign -rawin -inkey "$3" -in release.txt -out release.txt.sig
