#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Hiroki Kawakami
#
# Generates crates/lorius-gfx/src/generated from the Slang sources. With --check, only tells
# whether it is up to date. Either way, makes sure the sources compile for every target.

set -euo pipefail

cd "$(dirname "$0")/../crates/lorius-gfx"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir "$work/generated"

compile() {
    slangc shaders/canvas.slang -line-directive-mode none -warnings-as-errors all "$@"
}

compile -target metal -o "$work/generated/canvas.metal"
compile -target spirv -fvk-invert-y -o "$work/canvas.spv"
compile -target wgsl -o "$work/canvas.wgsl"
for name in shape sprite; do
    for stage in vertex fragment; do
        compile -target hlsl -profile sm_5_0 -entry "${name}_$stage" -stage "$stage" \
            -o "$work/generated/${name}_$stage.hlsl"
    done
done

if [ "${1:-}" = "--check" ]; then
    diff -ru src/generated "$work/generated"
else
    rm -rf src/generated
    cp -R "$work/generated" src/generated
fi
