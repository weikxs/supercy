# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.1] - 2026-12-27

The first release (0.1.0 was tagged but never published): clipboard history with search, pins, snippets, screenshots and sync between your own devices,
for macOS on Apple silicon, Windows and Arch Linux (X11).

### Added

- Screenshots, annotation and pins on Linux (X11), as on Windows: Ctrl+Alt+A or the tray's Take Screenshot
  freezes every monitor (the root window, read with `GetImage`; HiDPI scale taken into account), one overlay per
  monitor shows it with the size of the area being dragged out, and the keys held at the end copy, pin (Shift),
  save (Alt) or annotate (Ctrl+Shift) it; screenshots are kept in the history. The GTK editor has the Windows
  tools, palette and keys and renders through the shared annotation core; pins are borderless windows above the
  others and out of the taskbar that move, zoom with the wheel, copy, save and close. The history window's Alt+T
  and Ctrl+E pin and annotate the selected image; Ctrl+Shift+C says text recognition is not available on Linux.
  CI's smoke test drags out areas under Xvfb and checks the clipboard's pixels, the pin's window state and an
  edit made in the editor.
- LAN sync on Linux (X11): the tray's Sync submenu, the Add a Device and Join a Device windows (QR code, one-time
  code, check code) and the Devices window work as on Windows, so Linux computers pair and sync with Macs,
  Windows PCs and each other. A network is identified by the default gateway's hardware address and, when
  NetworkManager runs, the Wi-Fi name (only keyed hashes are kept); changes are noticed through GIO's network
  monitor and checked again every half minute. Items from other devices written to the clipboard carry
  Supercy's own marker (not recorded or sent again) and the hint that keeps them out of other clipboard
  managers. CI pairs two instances in the Arch container and checks that a copy arrives on the other one.
- LAN sync between your own devices (macOS side): a Devices tab in Settings switches sync on, pauses it, and
  chooses whether received items also go on the clipboard (marked transient and kept off Universal Clipboard)
  and whether clearing the history clears the other devices. Add a Device… shows a QR code and a one-time code
  with a countdown, Join a Device… takes the other device's code; both screens then show a check code to
  compare before pairing. The tab lists every device with its short fingerprint, platform, who added it and
  when it was last seen, confirms quarantined devices, resumes paused ones, removes devices after asking,
  renames this Mac, restores items other devices deleted (for 7 days), approves or forgets the current network
  (identified by the router's hardware address, without Location Services) and leaves sync. A notification
  announces every new device, and the menu bar menu shows whether sync is on.
- LAN sync on Windows: the tray's Sync menu switches sync on, off or paused, lets it use the network this PC is
  on now (or forgets every approved network), and opens Add a Device (a QR code and a one-time code with a
  countdown), Join a Device (type the code or paste the QR text) and Devices. Both screens show a check code to
  compare before anything is paired. The Devices window lists each device with its name and short fingerprint,
  platform, who added it, when it joined and when it was last online; it confirms devices waiting for
  confirmation, resumes devices sync paused with, removes devices, renames this PC, restores items other
  devices deleted here, leaves sync, and holds the settings for writing received items to the clipboard (marked
  so Windows keeps them out of the clipboard history and the cloud clipboard) and for clearing the other
  devices with the history. A new device that joins, or one that sync pauses with, shows a notice that opens
  Devices. Networks are known by their card and gateway, without asking for location access, and sync never
  uses a network Windows files as Public.
- Screenshots of both apps in the README, rendered by the manual Screenshots workflow from the real windows with
  demo data: an opt-in macOS test bundle (`make macos-screenshots`) and `supercy.exe --screenshots <folder>` on
  Windows, neither of which touches the user's data, clipboard or keystore.
- An image made in the annotation editor keeps its shapes: editing it again from the history (⌘E on macOS,
  Ctrl+E on Windows) reopens the original image with every shape still movable and changeable.
- A setting leaves the desktop icons out of macOS screenshots.
- Taking a screenshot on macOS offers the interface element under the pointer (a button, a field, a list) as
  well as whole windows, when Supercy may use Accessibility; a click selects it.
- A Windows tray app (`apps/windows`): it records the clipboard (text, HTML, RTF,
  links, images and copied files) into the same encrypted history, keeps its key in Windows Credential Manager,
  and opens a search window with Win+Shift+V (Ctrl+Alt+V when another app has that shortcut) to paste, paste
  as plain text, copy, pin or delete. Content password managers mark as hidden from clipboard monitors is never
  stored. The tray menu also takes screenshots (Ctrl+Alt+A: drag out an area; it is copied and kept in the
  history; hold Shift when releasing to pin it on the screen instead, Ctrl to copy the text in it, Alt to save it as a file, or Ctrl+Shift to annotate it), annotates images (rectangles, ellipses, lines,
  arrows, pen, highlighter, text, numbered steps, mosaic and blur; select to move or delete, eraser, crop, undo;
  Ctrl+E in the history), copies the text in
  an image with Windows' own recognition (Ctrl+Shift+C in the history, or Copy Text on a pin), pins images from the history with Alt+T
  (drag to move, wheel to zoom, double-click or Esc to close, right-click to copy, copy its text or save it), ignores the app an item came from with Alt+I (Settings → Ignored Apps records it again; 1Password, Bitwarden,
  KeePassXC and KeePass are ignored from the start), keeps snippets (Alt+D adds the selected text to a group, Ctrl+[ and Ctrl+] switch between the history
  and the groups), exports and imports the pinned items, starts Supercy with Windows, and has a Settings submenu (language, pasting, search mode, shortcut);
  the history window shows the selected item in full beside the list. Starting Supercy again opens the running
  one's history.
- A macOS menu-bar app (macOS 14 or newer) that keeps a history of what you copy: text, rich text, links, images
  and references to copied files. It watches the clipboard only while recording is not paused.
- A keyboard-first history panel, opened with a global shortcut (⇧⌘V by default): exact, fuzzy (with pinyin for
  Chinese), regular-expression and mixed search with highlighted matches, previews and image thumbnails; paste
  into the app you were using, with or without formatting, copy only, delete or clear.
- Sorting by last use, first copy or copy count, with pinned items at the top or the bottom.
- Pins with their own letter keys, kept in the order they were pinned; move one by dragging it or with ⌥⌘↑ and
  ⌥⌘↓. Pinned items can be exported to a JSON file and imported again; the file is not encrypted, and the
  settings say so.
- Ignore rules: clipboard types, regular expressions, ignored apps, an allow-list mode, and switches for text,
  images and files. Recording can be paused for a while or until resumed, and the next copy can be skipped.
- Content that password managers mark as concealed or transient, and auto-generated content, is never stored.
  Private keys, tokens, card numbers and password-like text are marked sensitive and expire.
- The history is stored encrypted on disk (SQLite, XChaCha20-Poly1305), with its key in the login keychain.
  Deleted, evicted and expired items are overwritten on disk at once.
- The history panel asks macOS to keep it out of screenshots, screen recordings and screen sharing.
- Settings for the shortcuts, storage, ignore rules, appearance (including the menu bar icon style) and
  permissions, in English and Simplified Chinese, following the system language.
- The core of the annotation editor: annotation documents with ten shape kinds, undo and redo, rendering and export
  to PNG and JPEG.
- Screenshots in the macOS app, from a global shortcut (⇧⌘2 by default) or the menu bar menu, now or after a few
  seconds: drag a region, click a window or press Space for the whole display, on every display, with a
  magnifier that shows the pixel under the pointer and copies its colour. Copy, save or pin the result; every
  screenshot also goes into the history once. The last region can be captured again. Screen Recording is
  checked only when a screenshot starts or the permissions tab is open; the isolated mode never looks at the
  screen.
- Pins: images floating on the screen, from a screenshot or from an image in the history (⌥T). Drag, zoom,
  change the opacity, let clicks pass through, copy, save or close them. They are not kept after a restart.
- An annotation editor for screenshots (⌘E or the button under the selection), pins (⌘E or their menu) and images
  in the history (⌘E): rectangles, ellipses, lines, arrows, pen, highlighter, text in Chinese and English,
  numbered steps, mosaic, blur, eraser and crop, each with a one-letter key; eight colours, three line widths and
  four text sizes, remembered while Supercy runs; select, move, resize, restyle and delete what was drawn; undo and
  redo. Copy (⌘C), save as PNG or JPEG (⌘S), pin (⌥T) or copy the text (⌘⇧C); the result goes into the history as
  a new item and the original stays as it was. Closing with changes that were not used asks first.
- ⌘O opens a link item in the browser (web links only), and any row of the history can be dragged into another
  app as a copy.
- Snippets: named groups of texts such as addresses or signatures, kept apart from the history, so they are never
  cleaned up. The button at the top of the panel (or ⌘[ and ⌘]) switches between the history and the groups, and
  creates, renames and deletes groups. In a group: ⏎ pastes, ⌥⏎ copies, ⌘N writes a new snippet, ⌘E edits one,
  ⌥⌫ deletes it, and search (pinyin included) works as in the history. ⌘D in the history adds the selected text,
  or the merged selection, to a group.
- Settings: what Return does after choosing a screenshot area (copy, annotate or pin), the longest row title in
  the history, and keeping pins after Supercy restarts (off by default; the pins are then stored encrypted until
  you close them, and turning it off forgets them).
- Merge: select several rows with ⇧↑ and ⇧↓, then ⌘M pastes their texts as one (a line each, in list order) and
  ⌥⌘M copies it.
- Pins can be turned by 90° (⌘R, ⇧⌘R or their menu), and ⌘-dragging a pin drops its image into another app.
- ⌥T on a text item in the history pins it to the screen as a card, like an image.
- Check for Updates… in the menu bar menu asks GitHub once whether a newer release exists and offers its page.
  It only runs when you choose it; the request carries no cookies and nothing about you or your history.
- Edit before pasting (⌘E on a text item in the history): change the text in the panel, then paste it (⌘⏎) or
  copy it (⌥⌘⏎). The item stays as it was; a checkbox also keeps the edited text as a new item.
- Screenshots and edited images go into the history even while recording is paused, up to 20 MB each, and the
  history names them as Supercy screenshots or annotations in the interface language.
- Copy Text: the text in a screenshot (⌘⇧C or the button under the selection), a pin (⌘⇧C or its menu) or an
  image in the history (⌘⇧C) is recognised on this Mac with Apple's Vision framework, in Chinese and English, and
  copied as plain text. Nothing is sent anywhere; when there is no text, Supercy says so.
- For development: every Rust check in a Linux container (`make check`), a trial mode that keeps all its data
  under `/tmp/supercy` (`make macos-trial`), and an isolated measurement mode (`make macos-measure`).
- Continuous integration for pull requests, an on-demand full run with the macOS app build and tests, and a
  release workflow that builds three packages (a disk image for macOS on Apple silicon, an installer for
  Windows and a package for Arch Linux) and publishes them with checksums; the full run installs and starts each
  on a fresh machine before the tag. An install script (`install.sh`) for macOS.

### Security

- The bundled SQLite is now 3.54 or newer (rusqlite 0.44, libsqlite3-sys 0.41). Older versions could return
  uninitialized page-cache memory when a database is opened together with a write-ahead log that someone else
  wrote (RUSTSEC-2026-0459, CVE-2026-119375).
- serde_json 1.0.157 and serde 1.0.230 replace versions with known advisories (RUSTSEC-2026-0649, -0650 and
  -0659) or that were yanked.

[Unreleased]: https://github.com/weikxs/supercy/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/weikxs/supercy/releases/tag/v0.1.1
