# Claude Code payloads

What Claude Code actually sends to hooks and to the statusLine, as observed on
**Claude Code 2.1.337, Windows 11**, in the terminal (`claude`), in headless mode
(`claude -p`) and in the Code tab of the desktop app. Spike for issue #4.

Redacted examples live in [`src-tauri/tests/fixtures/claude/`](../src-tauri/tests/fixtures/claude/).
Every free-text value (prompts, replies, file contents, commands, tool output) is
replaced with `<redacted>`, and ids and paths are fake.

## How it was captured

A throwaway project registered `pulse log hook` for every event below and
`pulse log statusline` as the statusLine, in its own `.claude/settings.local.json`.
`pulse log` (a temporary command, replaced by `pulse hook` in #6) appended the raw stdin payload to `~/.pulse/logs/<label>.jsonl`,
printed nothing and always exited 0.

## Hook events

All hook payloads carry `session_id`, `transcript_path`, `cwd`,
`scratchpad_dir` and `hook_event_name`. Most also carry `prompt_id`,
`permission_mode` (`default`, `auto`, …) and `effort.level`.

| Event | Pulse uses it for | Extra fields |
|---|---|---|
| `SessionStart` | Open the bar | `source` (`startup`), `model` (terminal only, missing in the desktop app) |
| `UserPromptSubmit` | Running | `prompt` ⚠️ |
| `PreToolUse` | Running + current tool | `tool_name`, `tool_use_id`, `tool_input` ⚠️, `mcp_server` (MCP tools) |
| `PermissionRequest` | Waiting | `tool_name`, `tool_input` ⚠️, `permission_suggestions` |
| `Notification` | Waiting; `idle_prompt` ends a turn left working | `notification_type` (`permission_prompt`, `idle_prompt`), `message` |
| `PostToolUse` | Running, tool timing | `tool_name`, `duration_ms`, `tool_input` ⚠️, `tool_response` ⚠️ |
| `Stop` | Done | `stop_hook_active`, `background_tasks[]`, `session_crons[]`, `last_assistant_message` ⚠️ |
| `SubagentStop` | Subagent finished | `agent_id`, `agent_type`, `agent_transcript_path`, `last_assistant_message` ⚠️ (terminal only) |
| `SessionEnd` | Close the bar | `reason` (`prompt_input_exit`, `other`) |

Order seen when a tool needs approval: `PreToolUse` → `PermissionRequest` →
`Notification` → (user approves) → `PostToolUse`.

Known limit: nothing marks the approval itself. No hook fires, the
transcript gets nothing until the tool's result, and the statusLine knows
nothing of permissions. So after an approval the pill stays **Waiting** until
the tool ends, even for a long command; any guess would also end real waits.

Tools can run in parallel: each `PreToolUse` and `PostToolUse` carries
`tool_use_id`, and Pulse stays Running until the last open call ends.

`PreCompact` was registered but never fired: the sessions were too short to compact.

⚠️ = can contain the user's prompts, replies, files or commands. Pulse must never
store these fields. Tool details are truncated to 40 characters (rulebook §9).

## statusLine

Runs **only in the terminal**. It runs after every turn and while idle (17 calls in a short
session). Fields that matter to Pulse:

| Field | Notes |
|---|---|
| `model.id`, `model.display_name` | e.g. `claude-opus-5-5`, `Opus 5.5` |
| `session_name` | Can be derived from the prompt: treat as private text |
| `cost.total_cost_usd`, `cost.total_duration_ms` | Float or int (`0` at start) |
| `context_window.used_percentage`, `remaining_percentage` | **`null` before the first reply**, see `statusline-start.json` |
| `context_window.context_window_size`, `total_input_tokens`, `current_usage.*` | `current_usage` is `null` before the first reply |
| `rate_limits.five_hour` / `seven_day` | `used_percentage` and `resets_at` (Unix seconds) |
| `exceeds_200k_tokens`, `fast_mode`, `thinking.enabled`, `prompt_cache.*` | Not needed for the beta |

### Context % (resolved in #35)

Since Claude Code v2.1.336, `used_percentage` = `round(100 × total_input_tokens / W)`,
where W is the session's **auto-compact window**, the same one `/context` and the
desktop sidebar show. It is not `context_window_size`, the model's full window.
Before v2.1.336 the statusLine divided by the full window. Before v2.1.334 every
session ran at the full window.

Claude Code resolves W in this order (source: its code and the model-config docs):
a window raised for this conversation → `CLAUDE_CODE_AUTO_COMPACT_WINDOW` →
`--autocompact` → settings (`managed` first; `modelSettings.<id>.autoCompactWindow`
beats a top-level `autoCompactWindow`) → `auto`, a server-tuned value (400K on
current 1M models). With auto-compaction off (`autoCompactEnabled: false`,
`DISABLE_COMPACT`), W is the full window. A conversation runs raised (full window)
when it is resumed past 400K, carries more than about 180K of system prompt, or
belongs to the desktop app's scheduled tasks. The one-time "Autocompact now
defaults to 400k" prompt also changes it per model.

Where no statusLine runs, Pulse reads the same inputs, **read-only**: the env, the
settings files (only the window keys), the model catalog in
`~/.claude/cache/model-catalog/*-{cc,ccd}.json` (`max_input_tokens`), and from
`~/.claude.json` only the cached auto windows
(`cachedGrowthBookFeatures.tengu_glimmering_blanket.windows`) and the prompt state.
Each % carries a `ctx_source`:

- `statusline`: Claude's own value (terminal).
- `rule`: fixed by settings, env, auto-compaction off, or a version before 2.1.334. Exact.
- `evidence`: `auto`, once the surface (terminal or desktop), model and version
  have shown which window they use. A session Pulse saw start (`SessionStart`
  startup or clear; not resumed, not joined midway) past 1.25× the auto
  window proves the full window (a turn can overshoot before compacting, so just
  past it proves nothing), and an auto compaction below it proves `auto`.
  Evidence expires when the version or the prompt state changes. Seeing both regimes on
  the same version (a scheduled task or a huge system prompt raises one
  conversation) makes it ambiguous: no % until the version changes. A
  conversation that has ever passed the auto window (`peak_tokens`) gets no
  `auto` % afterwards, even after compacting, since Claude Code may keep it raised.
- A 1M catalog window is trusted only for native-1M models (those with a cached
  auto window) and without `CLAUDE_CODE_DISABLE_1M_CONTEXT`; others can run at
  200K unless opted in with `[1m]`, which transcripts do not show.

Without such certainty, `ctx_pct` stays empty and only tokens are known. `CLAUDE_CONFIG_DIR` is honoured.
Known limits, never a crash: managed drop-in files, OS policy (registry/MDM) and
`--autocompact` are not read, and project settings are read from the session's
`cwd` only (not its repo root); a window set only there is missed, which can give an
`evidence` % against the wrong window. VS Code and SDK sessions share the terminal's
evidence, and the self-check only covers Claude Code versions the terminal runs. Every
terminal statusLine render also checks this resolution against Claude's own %
(`~/.pulse/models.json`, `checks`), and a single mismatch turns the `evidence`
tier off for that model on that Claude Code version.

## Interrupts: read from the transcript's shape

Claude Code fires **no hook** when the user presses Esc or rejects a
permission: no `Stop`, so the pill would stay working. It does append a line
to the transcript. Across 16 real interrupts (2.1.308 to 2.1.337, terminal and
desktop app), that line was always a `user` line whose content is a list of
`text` blocks, with no `permissionMode` or `promptSource`:

| Main-conversation line | Shape |
|---|---|
| Terminal prompt | `user`, content a plain string |
| Desktop-app prompt | `user`, content `text` blocks, **with** `permissionMode`, `promptSource` |
| Tool result, rejected permission | `user`, content `tool_result` blocks |
| **Interrupt** | `user`, content `text` blocks, **without** them |

While a session is working, the bar watches its transcript. On a change it
reads the last main-conversation line's **shape only**: `type`, `isSidechain`,
`isMeta`, whether `permissionMode` or `promptSource` exist, the blocks'
`type`, and `timestamp` (an interrupt from before the turn's prompt is
ignored). Serde skips every text field: no prompt or reply is kept, logged or
compared. An interrupted turn shows **Interrupted**, with no "finished" alert.

This format is not a documented contract. If it changes, `Notification`
`idle_prompt` (sent after about a minute at the prompt) still ends a turn left
in Thinking or Running, never one waiting on a permission.

## Terminal vs desktop app

| | Terminal | Desktop app (Code tab) |
|---|---|---|
| Hooks from `.claude/settings.local.json` | ✅ | ✅ |
| statusLine | ✅ | ❌ never called |
| `SessionStart.model` | ✅ | ❌ missing |
| `SessionEnd` | ✅ | ❌ not observed |

Consequences:

- In the desktop app, model, context and limits must come from the transcript
  (`transcript_path`), which is the fallback planned in #8.
- The bar cannot rely on `SessionEnd` alone to close. Stale-session detection (#11)
  is required.

## A process started by a hook outlives it

A `SessionStart` hook started a hidden child process and exited. The child was still
alive 10 s later, in the terminal, in `claude -p` and in the desktop app. A hook
can therefore launch the bar (#11) without keeping Claude Code waiting.

## Token cost: 0

Same prompt in `claude -p`, same folder, with and without Pulse's hooks:

| Run | Input tokens (incl. cache) |
|---|---|
| With Pulse hooks + statusLine | 39,281 |
| Without them | 39,281 |

The transcripts confirm it: no Pulse hook added anything to the context. Pulse adds
**0 tokens**, as long as hooks print nothing (the empty-stdout rule).

Use the same comparison when re-running this test. Turning off *all* hooks with
`disableAllHooks` also disables other plugins' hooks, some of which do add context,
so the two runs would differ for reasons that have nothing to do with Pulse.
