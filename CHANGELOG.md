# Changelog

All notable changes to Pulse are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Relicensed from MIT to Apache License 2.0, with a NOTICE file.

### Added

- Visibility controls: a small round hide button that drops out from under the pill on hover and a global shortcut, Ctrl+Alt+P (⌥⌘P on macOS), that hides and shows the bar with the same exit and entrance animations. A hidden bar comes back when a session starts waiting for you. On Windows the bar steps aside while a fullscreen app, a game or presentation mode is in front, and returns afterwards; on macOS a fullscreen app's Space is expected not to show it (untested). The entrance's rings and border flash take the status color (brand cyan for Ready). Hiding is not remembered, and a hidden bar still closes by itself.
- The bar opens and closes by itself: any hook event but `SessionEnd` starts it, detached, when it is not running (in under 1 s: the brand rings appear, the pill stretches out from them and its border flashes cyan), there is never more than one, and about 10 s after no session is active it shows "All sessions ended" and quits, drawing back into the rings first. A session with no activity for 15 minutes (no hook and no transcript write) is marked "Inactive", moves to the end of the list and no longer keeps the bar open; any new event makes it active again.
- The bar: a pill at the top center of the screen that shows the session needing you most (waiting on you, then working, then done), with its status and task time, model and effort, context % with a 60/85 % meter and 5-hour limit, plus how many other sessions are open. Click the counter or scroll over the pill to pick another session; it stays until it ends or you double-click the pill, and the counter turns amber while another session waits for you. It stays on top, never takes focus, has no taskbar or Dock icon, updates within 300 ms of a change, and remembers where you drag it (per monitor). Inter and JetBrains Mono are bundled.
- Brand assets: the pulse-ring logo (`assets/logo.svg`, with a small variant for 24 px and below) and app icons in the Slate · Cyan palette; `node scripts/icons.mjs` regenerates them.
- Context % where no statusLine runs (desktop app): resolved like Claude Code resolves its auto-compact window, by reading its env, settings, model catalog and cached auto windows (read-only). Each % says how it was obtained (`statusline`, `rule` or `evidence`); when it cannot be known for sure, only the token count is shown. The terminal statusLine checks this resolution against Claude's own % on every render.
- Repository foundations: contributing guide, security policy, issue and pull request templates, editor and line-ending settings.
