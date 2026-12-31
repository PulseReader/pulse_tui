<p align="center">
  <img src="docs/logo.svg" alt="PulseReader logo" width="96">
</p>

<h1 align="center">pulse_tui</h1>

<p align="center">PulseReader in a terminal. It opens log files and folders on your computer, on a server over SSH or in cloud storage, follows new lines, and lets you search, filter and copy them.</p>

<p align="center">
  <img src="docs/tui.png" alt="pulse-tui showing a search for timeout across five files, with a timeline, levels, files and the chosen line's details" width="100%">
</p>

It installs on its own as one program, `pulse-tui`. You don't need the PulseReader app or Rust, and it doesn't share the app's projects or saved passwords.

## Install

With [Homebrew](https://brew.sh), on macOS or Linux:

```sh
brew install pulsereader/tap/pulse-tui
```

`brew upgrade pulse-tui` updates it and `brew uninstall pulse-tui` removes it.

Without Homebrew:

```sh
curl -fsSL https://raw.githubusercontent.com/PulseReader/pulse_tui/main/install.sh | sh
```

This puts `pulse-tui` in `~/.local/bin`. To put it somewhere else, or to get a particular version:

```sh
curl -fsSL https://raw.githubusercontent.com/PulseReader/pulse_tui/main/install.sh | PULSE_TUI_INSTALL=/usr/local/bin PULSE_TUI_VERSION=0.2.0 sh
```

The macOS build runs on Apple silicon and Intel. The Linux builds are for x86_64 and arm64 and need glibc 2.17 or newer, which covers most distributions. You can also download the archive from the releases page and unpack it yourself. On a Mac, prefer the install command: macOS may block a copy downloaded in a browser, because the build isn’t notarized.

If you used the install command, run it again to update, and delete the program to remove it. Either way, its data folder stays until you delete it (see below).

## Use

```sh
pulse-tui /var/log/myapp            # a folder
pulse-tui api.log worker.log        # files
pulse-tui deploy@web1:/var/log/api  # a folder or file on a server
pulse-tui s3://acme-logs/api        # a folder or file in cloud storage
pulse-tui --save api ~/logs/api     # open and save as a project
pulse-tui -p api                    # open a saved project
pulse-tui                           # start on your saved projects
```

| Option | What it does |
| --- | --- |
| `-p`, `--project NAME` | Open a saved project |
| `--save NAME` | Save what you open as a project |
| `--projects` | List saved projects |
| `--forget NAME` | Delete a saved project |
| `--all` | Load whole logs |
| `-n`, `--lines N` | Load the last N lines of each log |
| `-i`, `--key FILE` | Sign in to servers with this private key |
| `--password` | Sign in to servers with a password |
| `--utc` | Show times in UTC |
| `--no-mouse` | Leave the mouse to the terminal, so you can select text the usual way |

A log means a file and its rotations, such as `app.log`, `app.log.1` and `app.log.2.gz`. Files ending in `.gz`, `.zst`, `.lz4` and `.xz` are read as they are. JSON, syslog, logfmt and console formats are recognised line by line.

Opening a folder opens the files that look like logs. If none do, or there are more than 20, you pick them from a list.

Only the last 10,000 lines of each log are loaded at first, so even a very large log opens at once. Press `e` for older lines, or `A` to load everything.

## The screen

| Part | What you can do there |
| --- | --- |
| Tabs | Switch, close with `×`, open more with `+` |
| Search box | Search as you type, step through matches with `↑` `↓`, switch regex (`.*`) and case (`Aa`) |
| Toolbar | Time range, only matches, follow, columns, details, open, commands, help |
| Timeline | See when lines and errors happened, click to jump there, drag to show only that time |
| Levels and Files | Tick or untick to show or hide, or show only one |
| Logs | Select lines, open one, right-click for actions |
| Details | Every field of the selected line. Click a field to show only lines with that value |
| Status bar | What's filtered, each with a `×` to undo it, and the state of the connection |

The side panels need a window at least 90 columns wide. The details panel sits on the right from 140 columns, and below the log in a narrower window that's tall enough. In a small window, `gl` and `gf` open levels and files as lists.

To hide a column, press `Columns` in the toolbar (or `gc`) and untick Time, Level, File or Fields. The message always stays. The File column only appears when there are two or more files. The status bar shows how many columns are hidden, with a `×` that brings them all back. `pulse-tui` remembers the choice for next time.

## Mouse

| Action | What it does |
| --- | --- |
| Click | Select a line, tick a box, press a button |
| Double-click | Open the whole line |
| Right-click | Actions for the line, level, file, field, tab or time under the pointer. From the keyboard: `.`, `Shift-F10` or `Menu` |
| Drag | Select several lines, or a time range on the timeline |
| Wheel | Scroll whatever is under the pointer |

Pointing at something shows what a click will do in the bottom line. In most terminals, holding `Shift` while dragging uses the terminal's own text selection instead. `--no-mouse` leaves the mouse to the terminal altogether.

## Keys

The keys follow vim, and you can [change them](#changing-keys). Press `F1` or `g?` to see them inside the program. `Ctrl-P` lists every command; type a few letters and press `Enter`.

| Move | |
| --- | --- |
| `j` `k` `↑` `↓` | One line. Type a number first to repeat, as in `5j` |
| `gg` `G` | First line, newest line. `12G` or `:12` goes to line 12 |
| `50%` | Halfway through (any number works) |
| `Ctrl-D` `Ctrl-U` | Half a page |
| `Ctrl-F` `Ctrl-B` `PgDn` `PgUp` `Space` | A page |
| `Ctrl-E` `Ctrl-Y` | Scroll without moving the selection |
| `H` `M` `L` | Top, middle, bottom line on screen |
| `zt` `zz` `zb` | Put this line at the top, middle, bottom |
| `h` `l` `←` `→` | Scroll sideways. `0` and `$` go to the start and end of the line |
| `F` | Follow new lines on or off |
| `e` | Load older lines |
| `A` | Load whole logs |

| Buttons and panels | |
| --- | --- |
| `Tab` `Shift-Tab` | Next or previous panel or button: log, levels, files, details, status bar, tabs, toolbar, timeline |
| `Enter` `Space` | Press the button |
| `h` `l` | The button beside it |
| `Esc` | Back to the panel |
| `Ctrl-W` then `h` `j` `k` `l` | Move between panels. `Ctrl-W w` goes to the next one |
| On the timeline | `h` `l` move, `Enter` goes there, `v` starts a range and `Enter` shows only that time |

| Find | |
| --- | --- |
| `/` `?` | Search towards newer lines, or older (`Ctrl-R` regex, `Ctrl-T` match case). `Enter` keeps it, `Esc` cancels |
| `n` `N` | Next match the same way, or the other way |
| `m` | Show only matches |
| `t` | Time range |
| `s` `+` `-` | Lines around this one, wider, narrower |
| `gl` `f` | Levels, files |
| `g1`–`g5` `g0` | Show or hide a level: Fatal to Debug, then Other |
| `Esc` | Undo the last of these |

| Read | |
| --- | --- |
| `Enter` | The whole line and its fields |
| `.` `Shift-F10` `Menu` | Right-click: actions for what has focus. That is this line, or the chosen level, file, field, tab or time |
| `v` `V` | Select lines |
| `y` `3yy` | Copy the message, or three messages |
| `Y` | Copy the line as written |
| `i` `b` | Details panel, side panels |
| `gc` | Choose columns |
| `w` | Wrap long lines |
| `x` | Show or hide fields |
| `u` | Local time or UTC |

| In a side panel | |
| --- | --- |
| `j` `k` `gg` `G` | Move |
| `Space` | Show or hide |
| `Enter` | Show only this one |
| `a` | Show all |
| `1`–`5` `0` | In Levels, show or hide that level |
| `Esc` `h` `l` | Back to the log |

In the details panel, `Enter` shows only the lines with the chosen field's value, and `y` copies the value.

| Commands | |
| --- | --- |
| `:q` `:qa` | Close the tab, quit |
| `:e PATH` | Open a path. `:e` alone browses |
| `:w NAME` | Save the tab as a project |
| `:tabn` `:tabp` | Next tab, previous tab |
| `:42` `:$` | Go to line 42, or the newest |
| `:noh` | Clear the search |
| `:time 2h` | Set a time range |
| `:set notime` | Hide a column (also `nolevel`, `nofile`, `nofields`). Leave out `no` to show it |
| `:set wrap` | Also `utc`, `follow` and `ic` (ignore case) |

`Tab` completes a command.

| Logs | |
| --- | --- |
| `o` | Open a file, folder or server path |
| `gt` `gT` `]` `[` | Next tab, previous tab |
| `c` | Close this tab |
| `S` | Save this tab as a project |
| `p` | Saved projects |
| `r` `D` | Reconnect, disconnect |
| `gk` `:keys` | [Change keys](#changing-keys) |
| `q` | Quit |

The open window lists the logs in a folder: click or `Space` to tick some, `Enter` to open, `→` and `←` to go into a folder and back. You can also type a path or `user@host:/path` there.

Plain words are highlighted where they appear. Step through them with `n` and `N`, or press `m` to see only those lines. Conditions on fields narrow the list straight away: `level=error`, `status>=500`, `ms>1000`, `user!=42`, `msg="timed out"`. With regex on, these still work as conditions and only the rest of what you type is the pattern.

Press `t` to pick a time range, or type one there: `15m`, `2h`, `10:00 to 11:00`, `since 9:00`, `until 2026-12-25 11:00`, a date, or `all`.

Copying uses your computer's clipboard. Over SSH it goes through the terminal, so your terminal has to allow that (OSC 52); inside tmux it goes to the tmux buffer.

### Changing keys

Press `gk` or type `:keys`. Choose a command, press `Enter`, press the new key, then `Enter` again.

| Key | In that list |
| --- | --- |
| `Enter` | Replace the command's keys |
| `a` | Add another key |
| `x` | Remove the last key |
| `r` | Put back the usual keys |
| `R` `R` | Put back every key |
| `Esc` | Close |

A change works at once and is saved in `keybindings.toml`. `•` marks the commands you have changed. A key that another command had moves to the new one, and you are told which. The help screen, menus and hints show your keys.

| System | Folder of `keybindings.toml` |
| --- | --- |
| Linux | `~/.config/pulsereader-tui/`, or `$XDG_CONFIG_HOME/pulsereader-tui/` |
| macOS | `~/Library/Application Support/PulseReader TUI/`. A file at `~/.config/pulsereader-tui/keybindings.toml` is used instead if you have one |

With `PULSE_TUI_HOME` set, the file is in that folder.

You can also write the file yourself. List only the commands you want to change:

```toml
right-click = [";", "Shift-F10"]
save = "Ctrl-s"
page-down = ["Ctrl-f", "PgDn", "J"]
fields = []
```

- A command takes one key in quotes, or a list of them. `[]` leaves it without one.
- Write a key as it reads: `a`, `G`, `?`, `Space`, `Comma`, `Enter`, `Tab`, `Shift-Tab`, `Backspace`, `Delete`, `Insert`, `Home`, `End`, `PgUp`, `PgDn`, `Up`, `Down`, `Left`, `Right`, `Menu` or `F1` to `F24`, with `Ctrl-`, `Alt-` or `Shift-` in front if held.
- Keys pressed one after another are written with spaces, as in `"Ctrl-w h"`. Letters can be run together, as in `"gg"`. Up to four.
- `Esc`, `Ctrl-C`, `Ctrl-Z`, `Ctrl-L` and a first key of `1` to `9` belong to the program.
- A key can't also be the start of a longer one. While `gg` is in use, `g` alone can't be.
- Arrows, `PgUp`, `PgDn`, `Home`, `End` and `F1` keep their usual job unless you give them to something else.
- Keys that belong to one window stay as they are: `Space`, `Enter` and `a` in lists, `y` and `r` in the line window, `d`, `i` and `b` on the start screen, and the editing keys in text boxes.

A mistake is reported with its line number when the program starts. A wrong name or key is skipped and the rest still applies; a file that isn't valid TOML is ignored as a whole. The file is read at start and again each time you press `gk`.

| Group | Command names |
| --- | --- |
| Move | `down` `up` `half-page-down` `half-page-up` `page-down` `page-up` `scroll-down` `scroll-up` `first-line` `newest-line` `percent` `screen-top` `screen-middle` `screen-bottom` `line-to-top` `line-to-middle` `line-to-bottom` `left` `right` `line-start` `line-end` `follow` |
| Panels | `right-click` `next-section` `previous-section` `panel-left` `panel-down` `panel-up` `panel-right` `panel-next` |
| Find | `search` `search-older` `next-match` `previous-match` `older-match` `newer-match` `only-matches` `clear-search` `time` `all-times` `around` `wider` `narrower` `levels` `level-1` `level-2` `level-3` `level-4` `level-5` `level-other` `all-levels` `files` `all-files` |
| Read | `open-line` `select` `copy` `copy-line` `details` `side-panel` `columns` `all-columns` `wrap` `fields` `utc` |
| Logs | `open` `projects` `save` `next-tab` `previous-tab` `tab-number` `close-tab` `reconnect` `disconnect` `load-older` `load-all` |
| Program | `command-line` `commands` `help` `change-keys` `quit` |

## Servers over SSH

Write a server path as `host:/path` or `user@host:/path`, and add a port as `user@host:port/path`. `ssh://user@host:port/path` works too. The host can be a name from `~/.ssh/config`, and the keys in your SSH agent or config work as they are.

Signing in tries your SSH agent first, then the key file named for that host in `~/.ssh/config` (or `~/.ssh/id_ed25519`, `id_ecdsa`, `id_rsa`), and asks for a password if neither is accepted. To use a particular key, pass its private key file:

```sh
pulse-tui -i ~/.ssh/deploy_key deploy@web1:2222/var/log/api
```

The first time you connect to a server, it shows the server's key fingerprint and asks before trusting it. It remembers trusted servers in `~/.ssh/known_hosts`, the same file `ssh` uses.

Passwords and key passphrases are saved in the system keychain under "PulseReader TUI" once they work. On macOS that's Keychain. On Linux it needs a Secret Service keyring such as GNOME Keyring or KWallet; without one, you're asked each time.

## Cloud storage

Logs in S3 and stores that work like it, Google Cloud Storage and Azure Blob Storage are opened by address:

| Address | Opens |
| --- | --- |
| `s3://bucket/folder` | The logs in that folder |
| `s3://bucket/folder/app.log` | One log, with its rotated files |
| `'s3://bucket/folder/*'` | Every file under the folder, sub-folders included, and new files as they arrive |
| `gs://bucket/folder` | A folder in Google Cloud Storage |
| `az://account/container/folder` | A folder in Azure Blob Storage |

It signs in the way your computer already does: the AWS environment variables, `~/.aws` files and SSO for S3, application default credentials (`gcloud auth application-default login`) for Google, and `az login` or the Azure environment variables for Azure. To sign in another way, add one of these to the address, and quote the whole address:

| Option | Signs in with |
| --- | --- |
| `?profile=NAME` | A named AWS profile |
| `?key=ID` | An S3 access key; you're asked for the secret |
| `?key` | An Azure account key or SAS token, which you're asked for |
| `?key-file=FILE` | A Google service account key file |
| `?public` | No sign-in, for public buckets |

`?endpoint=URL` points at another store such as MinIO or Cloudflare R2 (`https://<account id>.r2.cloudflarestorage.com`), and `?region=NAME` sets the region. Join several with `&`:

```sh
pulse-tui 's3://acme-logs/api?profile=ops&region=eu-west-1'
```

Typed secrets are saved in the system keychain under "PulseReader TUI" once they work. A saved project keeps the address and the way to sign in, never the secret. Files are only read; compressed ones are unpacked into the temporary folder described below.

## Where it keeps things

Saved projects, your hidden columns and a diagnostics file are in `~/Library/Application Support/PulseReader TUI` on macOS and `~/.local/share/pulsereader-tui` on Linux. Set `PULSE_TUI_HOME` to use another folder. No passwords are written there. Changed keys are in [`keybindings.toml`](#changing-keys).

Large logs and compressed files use a temporary folder that only your user can read. The working copies in it are removed when you quit.

## Build from source

You need a current stable Rust and a C compiler. The PulseReader crates are fetched from GitHub, over HTTPS with:

```sh
GIT_CONFIG_COUNT=1 \
GIT_CONFIG_KEY_0=url.https://github.com/.insteadOf \
GIT_CONFIG_VALUE_0=ssh://git@github.com/ \
CARGO_NET_GIT_FETCH_WITH_CLI=true \
cargo install --git https://github.com/PulseReader/pulse_tui
```

Without those four settings Cargo fetches the crates over SSH, which needs a GitHub SSH key.

`bash package.sh` builds the archive for the machine you're on into `dist/`. With [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild) installed, the Linux build runs on older systems than yours.

## Make a release

Set the version in `Cargo.toml`, push it, then push a tag that matches, such as `v0.1.0`. The workflow in `.github/workflows/release.yml` builds for macOS, Linux x86_64 and Linux arm64, attaches the archives to a GitHub release and updates the formula in [homebrew-tap](https://github.com/PulseReader/homebrew-tap). The install command and Homebrew both download from that release, so this repository and the tap must be public.

To update the formula, the workflow needs a repository secret named `HOMEBREW_TAP_TOKEN`: a fine-grained personal access token that can read and write the contents of `homebrew-tap` and nothing else. Without it the release is still published, and you update the formula with `formula.sh` in the tap. If any PulseReader crate is private, also add a secret named `PULSEREADER_TOKEN` that can read it.

On macOS, set `SIGN_IDENTITY` and `NOTARY_PROFILE` when running `package.sh` to sign and notarize the build. Without them it's signed for local use only, which Homebrew and the install command handle but a browser download may not.
