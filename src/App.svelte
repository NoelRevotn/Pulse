<script lang="ts">
  import { invoke } from '@tauri-apps/api/core'
  import { listen } from '@tauri-apps/api/event'
  import { getCurrentWindow } from '@tauri-apps/api/window'
  import { onMount } from 'svelte'

  type Status = 'ready' | 'thinking' | 'running' | 'waiting' | 'compacting' | 'done' | 'idle'
  // The fields the pill shows; see `Session` in src-tauri/src/state/mod.rs.
  type Session = {
    session_id: string
    status: Status
    status_detail: string | null
    updated_at: number
    turn_started_at: number | null
    model: string | null
    model_id: string | null
    effort: string | null
    ctx_pct: number | null
    limits: { five_h: { pct: number } | null } | null
  }

  const LABELS: Record<Status, string> = {
    ready: 'Ready',
    thinking: 'Thinking…',
    running: 'Running',
    waiting: 'Waiting for you',
    compacting: 'Compacting…',
    done: 'Done',
    idle: 'Ended',
  }
  const WORKING: Status[] = ['thinking', 'running', 'waiting', 'compacting']

  let sessions: Session[] = $state([])
  let now = $state(Date.now())
  let pill: HTMLElement

  const top = $derived(sessions[0])
  const label = $derived(
    top?.status === 'running' && top.status_detail
      ? `Running: ${top.status_detail}`
      : top && LABELS[top.status],
  )
  const since = $derived(top && (top.turn_started_at ?? top.updated_at))
  const five = $derived(top?.limits?.five_h?.pct)

  /** "Opus 5.5" from the statusLine, or from an id like "claude-opus-5-5". */
  function shortModel(s: Session): string | null {
    if (s.model) return s.model
    // Anchored, so a date suffix (claude-sonnet-4-20250514) is never read as a minor version.
    const m = s.model_id?.match(/^claude-([a-z]+)-(\d+)(?:-(\d{1,2}))?(?:-\d{8})?$/)
    if (!m) return s.model_id
    const name = m[1][0].toUpperCase() + m[1].slice(1)
    return `${name} ${m[2]}${m[3] ? `.${m[3]}` : ''}`
  }

  function elapsed(ms: number): string {
    const s = Math.max(0, Math.floor(ms / 1000))
    if (s < 60) return `${s}s`
    if (s < 3600) return `${Math.floor(s / 60)}m ${String(s % 60).padStart(2, '0')}s`
    return `${Math.floor(s / 3600)}h ${String(Math.floor(s / 60) % 60).padStart(2, '0')}m`
  }

  function drag(e: MouseEvent) {
    if (e.button === 0) getCurrentWindow().startDragging()
  }

  onMount(() => {
    // Listen first: a snapshot fetched before that could overwrite a newer event.
    const unlisten = listen<Session[]>('sessions', (e) => (sessions = e.payload))
    unlisten.then(() => invoke<Session[]>('sessions')).then((s) => (sessions = s))
    const tick = setInterval(() => (now = Date.now()), 1000)
    // The window is as big as the pill, so it never covers anything else.
    const fit = new ResizeObserver(() => {
      const r = pill.getBoundingClientRect()
      invoke('fit', { width: Math.ceil(r.width), height: Math.ceil(r.height) })
    })
    fit.observe(pill)
    return () => {
      unlisten.then((f) => f())
      clearInterval(tick)
      fit.disconnect()
    }
  })
</script>

<!-- svelte-ignore a11y_no_static_element_interactions: dragging is mouse-only by nature -->
<div class="pill" bind:this={pill} onmousedown={drag}>
  {#if top}
    <span class="dot {top.status}" aria-hidden="true"></span>
    <!-- Only the status is announced; the ticking timer would repeat every second. -->
    <span class="status {top.status}" role="status">{label}</span>
    {#if WORKING.includes(top.status) && since}
      <span class="muted mono">{elapsed(now - since)}</span>
    {/if}
    {#if shortModel(top)}
      <span class="sep" aria-hidden="true">·</span>
      <span class="muted">{shortModel(top)}{top.effort ? ` ${top.effort}` : ''}</span>
    {/if}
    {#if top.ctx_pct != null}
      <span class="sep" aria-hidden="true">·</span>
      <span class="muted mono">{Math.round(top.ctx_pct)}% ctx</span>
    {/if}
    {#if five != null}
      <span class="sep" aria-hidden="true">·</span>
      <span class="muted mono">5h {Math.round(five)}%</span>
    {/if}
    {#if sessions.length > 1}
      <span class="more mono" title="{sessions.length} open sessions">+{sessions.length - 1}</span>
    {/if}
  {:else}
    <span class="dot idle" aria-hidden="true"></span>
    <span class="muted">No active sessions</span>
  {/if}
</div>

<style>
  /* Slate · Cyan, dark. Themes arrive in #17. */
  :global(html, body) {
    margin: 0;
    background: transparent;
    overflow: hidden;
    user-select: none;
    cursor: default;
  }

  .pill {
    --surface: #171d25;
    --border: #283240;
    --text: #e6edf5;
    --muted: #8fa0b3;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 12px;
    box-sizing: border-box;
    border: 1px solid var(--border);
    border-radius: 14px;
    background: var(--surface);
    color: var(--text);
    font: 500 12.5px/1 Inter, sans-serif;
    white-space: nowrap;
  }

  .mono {
    font-family: 'JetBrains Mono', monospace;
    font-size: 11.5px;
  }

  .muted,
  .sep {
    color: var(--muted);
  }

  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: currentColor;
    flex: none;
  }

  .ready,
  .idle {
    color: #8494a6;
  }
  .thinking,
  .compacting {
    color: #38c8f0;
  }
  .running {
    color: #a08cff;
  }
  .waiting {
    color: #f2b544;
  }
  .done {
    color: #5ccb8a;
  }

  .status.ready {
    color: var(--text);
  }

  .more {
    margin-left: 2px;
    padding: 1px 6px;
    border-radius: 8px;
    background: var(--border);
    color: var(--text);
  }

  @media (prefers-reduced-motion: no-preference) {
    .dot.thinking,
    .dot.running,
    .dot.compacting {
      animation: beat 1.6s ease-in-out infinite;
    }
  }

  @keyframes beat {
    50% {
      opacity: 0.45;
    }
  }
</style>
