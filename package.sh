#!/bin/sh
# Builds the .deb and .rpm packages. What goes into them is in Cargo.toml.
# They run only on systems as new as this one, or newer. So for others to use, build them on
# an old system, as .github/workflows/release.yml does.
set -eu
cd -- "$(dirname -- "$0")"

for tool in cargo-deb cargo-generate-rpm; do
    if ! command -v $tool >/dev/null; then
        echo "$tool is missing. Run: cargo install --locked cargo-deb cargo-generate-rpm" >&2
        exit 1
    fi
done

out=target/packages
rm -rf "$out"
mkdir -p "$out"
cargo build --release --locked
cargo deb --no-build --locked --output "$out/"
cargo generate-rpm --output "$out/"
ls -l "$out"
