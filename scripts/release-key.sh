#!/bin/sh
# Prints the public half of an Ed25519 private key (PEM on stdin) in hex.
set -eu
openssl pkey -pubout -outform DER | tail -c 32 | od -An -v -tx1 | tr -d ' \n'
