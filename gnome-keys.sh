#!/bin/sh
# Gives mterm the Win keys that GNOME uses. This changes the whole desktop.
# `./gnome-keys.sh undo` sets them back to the way GNOME comes.
set -eu

undo="$*"
case "$undo" in
    '' | undo) ;;
    *) echo "Use ./gnome-keys.sh or ./gnome-keys.sh undo" >&2; exit 1 ;;
esac

# The group, the setting, and what is left of it.
change() {
    if [ -n "$undo" ]; then
        gsettings reset "$1" "$2"
    else
        gsettings set "$1" "$2" "$3"
    fi
}

shell=org.gnome.shell.keybindings
windows=org.gnome.desktop.wm.keybindings
dock=org.gnome.shell.extensions.dash-to-dock

change $shell toggle-message-tray "['<Super>m']" # Win+V
change $shell focus-active-notification "[]"     # Win+N
change $shell toggle-application-view "[]"       # Win+A
change $windows show-desktop "['<Primary><Super>d', '<Primary><Alt>d']" # Win+D

# Win+Alt+arrows
change $windows switch-to-workspace-left "['<Super>Page_Up', '<Super>KP_Prior', '<Control><Alt>Left']"
change $windows switch-to-workspace-right "['<Super>Page_Down', '<Super>KP_Next', '<Control><Alt>Right']"
change $shell shift-overview-up "[]"
change $shell shift-overview-down "[]"

# Win+0 to 9, in GNOME and in Ubuntu's dock
for number in 1 2 3 4 5 6 7 8 9; do
    change $shell "switch-to-application-$number" "[]"
done
if gsettings list-keys $dock >/dev/null 2>&1; then
    change $dock hot-keys false
fi

if [ -n "$undo" ]; then
    echo "GNOME has its Win keys back."
else
    echo "mterm has the Win keys now. To undo this, run: ./gnome-keys.sh undo"
fi
