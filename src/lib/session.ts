// Session data and its formatting, shared by the bar and the Details window.

export type Status = 'ready' | 'thinking' | 'running' | 'waiting' | 'compacting' | 'done' | 'idle'
// The fields the UI uses; see `Session` in src-tauri/src/state/mod.rs.
export type Session = {
  agent: string
  session_id: string
  status: Status
  status_detail: string | null
  updated_at: number
  turn_started_at: number | null
  model: string | null
  model_id: string | null
  effort: string | null
  ctx_pct: number | null
  limits: { five_h: Limit | null; seven_d: Limit | null } | null
  started_at: number
  cwd: string | null
  project: string | null
  branch: string | null
  /** The latest reply's usage. */
  tokens: {
    in: number
    out: number
    cache_read: number
    cache_write: number
  } | null
  cost_usd: number | null
  transcript_path: string | null
  /** Most recent last, at most 20. `at` in Unix ms. */
  tools: { name: string; detail: string | null; at: number }[]
  /** No activity for a while (15 min by default, in settings): shown last and greyed, and it does not keep the bar open. */
  inactive: boolean
}

/** `resets_at` in Unix seconds. */
export type Limit = { pct: number; resets_at: number | null }

export const LABELS: Record<Status, string> = {
  ready: 'Ready',
  thinking: 'Thinking…',
  running: 'Running',
  waiting: 'Waiting for you',
  compacting: 'Compacting…',
  done: 'Done',
  idle: 'Ended',
}
export const WORKING: Status[] = ['thinking', 'running', 'waiting', 'compacting']
/** `status_detail` of a turn the user cut short (INTERRUPTED in src-tauri/src/state/mod.rs). */
export const INTERRUPTED = 'interrupted'

/** What a session is doing, in words. */
export const statusLabel = (s: Session) =>
  s.inactive
    ? 'Inactive'
    : s.status === 'running' && s.status_detail
      ? `Running: ${s.status_detail}`
      : s.status === 'done' && s.status_detail === INTERRUPTED
        ? 'Interrupted'
        : LABELS[s.status]

/** A limit whose window has reset since it was reported: its % is stale, so none is shown. */
export const currentLimit = (l: Limit | null | undefined, now: number) =>
  l && (l.resets_at == null || l.resets_at * 1000 > now) ? l : null

/** "Opus 5.5" from the statusLine, or from an id like "claude-opus-5-5". */
export function shortModel(s: Session): string | null {
  if (s.model) return s.model
  // Anchored, so a date suffix (claude-sonnet-4-20250514) is never read as a minor version.
  const m = s.model_id?.match(/^claude-([a-z]+)-(\d+)(?:-(\d{1,2}))?(?:-\d{8})?$/)
  if (!m) return s.model_id
  const name = m[1][0].toUpperCase() + m[1].slice(1)
  return `${name} ${m[2]}${m[3] ? `.${m[3]}` : ''}`
}

export function elapsed(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000))
  if (s < 60) return `${s}s`
  if (s < 3600) return `${Math.floor(s / 60)}m ${String(s % 60).padStart(2, '0')}s`
  return `${Math.floor(s / 3600)}h ${String(Math.floor(s / 60) % 60).padStart(2, '0')}m`
}

/** 12400 → "12.4k". */
export function count(n: number): string {
  if (n < 1000) return `${n}`
  // 999 950 rounds to 1000k: show it as 1M.
  if (n < 999_950) return `${+(n / 1e3).toFixed(1)}k`
  return `${+(n / 1e6).toFixed(1)}M`
}

export function resetText(l: Limit, now: number): string | null {
  if (l.resets_at == null) return null
  const min = Math.ceil((l.resets_at * 1000 - now) / 60_000)
  if (min < 60) return `resets in ${min}m`
  if (min < 1440) return `resets in ${Math.floor(min / 60)}h ${String(min % 60).padStart(2, '0')}m`
  // English UI, 24 h clock: fits the column in any locale.
  const at = new Date(l.resets_at * 1000)
  return `resets ${at.toLocaleString('en-GB', { weekday: 'short', hour: '2-digit', minute: '2-digit' })}`
}

export function usd(s: Session): string | null {
  if (s.cost_usd == null) return null
  return s.cost_usd > 0 && s.cost_usd < 0.01 ? '<$0.01' : `$${s.cost_usd.toFixed(2)}`
}
