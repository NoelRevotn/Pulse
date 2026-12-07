# Changelog

All notable changes to Pulse are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.0.0-beta.1] - 2026-12-07

### Added

- **Low-end mode** (Settings › Look › Performance, Windows): the bar draws without the graphics card, for a little less memory on top of the trim above, with the same look and animations. **Restart now** applies it at once.

### Changed

- The bar asks WebView2 every minute to give back memory it no longer uses (never while the card is open): on Windows about 25–40 MB instead of ~90 in Task Manager, with the same look and animations.
- The snap point's placeholder is made when the pill is pressed and closed after the drop, instead of being kept hidden all session: about 15 MB less memory at rest.

### Fixed

- When the pill comes and goes, the figures (time, model, context, 5h) fade with the label instead of staying on screen while it shrinks into its rings.
- With several tools running in parallel, the pill stays Running until the last one ends, instead of showing Thinking when the first one finishes.
- A usage limit with no reset time is no longer kept for new sessions, where it could never expire.
- Setting up a newer Pulse over a running one restarts the bar on the new version, instead of leaving the old one open until it closed.
- On Windows, another always-on-top window no longer covers the pill until it is clicked: when another window comes to the front, the pill goes back on top within a second, without taking the focus.
- Pressing Esc in Claude Code, or rejecting a permission, now shows **Interrupted** at once, with a red glow for a few seconds, instead of leaving the pill working until the session goes inactive. Claude sends no hook then, so Pulse reads the transcript's last line by its shape only (who wrote it, what kind of blocks), never its text. If that format changes, the pill still settles after about a minute at the prompt.
- The pill no longer vanishes or jumps for a frame when its card opens or closes, most visible in Ready and Done. The bar's window keeps one size, with room for the card above and below the pill, and shows only the pill or the open card: Windows no longer repaints it mid-resize. Clicks pass through the rest.
- A pill dropped off the screen glides back in with a small bounce instead of jumping, and clicks into a snap point. Windows no longer pulls a pill dragged above the top back on its own.
- A pill dropped with its card open in the other half of the screen: the card folds, the pill lands, and the card opens the other way if the pointer is still on the pill.
- A pill dropped with its card open off any edge comes back with its card, whole on the screen, in one bounce, the same at the sides as at the top and bottom.
- Details: dragging a session, or Alt+↑/↓, only offers places among sessions with the same status, so it no longer jumps back after the drop. Rows slide into their new place.
- The pill now starts 48 px below the top of the screen, clear of browser tabs, instead of 8 px. A place saved by dragging is kept.
- A pill dropped partly off the screen moves back inside, 8 px from the edge, and grows inward when it widens. By a screen edge, the card lines up with the pill's side instead of running off the screen.
- The hide button under the pill hides while the pill is dragged.
- The hide button under the pill can be clicked. It used to vanish under the pointer, because crossing the pill to reach it opened the card. Now only the pill opens the card, and the button sits in its own spot 14 px below the pill.
- With several sessions, a usage-limit alert no longer repeats on every update. The account's 5h and 7d limits now use the highest current value across sessions.
- Clicking the pill without dragging no longer stops the card from opening.
- Leaving the card and coming back while it folds no longer reopens it at once. It finishes closing, and the card opens again after the usual rest on the pill. A slip under 300 ms still keeps it open.
- Switching from an inactive session back to an active one with the wheel opens the card again, without leaving and re-entering the pill.
- Broken or empty session files no longer stop the bar or a hook. When the bar starts it clears ended sessions, broken files and temp files left by a crash, and a session with no activity for 24 h is no longer shown.
- A new session shows the account's 5h and 7d usage right away. Claude Code sends the limits only after a session's first reply, so a session without them now shows the latest ones another session reported, as long as their window has not reset. They are kept in `~/.pulse/limits`, so they outlive the sessions that reported them.

### Changed

- An alert folds away when its time is up: its glow fades, the message folds and the figures unfold back, instead of vanishing at once. With reduced motion it ends at once, as before. The alert's beat and glow are a little subtler.
- The small labels in the dark theme (CONTEXT, THIS SESSION, group descriptions) are lighter, #7e8ea0, to reach WCAG AA contrast (4.5:1, was 2.8:1).
- Relicensed from MIT to Apache License 2.0, with a NOTICE file.

### Added

- Ctrl+Alt+Shift+P (⇧⌥⌘P on macOS) opens the settings from any app, also with the pill hidden. It is listed in Settings › General › Shortcut.
- The show/hide shortcut brings back a pill that is off every screen, for example after a monitor was unplugged.
- With no active session, the button under the pill closes Pulse at once instead of waiting for the close delay. The next Claude session opens it again.
- A short sound when Pulse opens and when the last session ends, in the chosen sound style. Settings › Alerts › **Open and close** turns it off.
- Details: drag sessions, or use Alt+↑/↓, to order them by importance. Urgency still comes first: a session waiting on you always leads. Your order decides between sessions with the same status, and the pill's wheel follows it.
- Details: **Remove** hides a stuck or finished session until it shows new activity. It asks once more before hiding. The order and removals are kept in `~/.pulse/sessions/view`.
- Settings › Bar › Look › Theme offers Light, next to Dark and System.
- `pulse setup` connects Pulse to Claude Code. A window first shows what will change and the exact diff of `~/.claude/settings.json`, and writes only after you confirm. Setup copies Pulse to `~/.pulse/bin`, saves a copy of your settings in `~/.pulse/backups/`, then adds Pulse's 10 hooks and its status line, leaving everything else as it was. A status line you already had keeps working (Pulse runs it after its own) and comes back on uninstall. `--yes` does the same without the window.
- `pulse uninstall` removes only what Pulse added. If settings.json was not changed since setup, it comes back byte for byte. It closes a running bar, and can also delete `~/.pulse`.
- Opening Pulse by hand (a double-click) before it is connected shows the setup window instead of the bar.
- Install scripts, `scripts/install.ps1` (Windows) and `scripts/install.sh` (macOS, Linux): they download the latest release to `~/.pulse/bin`, check it against the release's SHA256SUMS, and open the setup window. They work once a release publishes those files (#21).
- Fonts, in Settings › Bar › Look: Inter + JetBrains Mono (default), Geist + Geist Mono, IBM Plex Sans + Plex Mono, all bundled (OFL), or the system's (Segoe UI + Cascadia Code on Windows, SF Pro + SF Mono on macOS).
- Themes: Dark, or System, which follows the system's light or dark mode, live. Chosen in Settings › Bar › Look, next to Text size. The light theme is a soft grey with every text color at least 4.5:1 on all its backgrounds (WCAG AA, checked by a test for both themes), and brighter fills for bars and threshold zones (at least 3:1), set apart by a small gap. The themes are `dark.json` and `light.json` in `~/.pulse/themes/`, written there on first use and editable: only known color names and plain colors (`#hex`, `rgb()`, `rgba()`) are taken, and anything else keeps the built-in value. The title bar and scrollbars of Details follow the theme.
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

[Unreleased]: https://github.com/NoelRevotn/Pulse/compare/v1.0.0-beta.1...HEAD
[1.0.0-beta.1]: https://github.com/NoelRevotn/Pulse/releases/tag/v1.0.0-beta.1
