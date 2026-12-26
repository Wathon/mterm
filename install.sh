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

# The name of this file must match the window name in src/main.rs. The menu does not look in
# cargo's folder, so it needs the full path.
cat > "$data/applications/mterm.desktop" <<END
[Desktop Entry]
Type=Application
Name=mterm
GenericName=Terminal
Comment=A small terminal that draws Burmese properly
Keywords=shell;prompt;command;commandline;Burmese;Myanmar;
Categories=System;TerminalEmulator;
Exec="$program"
TryExec=$program
Icon=mterm
X-GNOME-UsesNotifications=true
END

echo "mterm is in your app menu."
