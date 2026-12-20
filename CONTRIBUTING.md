# Contributing to Supercy

[简体中文](CONTRIBUTING.zh-CN.md)

Thank you for helping. This page covers how to report a problem, how to propose a change, and what a pull request
needs before it can be merged. The full engineering rules are in
[docs/development/standards.md](docs/development/standards.md); where the two differ, the standards win.

> [!IMPORTANT]
> Supercy has no license yet: all rights are reserved (see [LICENSE](LICENSE)). You may read the source, report
> problems and propose changes, but open an issue and wait for a maintainer's reply before starting any larger
> work, so that nobody spends time on a change that cannot be accepted.

## Contents

- [Ground rules](#ground-rules)
- [Reporting a problem or asking a question](#reporting-a-problem-or-asking-a-question)
- [Proposing a change](#proposing-a-change)
- [Setting up](#setting-up)
- [Making the change](#making-the-change)
- [Commit messages](#commit-messages)
- [Opening a pull request](#opening-a-pull-request)
- [Review and merge](#review-and-merge)
- [Test data](#test-data)

## Ground rules

- **Never share real clipboard contents.** Supercy sees everything its user copies, including passwords, tokens and
  private messages. Issues and pull requests are public. Use demo data only (see [Test data](#test-data)).
- **Security problems are never reported in public.** Follow [SECURITY.md](SECURITY.md).
- **Be respectful.** Everyone taking part follows the [code of conduct](CODE_OF_CONDUCT.md).
- **One topic per issue, one purpose per pull request.**

## Reporting a problem or asking a question

Open a new issue at <https://github.com/weikxs/supercy/issues/new/choose> and pick the form that fits. Blank
issues are turned off so that every report has the information needed to act on it.

| You want to | Use | Label |
|---|---|---|
| Report something that does not work as documented | **Bug report** | `bug` |
| Suggest a feature or an improvement | **Feature request** | `enhancement` |
| Ask how something works, or whether it is supported | **Question** | `question` |
| Report a vulnerability or a way around a privacy promise | A [private security advisory](https://github.com/weikxs/supercy/security/advisories/new), **not an issue** | — |
| Report behavior that breaks the code of conduct | A private security advisory marked "Code of Conduct" | — |

Before you open an issue:

1. Search [all issues, open and closed](https://github.com/weikxs/supercy/issues?q=is%3Aissue). If one already
   describes your problem, add what is new to it (your platform, version, extra steps) instead of opening another.
2. Check that you run the latest release or the latest commit on `main`; the problem may already be fixed.
3. Reduce the problem to the fewest steps that still show it.

A good bug report has:

- **The platform:** macOS version and CPU (Apple silicon or Intel), or Windows version (10 or 11, 64-bit).
- **The Supercy version:** on macOS, Finder → Applications → Supercy.app → Get Info; on Windows, the version in
  the name of the zip you downloaded; when built from source, the commit (`git rev-parse --short HEAD`).
- **How it was installed:** install script, Homebrew, disk image, Windows zip, or built from source.
- **Steps to reproduce** with demo content, numbered, starting from a known state.
- **What you expected and what happened instead.** Quote error messages exactly.
- **Logs only after review:** remove clipboard contents and replace personal paths, app names and account names
  with placeholders before pasting them.

What happens next: a maintainer labels the issue, may ask for more detail, and closes it when it is fixed, a
duplicate, or out of scope, with the reason. An issue waiting for an answer from its author may be closed if the
author does not reply; it can be reopened with the missing information.

## Proposing a change

- **Bug fixes and documentation:** open a pull request that links the issue (`Fixes #123`). A small, obvious fix
  such as a typo may come without an issue.
- **Features, larger refactors and new dependencies:** open a **Feature request** first and wait for a
  maintainer's go-ahead on it. The product scope is in [docs/prd/01-prd.md](docs/prd/01-prd.md); features outside it
  are usually declined.
- Issues labeled `good first issue` are small and self-contained; `help wanted` marks work maintainers would
  welcome help with. Comment on the issue to say you are working on it, so two people do not do the same work.

## Setting up

| For | Needs |
|---|---|
| The Rust core (`crates/`) and the plain-Rust parts of the Windows app | Docker, Make and Bash. Every Rust check runs in a Linux container; nothing is built or installed on your machine |
| The macOS app (`apps/macos`) | A Mac with macOS 14 or newer, Xcode, Python 3, and the Rust toolchain in `rust-toolchain.toml` |
| The Windows app (`apps/windows`) | Not needed locally: CI builds and tests it on Windows. To build it yourself: Windows 10 or 11 (64-bit), the Rust toolchain in `rust-toolchain.toml` and the MSVC build tools |

```sh
git clone https://github.com/weikxs/supercy.git
cd supercy
make hooks         # install the pre-commit and commit-msg hooks
make ci            # what CI runs on every pull request
make check         # make ci, plus the performance budgets and a short fuzzing run
make macos-test    # on a Mac: build the app and run its unit tests, isolated under /tmp/supercy
```

On Windows, from the repository root: `cargo test -p supercy-windows` and
`cargo clippy -p supercy-windows --all-targets -- -D warnings`.

The [README](README.md#development) lists every target. A Supercy you build and run records your real clipboard;
on macOS, `make macos-trial` keeps everything under `/tmp/supercy` instead.

## Making the change

1. Create a branch from the latest `main`: `feat/<topic>`, `fix/<topic>`, `docs/<topic>`, `refactor/<topic>`, …
2. **Test first.** Write a test that fails without your change, then the code that makes it pass.
3. **Put decisions in the Rust core.** Rules about what is kept, searched, sorted or expired belong in `crates/`,
   where they are tested on Linux. The apps only talk to the system and draw the interface; logic that has to
   live in an app goes into its testable part (`SupercyKit` on macOS, the modules outside `src/win` on Windows).
4. **Keep generated files in step:**
   - changed a type or function exported by `cy-ffi`: run `make bindings` and commit `bindings/swift`;
   - added, moved or removed a Swift file: run `make macos-project` and commit `apps/macos/Supercy.xcodeproj`.
5. **Keep the texts in step:** every text the user sees exists in English and Simplified Chinese; behavior the
   README describes is updated in `README.md` and `README.zh-CN.md`; anything users notice gets a line in
   `CHANGELOG.md` under **Unreleased**.
6. **Run the checks:** `make check` must pass, plus `make macos-test` when the macOS app changed. Line coverage must
   stay at or above 80%.

## Commit messages

[Conventional Commits 1.0](https://www.conventionalcommits.org/en/v1.0.0/), enforced by the `commit-msg` hook:

```text
<type>(<scope>): <summary in the imperative, at most 72 characters>

<optional body: what changed and why>
```

| Part | Allowed |
|---|---|
| Type | `feat`, `fix`, `docs`, `refactor`, `test`, `perf`, `build`, `ci`, `chore`, `style`, `revert` |
| Scope (optional) | the area changed, such as `core`, `annotate`, `macos`, `windows`, `deps`, `release`, `readme` |
| Breaking change | `!` after the type or scope, and a `BREAKING CHANGE:` footer explaining it |

```text
feat(core): match pinyin initials in mixed search
fix(windows): keep the selection when the history window reloads
```

Commits are authored by you only: no tool or bot attribution trailers (the hook rejects them).

## Opening a pull request

1. Push your branch and open a pull request against `main`. The template asks for:
   - **What and why**, with the issue it closes (`Fixes #123`);
   - **How it was tested**: the commands you ran, the platforms and versions you tried by hand, and what you
     checked;
   - **Use of AI**: which part an AI tool wrote, if any;
   - the checklist, ticked only for what is true.
2. Keep it a draft until it is ready for review: CI does not run on drafts, and starts when you mark it ready.
3. Keep the pull request focused. Unrelated fixes, refactors or formatting go in their own pull requests.

## Review and merge

- **Required checks:** CI's `check` job (privacy, formatting, Clippy, dependency and security audits, tests,
  bindings, coverage) must pass. The `windows` job, which builds and tests the Windows app on Windows, must pass
  too. A maintainer may also start the **Full** workflow (macOS app build and tests,
  performance budgets, fuzzing, release build) before merging a larger change.
- **Review:** a maintainer reviews every pull request. Every review conversation must be resolved before merging.
  A push after a review dismisses that review.
- **Merge:** only maintainers merge, always by squash, so `main` keeps a linear history and the pull request title
  becomes the commit subject; it must therefore follow the commit message rules too. `main` cannot be pushed to
  directly or force-pushed, maintainers included.
- A pull request without activity from its author for a long time may be closed; it can be reopened later.

## Test data

Use demo data only:

| Kind | Use |
|---|---|
| Text | `Hello from Supercy` |
| Hosts and links | `example.com`, `https://example.com/demo` |
| Accounts | `demo@example.com` |
| Apps | `com.example.editor`, `demo-editor.exe` |
| Paths | `~/Documents/…` on macOS, `D:\Reports\…` on Windows |
| Secrets | generated inside the test, such as `demo-password-123` |

Tests never read the real clipboard, keychain, Credential Manager or data folder. **Never put real clipboard
contents, accounts, tokens or personal paths in the repository, an issue or a pull request.** `make privacy` blocks
the common cases, but it cannot catch everything: check your diff before you push.
