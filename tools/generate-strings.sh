#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Hiroki Kawakami
#
# Generates crates/lorius-ui/src/generated/strings.rs from what Lorius says in English, which is in
# crates/lorius-build/strings/en.ncl. With --check, only tells whether it is up to date.

set -euo pipefail

cd "$(dirname "$0")/../crates"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

cargo run -q -p lorius-build --example generate-strings >"$work/strings.rs"
rustfmt --edition 2024 "$work/strings.rs"

if [ "${1:-}" = "--check" ]; then
    diff -u lorius-ui/src/generated/strings.rs "$work/strings.rs"
else
    mkdir -p lorius-ui/src/generated
    cp "$work/strings.rs" lorius-ui/src/generated/
fi
