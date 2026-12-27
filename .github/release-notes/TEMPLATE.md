<!--
  Release notes template, in the layout of the other weikxs projects; keep every release in the same order.

  One file per release: .github/release-notes/vX.Y.Z.md (a pre-release such as vX.Y.Z-rc.1 has its own file
  too). The release workflow publishes it, word for word, as the GitHub release page, and stops when the file is
  missing or still contains TODO. Draft one from the changelog:

      scripts/release-notes.sh vX.Y.Z > .github/release-notes/vX.Y.Z.md

  Short on purpose: GitHub's release list shows only the top of the notes, so the download table comes right
  after one sentence. No preamble, nothing said twice; the changelog keeps the details. Speak to "you". No commit
  hashes, author emails, real names, companies or local paths, and no performance figure that was not measured
  for this release. "Before you upgrade" only when you must act. Delete these comments when done.
-->

# Supercy vX.Y.Z — One-line theme

Released on `YYYY-MM-DD`. One sentence: what this release changes for you.

## Download

| Package | For | Install it by hand |
|---|---|---|
| [`supercy_X.Y.Z_darwin_arm64.dmg`](https://github.com/weikxs/supercy/releases/download/vX.Y.Z/supercy_X.Y.Z_darwin_arm64.dmg) | **macOS** 14+ on Apple silicon | open it, drag Supercy to Applications |
| [`supercy_X.Y.Z_windows_amd64-setup.exe`](https://github.com/weikxs/supercy/releases/download/vX.Y.Z/supercy_X.Y.Z_windows_amd64-setup.exe) | **Windows** 10 and 11, x86_64 | run it (per-user, not signed: SmartScreen → **More info** → **Run anyway**) |
| [`supercy_X.Y.Z_linux_amd64.pkg.tar.zst`](https://github.com/weikxs/supercy/releases/download/vX.Y.Z/supercy_X.Y.Z_linux_amd64.pkg.tar.zst) | **Linux** x86_64: Arch Linux, X11 session | `sudo pacman -U ./supercy_X.Y.Z_linux_amd64.pkg.tar.zst` |
| [`checksums.txt`](https://github.com/weikxs/supercy/releases/download/vX.Y.Z/checksums.txt) | SHA-256 of each package | `sha256sum --ignore-missing -c checksums.txt` |

Or on a Mac: `curl -fsSL https://raw.githubusercontent.com/weikxs/supercy/main/install.sh | sh`, or
`brew install --cask weikxs/tap/supercy`.

## Before you upgrade

- (only when you must act) One line per step.

## What's new

- 3–6 one-line bullets, security included.

## Notes

- The macOS app is not signed by Apple; Homebrew and the script remove the quarantine flag, or choose **Open Anyway**
  in System Settings → Privacy & Security ([details](https://github.com/weikxs/supercy/blob/vX.Y.Z/SECURITY.md#release-packages-and-macos)).
- **Full changelog:** [vA.B.C...vX.Y.Z](https://github.com/weikxs/supercy/compare/vA.B.C...vX.Y.Z) · [CHANGELOG.md](https://github.com/weikxs/supercy/blob/vX.Y.Z/CHANGELOG.md)
- [README](https://github.com/weikxs/supercy#readme) · [简体中文](https://github.com/weikxs/supercy/blob/main/README.zh-CN.md) · [issues](https://github.com/weikxs/supercy/issues)
