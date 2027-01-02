# mterm

[မြန်မာဘာသာ](README.my.md)

A small, native terminal that draws Burmese properly and still keeps columns
lined up. It runs your normal shell. No browser inside.

![Burmese file names, a table with Burmese city names in straight columns, and Burmese sentences](pictures/burmese.png)

It has tabs and panes, with the shortcuts of iTerm2. The tabs show what coding agents and
scripts are doing:

![A window with three panes and four tabs. The tabs say working, waiting and done](pictures/panes.png)

## Install

The packages are for 64-bit Intel and AMD computers. mterm is then in your app menu.

**Ubuntu 22.04, Debian 12, or newer:**

```bash
sudo wget -O /etc/apt/sources.list.d/mterm.sources https://wathon.github.io/mterm/mterm.sources
sudo apt update
sudo apt install mterm
```

**Fedora:**

```bash
sudo curl -o /etc/yum.repos.d/mterm.repo https://wathon.github.io/mterm/dnf/mterm.repo
sudo dnf install mterm
```

The first time, dnf asks whether to accept the key of this list. Its number is `0xBE744DED`.

New versions then come with your other updates.

To remove mterm, run `sudo apt remove mterm` and `sudo rm /etc/apt/sources.list.d/mterm.sources`,
or `sudo dnf remove mterm` and `sudo rm /etc/yum.repos.d/mterm.repo`. If you ran the script
for GNOME's keys, undo that first (see below).

Zsh needs `setopt COMBINING_CHARS` in `~/.zshrc`.

If something looks wrong on Wayland, try X11 mode: `WAYLAND_DISPLAY= mterm`

### Or build it yourself (Ubuntu 24.04 or newer)

```bash
sudo apt install git rustup build-essential pkg-config fonts-noto-core libxkbcommon-x11-0
rustup default stable
git clone https://github.com/Wathon/mterm.git
cd mterm
./install.sh
```

This adds mterm to your app menu. To update later, run `git pull` and then
`./install.sh` again. To start it from another terminal, run `~/.cargo/bin/mterm`.

If you also install the package, remove this one first, or the app menu keeps starting it.

To remove mterm:

```bash
./gnome-keys.sh undo  # only if you ran gnome-keys.sh before
cargo uninstall mterm
rm ~/.local/share/applications/mterm.desktop
rm ~/.local/share/icons/hicolor/scalable/apps/mterm.svg
```

## Keys

These are iTerm2's shortcuts, with the Win key in place of ⌘. The keys under "Or"
do the same. To see the shortcuts inside mterm, press Win+/ or Ctrl+Shift+/.

The button with three lines in the title bar opens a menu with the most useful actions. When
it is open, the arrow keys and Enter work too, and Esc closes it. The + on the left opens a
new tab. In full screen the title bar is hidden. Press Win+Enter to go back.

![The menu, with the size of the text, tabs, panes, copy, paste, find and more](pictures/menu.png)

### Tabs and panes

| Keys | Or | Action |
|---|---|---|
| Win+T | Ctrl+Shift+T | New tab |
| Win+D * | Ctrl+Shift+D | New pane on the right |
| Win+Shift+D | | New pane below |
| Win+Shift+] / [ | Ctrl+Tab / Ctrl+Shift+Tab | Next / previous tab |
| Win+1 to 9 * | Click the tab | Go to that tab |
| Win+] / [ | Ctrl+Shift+] / [ | Next / previous pane |
| Win+Alt+arrows * | Click the pane | Go to the pane on that side |
| Win+Ctrl+arrows | Drag the line | Move the line between panes |
| Win+Shift+Enter | | Show only this pane, and then all of them again |
| Win+W | Ctrl+Shift+W | Close the pane |
| Win+Alt+W | Middle-click the tab | Close the tab |
| Win+Shift+W | | Close the window |
| Win+N * | Ctrl+Shift+N | New window |

New tabs, panes and windows open in the folder you are in.

### Text

| Keys | Or | Action |
|---|---|---|
| Win+C | Ctrl+Shift+C | Copy |
| Win+V * | Ctrl+Shift+V | Paste |
| Win+A * | Ctrl+Shift+A | Select everything, with the history |
| Win+F | Ctrl+Shift+F | Find text |
| Win+G | Ctrl+Shift+G, or Enter in the search field | Find the next one, further up |
| Win+Shift+G | Shift+Enter in the search field | Find the one below |
| Win+E | Ctrl+Shift+E | Find the selected text |
| Win+K | Ctrl+Shift+K | Clear the screen and the history |
| Win+Enter | Ctrl+Shift+Enter | Full screen, and back |
| Win++ | Ctrl++ | Bigger text |
| Win+- | Ctrl+- | Smaller text |
| Win+0 * | Ctrl+0 | Normal text |
| Ctrl+Shift+↑ / ↓ | | Scroll one line |
| Shift+PageUp / PageDown | | Scroll one page |
| Ctrl+Shift+Home / End | | Go to the top / bottom |
| Double / triple click | | Select a word / line |
| Alt + drag | Shift + drag | Select text inside vim, htop and similar |
| Right click | | Copy the selected text. If nothing is selected, paste |
| Ctrl + click | | Open a link in your browser |

The right click works in all programs, also in those that use the mouse themselves, such
as Claude Code. If you have just selected text inside such a program, it gets the first
right click, and the next one pastes. Ctrl + right click is always for the program, for
example for a menu in tmux.

### Finding text

Win+F searches the pane you are in, with its history of 5000 lines. It starts with the
newest text and goes up. Esc closes the search field.

- Small letters also find capital letters. If you type a capital letter, capitals have to
  match exactly.
- Burmese is found in whatever order its vowels and signs were typed.
- What you found stays selected, so Win+C copies it.
- Programs that fill the screen keep their history to themselves, so mterm finds only what
  they show. In Claude Code's full-screen mode, press Ctrl+O and then `/` to search the
  whole conversation, or Ctrl+O and then `[` to search it with Win+F.

### Opening links

Hold Ctrl and move the mouse over a web address. mterm underlines it and shows at the
bottom where it leads. Click to open it in your browser.

- This also works in programs that use the mouse themselves, such as Claude Code.
- It works for links that are hidden behind other words, and for long addresses that go
  on in the next row.
- Burmese text right after an address is not a part of it, as in `https://example.com/docsကို`.
- Only web addresses open (`https` and `http`). Links to files do not.

### Keys that GNOME takes

GNOME takes the keys marked * before mterm can see them. To give them to mterm:

```bash
/usr/share/mterm/gnome-keys.sh  # from the package
./gnome-keys.sh                 # if you built mterm yourself
```

This changes the whole desktop: Win+1 to 9 no longer open apps from the dock. You can
still use Win+M for notifications, Win twice for all apps, Ctrl+Win+D for the desktop,
and Ctrl+Alt+← / → for workspaces. The same script with `undo`
after it gives all keys back to GNOME.

GNOME also moves windows with Win and the arrows, so scrolling uses Ctrl+Shift. It moves
them with Win and the mouse too, so links open with Ctrl.
Ctrl+Shift+- is left alone because it means "undo" in Claude Code and in shells.
Programs that fill the screen, such as vim, get the scrolling keys themselves.

## When an agent needs you

Claude Code and some other coding agents say what they are doing. mterm shows it in
the tab, or in front of the window's title if there is only one tab:

| Word | Colour | Meaning |
|---|---|---|
| working | orange | Busy, sometimes with a percentage |
| waiting | blue | It needs your approval, an answer or a login |
| done | green | Finished. Goes away when you type in that pane |
| error | red | Stopped. Goes away when you type in that pane |

If a tab has several panes, it shows the most urgent one.

When an agent is waiting, done or has stopped, and you cannot see its pane, mterm also
tells you: with a short note if you are in another tab, and with a desktop notification
if you are in another program. Click the notification to go to that tab. To turn
notifications off, open GNOME's settings, then Notifications, then mterm.

Agents need no setup for this. Claude Code can do it since version 2.1.295, also on
servers you connect to with `ssh`, but not inside `tmux`. Scripts can use it too:

```bash
status() { printf '\033]7501;state=%s\007' "$1"; }
status working; make; status done
```

This is the open [Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status).

## How it works

| File | What it does |
|---|---|
| `src/settings.rs` | Fonts, sizes and colours. Start here, then install again. |
| `src/burmese.rs` | Finds Burmese phrases and fits them to their columns |
| `src/text.rs` | Finds fonts, shapes text, turns letters into pixels |
| `src/screen.rs` | Draws panes, tabs, the search field, the help and messages |
| `src/tabs.rs` | The tabs, and where the panes in each of them go |
| `src/pane.rs` | One pane: a shell and what it shows |
| `src/find.rs` | Finds text in a pane and its history |
| `src/links.rs` | Finds web addresses in a pane, and opens them in your browser |
| `src/front.rs` | Lets the browser come to the front on Wayland |
| `src/header.rs` | The title bar and its buttons |
| `src/menu.rs` | The menu in the title bar |
| `src/keys.rs` | The shortcuts and their help. Turns other keys into bytes, and cleans pasted text |
| `src/clipboard.rs` | Copy and paste on Wayland and X11 |
| `src/shell.rs` | Starts the shell, and listens to what programs in it print |
| `src/status.rs` | Understands what programs say about their work |
| `src/notify.rs` | Shows notifications on the desktop |
| `src/main.rs` | The window, mouse and events |
| `install.sh` | Installs mterm and adds it to the app menu |
| `mterm.desktop`, `mterm.svg` | The entry in the app menu, and its icon |
| `README.my.md` | A shorter version of this file in Burmese |
| `pictures/` | The pictures in both of them |
| `package.sh` | Builds the .deb and .rpm packages. `Cargo.toml` says what is in them |
| `.github/workflows/release.yml` | Builds the packages on GitHub, and publishes them for each version |
| `apt-list.sh`, `dnf-list.sh` | Make the signed package lists for apt and dnf |
| `.github/workflows/lists.yml` | Puts those lists on GitHub Pages after each release |
| `snap/` | Builds the snap package, which is not in the Snap Store yet |
| `gnome-keys.sh` | Gives mterm the Win keys that GNOME uses |

Libraries doing the heavy work: `alacritty_terminal` (the terminal engine from
Alacritty), `harfrust` (font shaping, a Rust port of HarfBuzz), `swash` (letter
drawing), `winit` and `softbuffer` (the window).

## Security

- All of this project's own code is safe Rust, except in three small places: one in
  `clipboard.rs`, one in `shell.rs` that lets mterm hear what agents say, and one in
  `front.rs` that lets your browser come to the front. The libraries contain some unsafe
  code of their own.
- Programs in the terminal, including ones on servers you connect to, can put
  text on your clipboard, but only from the pane you are typing in, and mterm shows
  a note each time. They cannot ask mterm what is on it.
- A program can hide one address behind another. So mterm opens a link only when you
  click it with Ctrl, and while you hold Ctrl it shows where the link really goes, or
  the start of it if it is long. It opens web addresses only, because other kinds can
  start programs on your computer.
- Any program can say that it is an agent that waits for you, and choose its name and
  words. So the text of a notification starts with the folder it comes from, and with
  the tab if there are several. A window shows at most one every 5 seconds, without
  hidden characters, links or formatting.
- Hidden control characters are removed from pasted text, so a paste cannot
  press keys or run a command by itself in shells that support safe pasting
  (zsh and bash do).
- A terminal cannot protect you from the commands you run. They have your full
  access, as in any terminal.

Check the libraries for known problems from time to time:

```bash
cargo install cargo-audit --locked
cargo audit
```

On 26 December 2026 this found no vulnerabilities, and one library (`ttf-parser`)
that is no longer maintained.

## Known limits

- A long Burmese word can split in the middle of a syllable at the right edge.
- Long phrases are squeezed to roughly 80-85% width, and short ones may be
  widened by up to 15% (`MAX_STRETCH`).
- If a program breaks a long address into several lines itself, only the line you click
  opens, unless the program marks it as a link. Claude Code does.
- Search finds plain text, not patterns (regular expressions).
- If several mterm windows are open, a click on a notification brings the one you used
  last to the front. That may be a different one.
- Drawing uses the processor, not the graphics card.
- Programs that count Burmese differently from Linux will put the cursor in the
  wrong place.

`cargo test` checks the fitting, keyboard, paste, search, link, title bar, menu, tab, pane,
status and notification rules.
