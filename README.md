<div align="center">

<img src="design/icons/app-icon.svg" width="128" height="128" alt="Supercy icon">

# Supercy

**A lightweight clipboard manager for macOS and Windows, with screenshots, annotation, pins and on-device text
recognition. Private by default: encrypted on disk, no account, no cloud, no telemetry.**

[![CI](https://github.com/weikxs/supercy/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/weikxs/supercy/actions/workflows/ci.yml)
![Status](https://img.shields.io/badge/status-early%20development-orange)
![macOS](https://img.shields.io/badge/macOS-14%2B-000000?logo=apple&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4)
![Rust](https://img.shields.io/badge/core-Rust-B7410E?logo=rust&logoColor=white)
![Swift](https://img.shields.io/badge/macOS%20app-Swift-F05138?logo=swift&logoColor=white)
![License](https://img.shields.io/badge/license-not%20chosen%20yet-lightgrey)

[Features](#features) · [Screenshots](#screenshots) · [How it works](#how-it-works) · [Keyboard](#keyboard) · [Install](#install) ·
[Development](#development) · [Contributing](#contributing) · [Reporting issues](#reporting-issues) ·
[简体中文](README.zh-CN.md)

</div>

> [!NOTE]
> Supercy is in **early development**. There is no release to download yet. The macOS app (clipboard history,
> screenshots, annotation, pins and text recognition) and a Windows tray app with most of those features build
> from source and pass their automated tests in CI; both still have to be tried by hand before a first release. LAN
> sync between them, and with the Linux (X11) shell, is built and tested in CI (two Linux instances pair and sync
> there), but has not been tried between real devices yet.

## Features

| | |
|---|---|
| 📋 **Clipboard history** | Text, rich text, links, images and copied files. Exact, fuzzy and regular expression search; fuzzy search understands pinyin. Sort by last use, first copy or copy count. |
| ⌨️ **Keyboard first** | One global shortcut opens the history; every action has a key. Paste straight back into the app you were using, with or without formatting. |
| 📌 **Pins and snippets** | Pin items with their own letter keys. Keep addresses, signatures and other texts in named snippet groups, apart from the history. |
| ✏️ **Edit and merge** | Change a text before pasting it; merge several items into one (macOS). |
| 📸 **Screenshots** | On macOS: a region, a window, a single interface element or the whole display, with a magnifier and colour picker, and the desktop icons can be left out. On Windows and Linux (X11): a region dragged out on the frozen screen. |
| 🖍️ **Annotation** | Rectangles, ellipses, lines, arrows, pen, highlighter, text, numbered steps, mosaic and blur, with select, eraser, crop, undo and redo. An image made in the editor keeps its shapes, so they can be changed again later. |
| 🖼️ **Pins on screen** | Float any screenshot or history image above other windows; drag, zoom, copy or close it. On macOS also turn it, change its opacity, let clicks pass through, and pin a text as a card. |
| 🔤 **Text recognition** | Copy the text in a screenshot, a pin or any image in the history. Chinese and English, recognised on the device by the system (macOS and Windows; not on Linux yet). |
| 🔒 **Private by default** | Content that password managers mark as concealed or transient is never stored; apps can be ignored; sensitive items expire; the history is encrypted on disk with its key in the system keystore. |
| 🪶 **Light** | Native apps (SwiftUI/AppKit on macOS, Win32 on Windows), no web view. Target: at most 30 MB of memory and no CPU use while idle (not measured on a release yet). |
| 🔄 **Sync** | Between your own Macs, Windows PCs and Linux (X11) computers on the local network, end-to-end encrypted, after pairing with a QR code or a one-time code and comparing a check code. Only on networks you approve; deletes can be restored for 7 days; sensitive items never leave the device. No server. |

The only request Supercy makes to the internet is **Check for Updates**, when you choose it.

## Screenshots

Rendered by CI from the apps' real windows, with demo data only (the manual **Screenshots** workflow); the macOS
images follow your light or dark appearance.

### macOS

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/macos-history-dark.png">
  <img src="docs/images/macos-history-light.png" alt="The macOS history panel with demo items">
</picture>

The history panel: a pinned item with its letter key, a link, an image with its thumbnail, and the details of the
selected item.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/macos-search-dark.png">
  <img src="docs/images/macos-search-light.png" alt="Searching the macOS history by pinyin initials">
</picture>

Fuzzy search understands pinyin: `hyjy` finds 会议纪要.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/macos-editor-dark.png">
  <img src="docs/images/macos-editor-light.png" alt="The macOS annotation editor with demo shapes">
</picture>

The annotation editor: a rectangle, an arrow, numbered steps, text, a highlighter, an ellipse and a mosaic, all
still editable.

<table>
  <tr>
    <td width="50%"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/macos-settings-dark.png">
  <img src="docs/images/macos-settings-light.png" alt="The General tab of the macOS settings">
</picture></td>
    <td width="50%"><img src="docs/images/macos-pin.png" alt="A text pinned to the screen as a card"></td>
  </tr>
  <tr>
    <td>Settings, General tab.</td>
    <td>A text pinned to the screen as a card.</td>
  </tr>
</table>

### Windows

<table>
  <tr>
    <td width="50%"><img src="docs/images/windows-history.png" alt="The Windows history window with demo items"></td>
    <td width="50%"><img src="docs/images/windows-search.png" alt="Searching the Windows history by pinyin initials"></td>
  </tr>
  <tr>
    <td>The Windows history window, with the selected item's text beside the list.</td>
    <td>The same pinyin search on Windows.</td>
  </tr>
  <tr>
    <td><img src="docs/images/windows-editor.png" alt="The Windows annotation editor with demo shapes"></td>
    <td><img src="docs/images/windows-pin.png" alt="An annotated image pinned to the screen on Windows"></td>
  </tr>
  <tr>
    <td>The Windows annotation editor.</td>
    <td>The annotated image pinned to the screen.</td>
  </tr>
</table>

## How it works

One Rust core holds every rule; each platform has a thin native app that talks to the system and draws the
interface.

```mermaid
flowchart TB
    subgraph apps["Native apps"]
        mac["macOS app<br/>SwiftUI · AppKit"]
        win["Windows app<br/>Rust · Win32"]
    end
    ffi["cy-ffi<br/>the core's interface (UniFFI)"]
    mac -- "generated Swift bindings" --> ffi
    win -- "direct Rust calls" --> ffi
    ffi --> engine["cy-engine<br/>capture · deduplicate · search · pin · expire"]
    ffi --> annotate["cy-annotate<br/>shapes · undo · render · export"]
    engine --> filter["cy-filter<br/>what is kept"]
    engine --> search["cy-search<br/>fuzzy search with pinyin"]
    engine --> store["cy-store<br/>encrypted SQLite"]
    engine --> annotate
    store --> platform["cy-platform<br/>keystore and clock"]
    filter & search & store & platform --> model["cy-model<br/>items · ids · fingerprints"]
```

What happens to a copy:

```mermaid
flowchart LR
    copy(["Something is copied"]) --> marked{"Marked concealed<br/>or transient?"}
    marked -- yes --> drop1["Dropped:<br/>never stored"]
    marked -- no --> rules{"Ignored app, type or pattern?<br/>Recording paused? Over a size limit?"}
    rules -- yes --> drop2["Dropped"]
    rules -- no --> seen{"Already in<br/>the history?"}
    seen -- yes --> top["Moved to the top"]
    seen -- no --> sensitive["Sensitive content<br/>gets an expiry"]
    sensitive --> sealed["Encrypted<br/>(XChaCha20-Poly1305)"]
    sealed --> db[("History on disk")]
    key["Key in Keychain or<br/>Credential Manager"] -.-> sealed
```

## Keyboard

The main keys in the history; every key is listed in the app's settings and menus.

| Action | macOS | Windows |
|---|---|---|
| Open the history | ⇧⌘V | Win+Shift+V (Ctrl+Alt+V when taken) |
| Take a screenshot | ⇧⌘2 | Ctrl+Alt+A |
| Paste the selected item | ⏎ | Enter |
| Paste as plain text | ⌥⇧⏎ | Shift+Enter (switches from the default) |
| Copy only, without pasting | ⌥⏎ | Ctrl+Enter |
| Choose item 1–9 | ⌘1 … ⌘9 | Ctrl+1 … Ctrl+9 |
| Pin or unpin | ⌥P | Alt+P |
| Pin an image to the screen (macOS: also a text) | ⌥T | Alt+T |
| Annotate an image (macOS: also change a text before pasting) | ⌘E | Ctrl+E |
| Copy the text in an image | ⇧⌘C | Ctrl+Shift+C |
| Add to snippets | ⌘D | Alt+D |
| Switch between the history and snippet groups | ⌘[ ⌘] | Ctrl+[ Ctrl+] |
| Delete the selected item | ⌥⌫ | Alt+Backspace |

## Platforms

| Platform | State |
|---|---|
| macOS 14 or newer, Apple silicon | Menu-bar app: everything above |
| Windows 10 and 11, 64-bit | Tray app: history, search and paste, snippets, region screenshots, the annotation editor, pins, text recognition and sync |
| Linux (Arch Linux, X11) | Tray app with history, search and paste, image thumbnails and previews, snippets, region screenshots, the annotation editor, pins and sync; no text recognition |
| iOS and Android | Last; send and receive by hand only, because they do not let apps read the clipboard in the background |

## Roadmap

| Version | Scope | State |
|---|---|---|
| 0.1 | Clipboard history with the full core feature set | Built, being tried by hand |
| 0.2 | Screenshots, annotation and pins | Built, being tried by hand |
| 0.3 | Snippets, edit before paste, merge, text recognition, file references | Built, being tried by hand |
| 0.4 | Sync between your own devices on the local network | Built, being tried by hand |
| 1.0 | Release: measured resource use, privacy audit | Not started |

## Install

Releases are on the [Releases page](https://github.com/weikxs/supercy/releases), built by GitHub Actions from this
repository: a disk image for Apple silicon Macs with macOS 14 (Sonoma) or newer, an installer for 64-bit Windows 10
and 11, and a package for Arch Linux (X11).

### Install script, fully automatic

```sh
curl -fsSL https://raw.githubusercontent.com/weikxs/supercy/main/install.sh | sh
```

The script downloads the disk image, checks it against the release's `checksums.txt` and copies `Supercy.app` into
`/Applications` (or `~/Applications`), without the "downloaded from the internet" prompt. Nothing else is changed.
Run it again to upgrade. Options go after `sh -s --`, for example `sh -s -- --version v0.1.0`:

| Option | Meaning |
|---|---|
| `--version <tag>` | install this release instead of the latest |
| `--dir <folder>` | where `Supercy.app` goes |

### Homebrew

```sh
brew install --cask weikxs/tap/supercy
brew upgrade --cask supercy            # later, to upgrade
```

### Disk image

Download `supercy_<version>_darwin_arm64.dmg` (Apple silicon) from the
[latest release](https://github.com/weikxs/supercy/releases/latest) and check it against `checksums.txt`
(`shasum -a 256 -c checksums.txt --ignore-missing`).

The macOS app is not signed or notarized by Apple. The script and Homebrew handle that for you. If you install the
disk image yourself, open Supercy once, then choose **Open Anyway** in System Settings → Privacy & Security and
open it again — or run `xattr -dr com.apple.quarantine /Applications/Supercy.app`. Details in
[SECURITY.md](SECURITY.md#release-packages-and-macos).

To paste straight into the app you were using, Supercy asks for Accessibility permission (System Settings →
Privacy & Security → Accessibility).

### Windows

1. Download `supercy_<version>_windows_amd64-setup.exe` from the
   [latest release](https://github.com/weikxs/supercy/releases/latest) and check it in PowerShell:
   `Get-FileHash supercy_<version>_windows_amd64-setup.exe` must match its line in `checksums.txt`.
2. Run it. It installs for you alone (no administrator prompt) into `%LOCALAPPDATA%\Programs\Supercy`, with a
   Start menu shortcut. It is not signed: when SmartScreen says it protected your PC, choose **More info**, then
   **Run anyway**. Run a newer installer to upgrade.
3. Supercy sits in the notification area. Win+Shift+V opens the history (Ctrl+Alt+V when another app has that
   shortcut) and Ctrl+Alt+A takes a screenshot; the tray menu turns on **Start with Windows**.

The history is stored encrypted in `%APPDATA%\Supercy`; its key is in Windows Credential Manager as
`Supercy/...`. To remove Supercy, quit it and uninstall it in Settings → Apps; the history and its key stay until
you delete the folder and those entries.

### Linux (Arch Linux, X11)

Download `supercy_<version>_linux_amd64.pkg.tar.zst` from the
[latest release](https://github.com/weikxs/supercy/releases/latest), check it against `checksums.txt`
(`sha256sum --ignore-missing -c checksums.txt`) and install it:

```sh
sudo pacman -U ./supercy_<version>_linux_amd64.pkg.tar.zst
```

To build it yourself instead, from a clone of this repository (Rust from `rustup` or `rust`):
`cd packaging/arch && makepkg -si`. `sudo pacman -R supercy` removes it; the history stays.

Then start **Supercy** from the app menu. It needs an X11 session (on Wayland it says so and quits) and a running,
unlocked Secret Service such as GNOME Keyring, KWallet or KeePassXC, which keeps the key of the encrypted history;
without one Supercy does not start rather than keep the key in a file. Super+Shift+V opens the history (Ctrl+Alt+V
when another app has that shortcut). The tray icon needs a StatusNotifierItem host (KDE, Xfce, Cinnamon, MATE; on
GNOME the AppIndicator extension). The history is in `~/.local/share/supercy`, the shell's preferences in
`~/.config/supercy/preferences.conf` (for example `paste_keys = ctrl+shift+v` for terminals), and the tray menu
turns on **Start at Login**. The history window takes the Windows keys: Alt+D adds the selected text to the
snippets, Ctrl+[ and Ctrl+] switch between the history and the snippet groups, and Alt+I stops recording the app
the selected item came from (**Preferences → Ignored Apps** records it again).

Screenshots work as on Windows: Ctrl+Alt+A or **Take Screenshot** in the tray menu freezes the screen, and the
area dragged out is copied; hold Shift to pin it, Alt to save it, Ctrl+Shift to open it in the annotation editor
(Enter takes the whole screen, Esc cancels). The editor has the Windows tools and keys, and pins float above the
other windows (drag to move, the wheel zooms, Esc or a double click closes, a right click offers Copy, Save As and
Close). In the history, Alt+T pins the selected image and Ctrl+E opens it in the editor. Text recognition is not
available on Linux yet. Some window managers move windows with Alt and a drag: save with the editor's Ctrl+S then.

Sync works as on Windows, from the tray menu's **Sync** submenu: **Add a Device…** shows a QR code and a code,
**Join a Device…** takes the other device's code, and **Devices…** lists the group. A network is identified by
the default gateway's hardware address and, when NetworkManager runs, the Wi-Fi name; only keyed hashes of them
are kept. Discovery uses mDNS (UDP port 5353) and sessions a random TCP port: with a firewall (`ufw`,
`firewalld`), allow mDNS and incoming TCP from the local network for sync to connect.

### Uninstall (macOS)

Quit Supercy, then delete `Supercy.app` (or run `brew uninstall --cask supercy`). Your history stays in
`~/Library/Application Support/Supercy`, with its key in your login keychain (`io.github.weikxs.Supercy`); delete
both to remove it for good.

## Development

The core is written in Rust (`crates/`); each platform has a thin native shell (`apps/`, from milestone M3).

| Crate | Purpose |
|---|---|
| `cy-model` | History items, representations, ids, hybrid logical clocks, content fingerprints |
| `cy-filter` | What is kept: concealed/transient markers, ignored apps, size limits, sensitive content |
| `cy-search` | In-memory fuzzy search with pinyin |
| `cy-store` | Encrypted SQLite history (XChaCha20-Poly1305, key in the system keystore) |
| `cy-platform` | Keystore and clock traits, with in-memory versions for tests |
| `cy-engine` | The core service: capture, deduplicate, store, search, pin, expire; no threads or timers |
| `cy-annotate` | The annotation editor's core: shapes, undo and redo, rendering and export |
| `cy-link` | Pairing devices on the local network: device identities, signed group membership, the pairing window and code, the encrypted Noise channel and mDNS discovery; and the always-on sync session between paired devices, on approved networks only |
| `cy-sync` | History sync rules, pure and without I/O: signed operations and their strict CBOR format, checks on everything received, safe rich text, merging, budgets and catch-up |
| `cy-ffi` | The engine and the editor for the apps (UniFFI); Swift bindings are committed in `bindings/swift` |
| `cy-bindgen` | Generates the Swift bindings (run in Docker) |

All checks run in a Linux container, so nothing is built or installed on your machine:

```sh
make hooks     # use the repository's git hooks
make ci        # what CI runs on every pull request: privacy, Xcode project, test and cover below
make check     # everything: make ci, bench and fuzz; run it before every pull request
make privacy   # no local paths, secrets or real identifiers
make test      # fmt, clippy -D warnings, cargo deny, cargo audit, tests and a bindings check in Docker
make bench     # search speed and memory budgets (release build)
make cover     # line coverage, at least 80%
make fuzz      # fuzz the parsers and the capture filter (nightly container)
```

The macOS app (`apps/macos`, Xcode project generated by `make macos-project`) is built and tested on the Mac,
isolated under `/tmp/supercy`:

```sh
make macos-test      # build the Rust library and the app, run the unit tests
make macos-screenshots   # the README's screenshots: real windows, demo data, into OUT (/tmp/supercy-screenshots)
make macos-measure   # idle memory and CPU, with an in-memory clipboard (yours is never read)
make macos-app       # build Supercy.app into /tmp/supercy-build
```

Running the built app records your real clipboard into `~/Library/Application Support/Supercy` (encrypted) and
keeps its key in your login keychain. To try it without that, use the trial: it reads your real clipboard and
registers ⇧⌘V like the app, but keeps everything under `/tmp/supercy`, holds the key in memory only and never
registers a login item:

```sh
make macos-trial         # build if needed and start the trial (each start begins empty)
make macos-trial-clean   # quit it and delete /tmp/supercy
```

The Windows app (`apps/windows`, Rust and Win32) uses the core directly. Its platform-independent parts are
tested with `make test`; its Windows build, Clippy run and tests run in CI's `windows` job on Windows.
`supercy.exe --screenshots <folder>` draws its windows over a temporary demo history into PNG files and quits,
without touching your data, clipboard or Credential Manager.

The Linux app (`apps/linux`, Rust, GTK 4 and X11) is built the same way: its platform-independent parts are
tested with `make test` without GTK; with the `gui` feature, its Clippy run, its tests, a headless smoke test under
Xvfb with a throwaway keyring, a sync test where two instances pair and sync, and `makepkg` run in CI's `linux` job
on Arch Linux.

Icons are drawn as SVG in `design/icons` and rendered in a container (`scripts/docker-test.sh icons`); see
[docs/design/icons.md](docs/design/icons.md).

### Continuous integration and releases

- **Pull requests:** CI's `check` job runs `make ci` on Linux, natively, with the same `scripts/check.sh` that
  runs in the container on your machine, the `windows` job builds and tests the Windows app on Windows, and the
  `linux` job builds, tests, smoke-tests and packages the Linux app on Arch Linux. A change to documentation alone
  runs only the privacy check.
- **`main` is protected:** changes arrive only through pull requests, squash-merged, with the `check` job green.
  Nobody bypasses this, maintainers included.
- **Full run** (Actions → Full → Run workflow, by hand before a release): everything CI runs, the performance
  budgets, fuzzing, the macOS app build with its unit tests, and the three release packages built, installed and
  started.
- **Screenshots** (Actions → Screenshots → Run workflow): renders both apps' windows with demo data and keeps
  the PNG files as the `readme-screenshots` artifact, for `docs/images`. A pull request that changes the
  screenshot code runs it too; nothing requires it.
- **Release:** pushing a tag `vX.Y.Z` checks the version and the release notes
  (`.github/release-notes/vX.Y.Z.md`), builds the macOS disk image (Apple silicon), the Windows installer and the
  Arch Linux package, and publishes them with `checksums.txt`. The checks and install tests are not repeated: the
  full run did them on the tagged commit.

Read [docs/development/standards.md](docs/development/standards.md) before contributing.

## Contributing

Contributions are welcome. In short:

1. **Discuss first.** Open an issue, or comment on an existing one, before starting a feature or a larger change;
   bug fixes and documentation can go straight to a pull request that links the issue.
2. **Set up** with `make hooks`; every Rust check runs in a container (`make ci`, `make check`).
3. **Write the test first,** keep decisions in the Rust core, and keep English and Chinese texts in step.
4. **Commit** with [Conventional Commits](https://www.conventionalcommits.org/) (`feat(core): …`), subjects of
   at most 72 characters, no tool attribution trailers.
5. **Open a pull request** with the template. CI's `check` and `windows` jobs must pass and every review
   conversation must be resolved; maintainers squash-merge.

The full rules are in [CONTRIBUTING.md](CONTRIBUTING.md) and
[docs/development/standards.md](docs/development/standards.md). Everyone taking part follows the
[code of conduct](CODE_OF_CONDUCT.md). Notable changes are recorded in the [changelog](CHANGELOG.md).

## Reporting issues

| You want to | Where |
|---|---|
| Report a bug | [Bug report](https://github.com/weikxs/supercy/issues/new?template=bug_report.yml) |
| Suggest a feature | [Feature request](https://github.com/weikxs/supercy/issues/new?template=feature_request.yml) |
| Ask a question | [Question](https://github.com/weikxs/supercy/issues/new?template=question.yml) |
| Report a vulnerability | [Private security advisory](https://github.com/weikxs/supercy/security/advisories/new), never a public issue |

Search [existing issues](https://github.com/weikxs/supercy/issues?q=is%3Aissue) first. Include your platform
and version, the Supercy version and numbered steps to reproduce. **Never paste real clipboard contents,** in the
text, logs or screenshots: issues are public. Use demo text such as `Hello from Supercy` instead. Details in
[CONTRIBUTING.md](CONTRIBUTING.md#reporting-a-problem-or-asking-a-question).

## Security

Supercy sees everything you copy. Please report vulnerabilities privately as described in
[SECURITY.md](SECURITY.md), never in public issues.

## License

Not chosen yet. Until a license is added, all rights are reserved (see [LICENSE](LICENSE)).
