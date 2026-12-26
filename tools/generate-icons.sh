#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Hiroki Kawakami
#
# Takes the icon font of lorius-kit from the Tabler Icons package, and generates
# crates/lorius-kit/src/generated/icons.rs from the names in it. With --check, only tells whether
# both are up to date.

set -euo pipefail

version=3.61.0
sha512=cd005f7fccfe33f794e58c60c4d23535e2a13167d50e284210b242f3c30a06179c9d980a7820eab745379bc4bf2587d3b0a9a392207f3eb8546aa22cc2208d5b

cd "$(dirname "$0")/../crates/lorius-kit"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir "$work/fonts" "$work/generated"

curl -sSfL --max-time 120 -o "$work/package.tgz" \
    "https://registry.npmjs.org/@tabler/icons-webfont/-/icons-webfont-$version.tgz"
echo "$sha512  $work/package.tgz" | shasum -a 512 -c - >/dev/null
tar -xzf "$work/package.tgz" -C "$work"

cp "$work/package/dist/fonts/tabler-icons.woff2" "$work/fonts/tabler-icons.woff2"
cp "$work/package/LICENSE" "$work/fonts/Tabler-LICENSE.txt"

{
    echo "//! The icons of Tabler $version, by their names there. One that starts with a digit has a"
    echo "//! \`_\` before it, and \`_FILLED\` ends the names of filled ones."
    echo
    echo "use lorius_ui::Icon;"
    echo
    echo "const fn tabler(character: char) -> Icon {"
    echo "    Icon::new(\"tabler-icons\", character)"
    echo "}"
    echo
    awk '
        /^\.ti-[a-z0-9-]+:before/ {
            name = substr($1, 5)
            sub(/:before.*/, "", name)
            gsub(/-/, "_", name)
            if (name ~ /^[0-9]/) name = "_" name
        }
        /^ *content:/ && name != "" {
            code = $2
            gsub(/[^0-9a-f]/, "", code)
            printf "pub const %s: Icon = tabler(\x27\\u{%s}\x27);\n", toupper(name), code
            name = ""
        }
    ' "$work/package/dist/tabler-icons.css" | LC_ALL=C sort
} >"$work/generated/icons.rs"
rustfmt --edition 2024 "$work/generated/icons.rs"

if [ "${1:-}" = "--check" ]; then
    diff -u src/generated/icons.rs "$work/generated/icons.rs"
    for file in "$work"/fonts/*; do
        cmp "fonts/$(basename "$file")" "$file"
    done
else
    cp "$work/generated/icons.rs" src/generated/
    cp "$work"/fonts/* fonts/
fi
