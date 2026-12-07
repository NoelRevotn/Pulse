<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/banner-dark.svg">
    <img src="assets/readme/banner-light.svg" alt="Pulse: know what your coding agent is doing, without switching windows." width="860">
  </picture>
</p>

<p align="center">
  A small always-on-top status bar for <strong>Claude Code</strong>. It opens with your first session,<br>
  shows what the agent is doing right now, and tells you the moment it needs you.
</p>

<p align="center">
  <a href="https://github.com/NoelRevotn/Pulse/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/NoelRevotn/Pulse/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/NoelRevotn/Pulse/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/NoelRevotn/Pulse?include_prereleases&label=release&color=38c8f0"></a>
  <a href="LICENSE"><img alt="License: Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-38c8f0"></a>
  <a href="#install"><img alt="Platforms: Windows, macOS (experimental)" src="https://img.shields.io/badge/platform-Windows%20%C2%B7%20macOS%20(experimental)-5ccb8a"></a>
  <a href="#privacy-and-security"><img alt="No telemetry" src="https://img.shields.io/badge/telemetry-none-5ccb8a"></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#privacy-and-security">Privacy</a> ·
  <a href="#faq">FAQ</a> ·
  <a href="#development">Development</a>
</p>

<p align="center">
  <img src="assets/readme/hero.webp" alt="The Pulse pill appearing, then going from Ready to Thinking, Running: Bash, a Waiting for you alert and Done." width="480">
</p>

## Why Pulse

You start Claude Code on a task and switch to another window. From then on you don't know whether it has finished, is stuck **waiting for your permission**, or is running out of context or usage. So you keep switching back to check, or you lose minutes to a prompt nobody answered.

Pulse puts that state in a small pill that floats above your other windows. You see the answer at a glance, and when Claude needs you, the pill tells you.

It's built for developers who run one or more Claude Code sessions at a time and want to keep working elsewhere while they run.

## Features

|  |  |
|---|---|
| **Live status.** Ready, Thinking, Running (with the tool's name), Waiting, Compacting, Done and Interrupted, with how long it has been working. | **Alerts that reach you.** When Claude needs permission or finishes, the pill glows and can play a short sound. |
| **Hover card.** Context use, 5-hour and 7-day usage limits with their reset times, tokens, cache and cost. | **Several sessions.** The pill follows the one that needs you most; scroll over it to switch. **Details** lists them all with a tool timeline. |
| **Out of your way.** Drag it anywhere; it snaps to six points along the top and bottom edges and remembers its place. Hide it with a shortcut; it hides for fullscreen apps too. | **Yours to tune.** Dark, light or system theme, four fonts, three text sizes, what the pill and card show, alert sounds. |
| **Light.** About 25–40 MB of memory on Windows. Its hooks answer in about 13 ms and print nothing. | **Clean in, clean out.** Setup shows the exact change before writing; uninstall puts your settings back byte for byte. |

## What the pill shows

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/readme/states.png" alt="Pills for Ready, Thinking, Running: Bash, Waiting for you and Done." width="100%">
    </td>
    <td width="50%" valign="top">
      <img src="assets/readme/card.webp" alt="Hovering the pill opens a card with context, usage limits, tokens and cost; leaving folds it." width="100%">
    </td>
  </tr>
  <tr>
    <td valign="top">The status, then the time on it, model and effort, context used and your 5-hour usage. An alert replaces the figures for a moment.</td>
    <td valign="top">Rest the pointer on the pill to open its card. It folds when you leave.</td>
  </tr>
</table>

| Status | Meaning |
|---|---|
| **Ready** | The session is open and waiting for your next prompt. |
| **Thinking…** | Claude is working on your prompt. |
| **Running: *tool*** | A tool is running (Bash, Edit, Read…). With several in parallel it stays Running until the last one ends. |
| **Waiting for you** | Claude asked for permission. The pill glows amber until you answer. |
| **Compacting…** | Claude is compacting the conversation's context. |
| **Done** | The turn finished; the alert says how long it took. |
| **Interrupted** | You pressed Esc or rejected a permission. |
| **Ended** | The session closed. When none is left, the pill says so and closes itself. |

## Install

Pulse is in **beta**. Builds are not code-signed yet; see [Unsigned builds](#unsigned-builds).

**Windows 10/11** (PowerShell):

```powershell
irm https://github.com/NoelRevotn/Pulse/releases/latest/download/install.ps1 | iex
```

**macOS** (experimental, Apple silicon and Intel):

```sh
curl -fsSL https://github.com/NoelRevotn/Pulse/releases/latest/download/install.sh | sh
```

The script downloads the latest release to `~/.pulse/bin`, checks it against the release's `SHA256SUMS`, and opens Pulse's setup window. It never touches Claude Code's settings by itself.

**Portable:** download `pulse-windows-x64.exe` from the [latest release](https://github.com/NoelRevotn/Pulse/releases/latest) and double-click it. Before it's connected, opening Pulse shows the same setup window. You can also run `pulse setup` from a terminal.

### What setup changes

<img src="assets/readme/setup.png" alt="The Pulse setup window: what it installs, the backup, and the exact change to settings.json, with Cancel and Set up buttons." width="420" align="right">

Nothing changes until you press **Set up**. Then Pulse:

1. Copies itself to `~/.pulse/bin`, where Claude Code runs it.
2. Saves a copy of your `~/.claude/settings.json` in `~/.pulse/backups/`.
3. Adds its 10 hooks and its status line to that file. Everything already there stays as it is. A status line you already had keeps working: Pulse runs it after its own, and gives it back on uninstall.

Click **See the exact change** to review the diff first. `pulse setup --yes` does the same without the window.

Start a new Claude Code session and the pill appears.

<br clear="right">

### Unsigned builds

The install scripts download with PowerShell or `curl`, so Windows and macOS don't block them. If you download the file from a browser instead:

- **Windows SmartScreen:** "Windows protected your PC" → **More info** → **Run anyway**.
- **macOS Gatekeeper:** run `xattr -d com.apple.quarantine <file>` on the downloaded file.

Each release includes a `SHA256SUMS` file; the install scripts refuse a download that doesn't match it.

## Using Pulse

| Action | How |
|---|---|
| Show or hide the pill | **Ctrl+Alt+P** (⌥⌘P on macOS), or the small button under the pill. You can change the shortcut in Settings. |
| Open Settings from anywhere | **Ctrl+Alt+Shift+P** (⇧⌥⌘P), even with the pill hidden. |
| See a session's details | Hover the pill and press **Details** on its card. |
| Switch session | Scroll over the pill, or click `+2`. Double-click the pill to follow the most urgent one again. |
| Move it | Drag the pill. Near the top or bottom edge (left, center or right) it snaps into place, and it remembers where you left it. |
| Close it | It closes on its own a few seconds after your last session ends. With no active session, the button under the pill closes it at once. |

<table>
  <tr>
    <td width="50%"><img src="assets/readme/details.png" alt="The Details window: three demo sessions, one waiting for permission, with context, limits, model, a tool timeline and token use." width="100%"></td>
    <td width="50%"><img src="assets/readme/settings.png" alt="Pulse settings: theme, font, text size, cost display and card layout." width="100%"></td>
  </tr>
  <tr>
    <td align="center"><b>Details:</b> every session, its tools and tokens.</td>
    <td align="center"><b>Settings:</b> look, alerts, shortcuts and performance.</td>
  </tr>
</table>

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/architecture-dark.svg">
  <img src="assets/readme/architecture-light.svg" alt="Claude Code calls pulse hook and pulse statusline, which write one JSON file per session under ~/.pulse/sessions; the Pulse bar watches those files and draws the pill, card and Details." width="100%">
</picture>

- **Hooks, not polling.** Claude Code calls `pulse hook` on 10 events and `pulse statusline` after each turn. Each call reads the event, updates the session's state and exits. It always exits 0 and prints nothing, so it can never block or change Claude's work.
- **Files as the interface.** State is written atomically (a temp file, then a rename) to one JSON file per session in `~/.pulse/sessions`.
- **A bar that watches.** The bar ([Tauri](https://tauri.app) + Rust + [Svelte](https://svelte.dev)) watches that folder and redraws as soon as a file changes. If it isn't running, the next hook starts it.
- **Your status line keeps working.** If you had one, Pulse runs it after its own and prints its output, so you see what you saw before.

## Privacy and security

- **Local only.** Pulse makes no network requests and sends no telemetry.
- **Metadata only.** It keeps status, tool names, token counts, model and timings. It never stores your prompts, Claude's replies, file contents or commands.
- **One file, touched twice.** Pulse edits `~/.claude/settings.json` only during `pulse setup` and `pulse uninstall`, after a backup and your confirmation.

Found a security problem? Please report it privately, as described in [SECURITY.md](SECURITY.md).

## Uninstall

```sh
pulse uninstall
```

It removes only what Pulse added and closes the bar. If `settings.json` wasn't changed since setup, it comes back byte for byte. Add `--all` to also delete `~/.pulse`, and `--yes` to skip the window.

## Known limitations

- **Claude Code only, for now.** The design keeps one module per coding agent (`src-tauri/src/agents/`), so others can follow.
- **macOS is experimental.** It builds and passes tests in CI but hasn't been used on a real Mac yet. Snap points are Windows only ([#48](https://github.com/NoelRevotn/Pulse/issues/48)). The install script has a Linux path too, but Linux isn't tested.
- **Unsigned builds** during the beta.
- **Approving a permission isn't announced.** Claude Code sends nothing when you approve, so the pill stays *Waiting* until that tool finishes.
- **Interrupted is inferred.** Claude sends no hook for Esc, so Pulse reads the shape of the transcript's last line (who wrote it, what kind of blocks), never its text. If that format changes, the pill still settles about a minute later.
- **The status line runs only in the terminal.** In the desktop app's Code tab, model, context and limits arrive later or not at all.

## FAQ

<details>
<summary><b>Does it slow Claude Code down?</b></summary>

No. Each hook is a short native process that answers in about 13 ms (median, measured on a Windows desktop) and prints nothing. Claude Code doesn't wait for the bar.
</details>

<details>
<summary><b>How much memory does it use?</b></summary>

About 25–40 MB in Task Manager on Windows. Pulse asks WebView2 to give back memory it isn't using every minute. **Low-end mode** (Settings › Look › Performance, Windows) also turns off the graphics card for drawing.
</details>

<details>
<summary><b>Can it read my prompts or code?</b></summary>

It receives what Claude Code sends to hooks, and some of that includes text. Pulse keeps only metadata (status, tool names, tokens, timings) and drops the rest at once. Nothing leaves your machine. See [docs/payloads.md](docs/payloads.md) for every field it uses.
</details>

<details>
<summary><b>What does "5h 34%" mean?</b></summary>

Your account's 5-hour usage limit, as Claude Code reports it. The card shows the 7-day limit too, with reset times. With an API key, Pulse shows the session's cost in dollars instead. You can choose limits, dollars or nothing in Settings.
</details>

<details>
<summary><b>The pill disappeared. Where is it?</b></summary>

Press **Ctrl+Alt+P**. It also brings back a pill left off-screen, for example after unplugging a monitor.
</details>

## Development

Requirements: [Rust](https://rustup.rs) 1.92+, [Node.js](https://nodejs.org) 20.19+ or 22.12+, and on Windows the WebView2 runtime (preinstalled on Windows 11).

```sh
npm install
npm run tauri dev       # run the bar with hot reload
npm run check           # svelte-check + TypeScript
npm run install:local   # build a release and install it to ~/.pulse/bin
cd src-tauri && cargo test
```

Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request: one issue, one branch, one PR, Conventional Commits. Changes are listed in [CHANGELOG.md](CHANGELOG.md).

<details>
<summary><b>Repository layout</b></summary>

```
.github/              CI, issue and pull request templates
assets/               Logo, icons and the images in this README
docs/payloads.md      What Claude Code sends to hooks and the status line
scripts/              Install scripts and local build helpers
src/                  The UI (Svelte 5): pill and card, Details, Settings, Setup
  lib/                Shared state, sessions, settings, sounds, themes, tokens
src-tauri/            The core (Rust, Tauri v2)
  src/agents/         One module per coding agent: hooks and status line
  src/app/            The bar: windows, position, visibility, memory
  src/cli/            pulse setup and pulse uninstall
  src/state/          Sessions on disk: atomic writes, models, limits
  tests/              Hook CLI tests and redacted payload fixtures
  themes/             Built-in color themes
```
</details>

## Credits and license

Designed and built by **Noel Echeverría**: [GitHub](https://github.com/NoelRevotn) · [Portfolio](https://noelrevotn.github.io/noel-site/en/).

Pulse is licensed under the [Apache License 2.0](LICENSE). The Pulse name and logo are not covered by that license; see [NOTICE](NOTICE). It bundles the [Inter](https://github.com/rsms/inter) and [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) fonts under the SIL Open Font License 1.1, and is built with [Tauri](https://tauri.app), [Svelte](https://svelte.dev) and Rust.

Pulse is an independent project, not affiliated with or endorsed by Anthropic. Claude and Claude Code are trademarks of Anthropic.
