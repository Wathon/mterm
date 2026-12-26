# mterm

A small, native terminal that draws Burmese properly and still keeps columns
lined up. It runs your normal shell. No browser inside.

## Install (Ubuntu 24.04 or newer)

```bash
sudo apt install git rustup build-essential pkg-config fonts-noto-core libxkbcommon-x11-0
rustup default stable
git clone https://github.com/Wathon/mterm.git
cd mterm
./install.sh
```

This adds mterm to your app menu. To update later, run `git pull` and then
`./install.sh` again. To start it from another terminal, run `~/.cargo/bin/mterm`.

Zsh needs `setopt COMBINING_CHARS` in `~/.zshrc`.

If something looks wrong on Wayland, try X11 mode:
`WAYLAND_DISPLAY= ~/.cargo/bin/mterm`

To remove mterm:

```bash
cargo uninstall mterm
rm ~/.local/share/applications/mterm.desktop
rm ~/.local/share/icons/hicolor/scalable/apps/mterm.svg
```

## Keys

| Keys | Action |
|---|---|
| Ctrl+Shift+C / Ctrl+Shift+V | Copy / paste |
| Ctrl+Shift+N | New window in the same folder |
| Double / triple click | Select a word / line |
| Shift + drag | Select text inside vim, htop and similar |

## How it works

| File | What it does |
|---|---|
| `src/settings.rs` | Fonts, sizes and colours. Start here, then install again. |
| `src/burmese.rs` | Finds Burmese phrases and fits them to their columns |
| `src/text.rs` | Finds fonts, shapes text, turns letters into pixels |
| `src/screen.rs` | Draws the whole window |
| `src/keys.rs` | Turns key presses into bytes, and cleans pasted text |
| `src/clipboard.rs` | Copy and paste on Wayland and X11 |
| `src/shell.rs` | Starts the shell |
| `src/main.rs` | The window, mouse and events |
| `install.sh` | Installs mterm and adds it to the app menu |

Libraries doing the heavy work: `alacritty_terminal` (the terminal engine from
Alacritty), `harfrust` (font shaping, a Rust port of HarfBuzz), `swash` (letter
drawing), `winit` and `softbuffer` (the window).

## Security

- All of this project's own code is safe Rust, except one line in
  `clipboard.rs`. The libraries contain some unsafe code of their own.
- Programs in the terminal, including ones on servers you connect to, can put
  text on your clipboard, but only while the window is focused, and mterm shows a
  note each time. They cannot ask mterm what is on it.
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
- No tabs, search or clickable links yet.
- Drawing uses the processor, not the graphics card.
- Programs that count Burmese differently from Linux will put the cursor in the
  wrong place.

`cargo test` checks the fitting, keyboard and paste rules.
