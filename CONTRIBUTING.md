# Contributing to Pulse

Thanks for your interest in Pulse. This guide explains how work is organized so that every change is easy to review and trace.

## Before you start

- **Bugs and ideas:** open an issue using the *Bug report* or *Feature request* template. Search existing issues first.
- **Code changes:** every pull request must be linked to an issue. If there is none yet, open one and wait for feedback before investing time.
- **Security problems:** do not open a public issue. Follow [SECURITY.md](SECURITY.md).

## Workflow (GitHub Flow)

1. `main` is always releasable and protected: no direct pushes, pull requests only.
2. Create a branch from an up-to-date `main`, named `<type>/<issue-number>-<short-slug>`:

   ```bash
   git switch main && git pull
   git switch -c feat/6-hook-cli
   ```

   Types: `feat`, `fix`, `docs`, `chore`, `ci`, `refactor`, `test`, `spike`.
3. Keep the change focused on its issue. Anything else goes into a new issue.
4. Open a pull request that says `Closes #<issue-number>` and fill in the checklist.
5. Pull requests are merged with **squash merge**: one issue, one branch, one PR, one commit on `main`.

## Commit messages (Conventional Commits)

```
<type>(<scope>): <description in imperative mood, lowercase, max 72 chars>
```

Examples:

```
feat(hook): map PreToolUse to running status
fix(bar): keep the pill on its monitor after a display change
docs: explain how to open unsigned builds on macOS
```

Scopes: `hook`, `statusline`, `core`, `bar`, `details`, `settings`, `setup`, `ui`, `ci`, `docs`, `release`.
Breaking changes add `!` after the type and a `BREAKING CHANGE:` footer.

## Ground rules

These rules protect users and are checked in review:

- **Never overwrite the user's agent settings** (for example `~/.claude/settings.json`): back up, merge, show a diff and ask before writing.
- **Hooks are silent:** no output on stdout or stderr, always exit code 0, fast. Hook output can reach the model's context and cost tokens.
- **Privacy:** never store prompt or response text. Only metadata (status, tool name, token counts, timings).
- **No network and no telemetry.**
- **Accessibility:** WCAG AA contrast, status is never conveyed by color alone.
- **Keep it simple:** prefer the standard library and existing dependencies; do not add abstractions for hypothetical future needs.

## Development setup

Prerequisites: [Node.js](https://nodejs.org/) LTS, [Rust](https://rustup.rs/) stable, and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS (on Windows, the Visual Studio C++ build tools).

```bash
npm install
npm run tauri dev      # run the app with hot reload
npm run check          # type-check the UI
npm run install:local  # build a release and run it as your installed Pulse (~/.pulse/bin)
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

## Changelog

User-visible changes add a line under `## [Unreleased]` in [CHANGELOG.md](CHANGELOG.md).
