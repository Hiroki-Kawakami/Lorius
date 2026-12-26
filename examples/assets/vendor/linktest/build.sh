#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Hiroki Kawakami
#
# Builds the library for macOS, under a name of its own that is not where the app has it.

set -euo pipefail

cd "$(dirname "$0")"
unset DEVELOPER_DIR SDKROOT
/usr/bin/xcrun clang -Os -arch arm64 -arch x86_64 -mmacosx-version-min=11.0 \
    -dynamiclib -install_name /usr/local/lib/liblinktest.dylib -o liblinktest.dylib linktest.c
