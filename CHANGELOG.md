# Changelog

All notable changes to Pulse are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- The pill now starts 48 px below the top of the screen, clear of browser tabs, instead of 8 px. A place saved by dragging is kept.
- A pill dropped partly off the screen moves back inside, 8 px from the edge, and grows inward when it widens. By a screen edge, the card lines up with the pill's side instead of running off the screen.
- The hide button under the pill hides while the pill is dragged.
- The hide button under the pill can be clicked. It used to vanish under the pointer, because crossing the pill to reach it opened the card. Now only the pill opens the card, and the button sits in its own spot 14 px below the pill.
- With several sessions, a usage-limit alert no longer repeats on every update. The account's 5h and 7d limits now use the highest current value across sessions.
- Clicking the pill without dragging no longer stops the card from opening.
- Leaving the card and coming back while it folds no longer reopens it at once. It finishes closing, and the card opens again after the usual rest on the pill. A slip under 300 ms still keeps it open.

### Changed

- Relicensed from MIT to Apache License 2.0, with a NOTICE file.

### Added

- Settings, inside Details: the ⚙ at the top of the session list, or the new ⚙ on the card next to Details, opens them. Details then comes to the front over the app you were in. The left column turns into Bar, Alerts and General, with «‹ Sessions» to go back. Each change applies at once to the bar and is saved in `~/.pulse/settings.json`; a missing, broken or partly wrong file never stops Pulse, and each value that cannot be read takes its default.
  - Bar: cost in the pill (usage limits %, USD, or hidden), text size (small, normal, large), card layout with a preview of each (sections, bars, tiles first), the unfold motion with a ▶ preview (morph, cascade), and Reset position (back to the top center of the main screen).
  - Alerts: turn each alert on or off (waiting, done, context or limit high), the sound with ▶ to hear it (chord, soft, low, off), and the thresholds: context 60/85 % and usage limits 70/90 % (amber from · red and alert from), with a bar showing the zones.
  - General: close after the last session (5 s, 10 s, 30 s, 1 min), inactive after (5, 15, 30 min, 1 h), the show/hide shortcut (click and press the new keys; one with no Ctrl, Alt or Cmd, or one taken by another app, is refused and the old one stays), and Reset all.
  - At the foot of the settings column: the Pulse logo, its version and a link to the repository.
  - Each group has a title with a line saying what it is for; the title stays on top while its rows scroll, and the sidebar lists the section's groups to jump to, lighting the one in view. Room after the last group lets every group scroll up to the top, so each one lights in turn. Sections fade in without moving, so no scrollbar flashes and the width never jumps.
- Details and Settings use the pill's colors and material (the same background tones, cyan, red, and the soft gradient with a light top edge on panels), defined once in `src/lib/tokens.css`. The pill and card look exactly as before.
- The pill can snap to 6 points: top and bottom, at the left, center and right, 48 px in from the screen's edges. While dragging near one, an outline of the pill shows there, behind the pill, and it lights up when letting go would snap the pill to it. Anywhere else the pill stays exactly where it is dropped. Windows only for now; elsewhere the pill stays wherever it is dropped. A drag by the open card is saved and snaps too.
- Next to the lower half of the screen, the card opens upward.
- Details window, opened from the card's Details button (one at a time; reopening brings it forward on that session). Sessions on the left, each with its own identity color from its id, its folder, branch and status, in a scrolling list; the picked session on the right: context, 5-hour and 7-day limits, model and cost, session time, a scrolling timeline of its last 20 tools (newest first, with time and detail), the latest reply's token breakdown (cache read, cache written, input, in context, output), and buttons to show the transcript in its folder, copy the session id and open the project folder. Paths are looked up from the session in Rust, never taken from the page, and must be a local folder or file of the right kind. While Details is open the bar does not close by itself.
- Alerts in the pill: when a session starts waiting for you, finishes a task, or its context or a usage limit crosses 85 %, the pill lights its border in the alert's color (amber, green, red), beats twice and says why for about 3 s ("in Pulse", "finished in 2m 14s", "Context 86% compacts soon"), with a short chord made on the spot (no audio files) that differs per event: rising, resolving or repeated. A value wobbling around 85 % alerts once (re-armed under 80 %). No sound while the bar is hidden; on macOS the webview may keep it silent (untested). Two softer sounds and silence are built in for Settings. Reduced motion: no beat.
- Hover card: resting the mouse on the pill for 350 ms unfolds it into a card, with the pill kept as its header. It shows context (% with a 60/85 % bar, always with its number, and the context tokens), the 5-hour and 7-day limits with when each resets, and the session's model and effort, latest reply's tokens, cache, time and cost ("API" when it is a subscription's API equivalent), plus the folder and git branch (read from `.git/HEAD`, including worktrees) and the hide button. It folds back 300 ms after the mouse leaves. The default layout is sections with tiles and the default motion is a morph; two more layouts and a cascade motion are built in, to be chosen in Settings.
- Visibility controls: a small round hide button that drops out from under the pill on hover and a global shortcut, Ctrl+Alt+P (⌥⌘P on macOS), that hides and shows the bar with the same exit and entrance animations. A hidden bar comes back when a session starts waiting for you. On Windows the bar steps aside while a fullscreen app, a game or presentation mode is in front, and returns afterwards; on macOS a fullscreen app's Space is expected not to show it (untested). The entrance's rings and border flash take the status color (brand cyan for Ready). Hiding is not remembered, and a hidden bar still closes by itself.
- The bar opens and closes by itself: any hook event but `SessionEnd` starts it, detached, when it is not running (in under 1 s: the brand rings appear, the pill stretches out from them and its border flashes cyan), there is never more than one, and about 10 s after no session is active it shows "All sessions ended" and quits, drawing back into the rings first. A session with no activity for 15 minutes (no hook and no transcript write) is marked "Inactive", moves to the end of the list and no longer keeps the bar open; any new event makes it active again.
- The bar: a pill at the top center of the screen that shows the session needing you most (waiting on you, then working, then done), with its status and task time, model and effort, context % with a 60/85 % meter and 5-hour limit, plus how many other sessions are open. Click the counter or scroll over the pill to pick another session; it stays until it ends or you double-click the pill, and the counter turns amber while another session waits for you. It stays on top, never takes focus, has no taskbar or Dock icon, updates within 300 ms of a change, and remembers where you drag it (per monitor). Inter and JetBrains Mono are bundled.
- Brand assets: the pulse-ring logo (`assets/logo.svg`, with a small variant for 24 px and below) and app icons in the Slate · Cyan palette; `node scripts/icons.mjs` regenerates them.
- Context % where no statusLine runs (desktop app): resolved like Claude Code resolves its auto-compact window, by reading its env, settings, model catalog and cached auto windows (read-only). Each % says how it was obtained (`statusline`, `rule` or `evidence`); when it cannot be known for sure, only the token count is shown. The terminal statusLine checks this resolution against Claude's own % on every render.
- Repository foundations: contributing guide, security policy, issue and pull request templates, editor and line-ending settings.
