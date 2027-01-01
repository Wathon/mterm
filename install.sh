#!/bin/sh
# Installs mterm and adds it to the app menu. Run it again to update.
set -eu
cd -- "$(dirname -- "$0")"

cargo install --path . --locked

program="${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}/bin/mterm"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
if [ ! -x "$program" ]; then
    echo "mterm was not found at $program, so it was not added to the app menu." >&2
    exit 1
fi

mkdir -p "$data/applications" "$data/icons/hicolor/scalable/apps"
cp mterm.svg "$data/icons/hicolor/scalable/apps/mterm.svg"
touch "$data/icons/hicolor" # tells the desktop to look for new icons

# The menu does not look in cargo's folder, so it needs the full path.
{
    grep -v '^Exec=\|^TryExec=' mterm.desktop
    echo "Exec=\"$program\""
    echo "TryExec=$program"
} > "$data/applications/mterm.desktop"

echo "mterm is in your app menu."
