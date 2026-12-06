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
| `Notification` | Waiting | `notification_type` (`permission_prompt`), `message` |
| `PostToolUse` | Running, tool timing | `tool_name`, `duration_ms`, `tool_input` ⚠️, `tool_response` ⚠️ |
| `Stop` | Done | `stop_hook_active`, `background_tasks[]`, `session_crons[]`, `last_assistant_message` ⚠️ |
| `SubagentStop` | Subagent finished | `agent_id`, `agent_type`, `agent_transcript_path`, `last_assistant_message` ⚠️ (terminal only) |
| `SessionEnd` | Close the bar | `reason` (`prompt_input_exit`, `other`) |

Order seen when a tool needs approval: `PreToolUse` → `PermissionRequest` →
`Notification` → (user approves) → `PostToolUse`.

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

Open question for #8: `used_percentage` was 13 while `current_usage` added up to about 5%
of `context_window_size` (1,000,000). The percentage is probably measured against
the auto-compact threshold, not the full window. Pulse should show Claude Code's own
`used_percentage` and only compute its own when that field is missing.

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
