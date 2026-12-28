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
for name in shape_vertex shape_fragment tile_vertex tile_fragment sprite_vertex sprite_fragment \
    yuv_fragment; do
    compile -target hlsl -profile sm_5_0 -entry "$name" -stage "${name#*_}" \
        -o "$work/generated/$name.hlsl"
done

if [ "${1:-}" = "--check" ]; then
    diff -ru src/generated "$work/generated"
else
    rm -rf src/generated
    cp -R "$work/generated" src/generated
fi
