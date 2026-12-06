<script lang="ts">
  import { invoke } from '@tauri-apps/api/core'
  import { listen } from '@tauri-apps/api/event'
  import { getCurrentWindow } from '@tauri-apps/api/window'
  import { onMount } from 'svelte'
  // Wheel steps at most this often: a trackpad sends dozens of events per gesture.
  const WHEEL_EVERY_MS = 200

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
  /** A session the user picked; null follows the one that most needs them. */
  let pinned: string | null = $state(null)

  // A picked session that has ended falls back to automatic.
  const top = $derived(sessions.find((s) => s.session_id === pinned) ?? sessions[0])
  const index = $derived(sessions.indexOf(top))
  const isPinned = $derived(pinned != null && top?.session_id === pinned)
  // Forget a pick once its session has ended, so a later resume is not picked silently.
  $effect(() => {
    if (pinned && !sessions.some((s) => s.session_id === pinned)) pinned = null
  })
  // Shown while the user looks at another session, so nothing urgent is hidden.
  const waitingElsewhere = $derived(
    sessions.filter((s) => s.status === 'waiting' && s !== top).length,
  )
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

  /** Shows the next (+1) or previous (-1) session and keeps it. */
  function step(by: number) {
    if (sessions.length < 2) return
    const n = sessions.length
    pinned = sessions[(index + by + n) % n].session_id
  }

  let lastWheel = 0
  function wheel(e: WheelEvent) {
    if (e.deltaY === 0 || e.timeStamp - lastWheel < WHEEL_EVERY_MS) return
    lastWheel = e.timeStamp
    step(e.deltaY > 0 ? 1 : -1)
  }

  // A drag starts once the mouse moves a little, so clicks still reach the pill.
  let press: { x: number; y: number } | null = null
  function down(e: MouseEvent) {
    press = e.button === 0 ? { x: e.screenX, y: e.screenY } : null
  }
  function move(e: MouseEvent) {
    // Released outside the pill: no button held any more, so no drag.
    if (e.buttons !== 1) press = null
    if (press && Math.hypot(e.screenX - press.x, e.screenY - press.y) > 3) {
      press = null
      getCurrentWindow().startDragging()
    }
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

<!-- svelte-ignore a11y_no_static_element_interactions: drag, wheel and double click are mouse shortcuts; the button below does the same -->
<div
  class="pill"
  bind:this={pill}
  onmousedown={down}
  onmousemove={move}
  onmouseup={() => (press = null)}
  onwheel={wheel}
  ondblclick={() => (pinned = null)}
>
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
      <button
        class="more mono"
        class:alert={waitingElsewhere > 0}
        onmousedown={(e) => e.stopPropagation()}
        ondblclick={(e) => e.stopPropagation()}
        onclick={() => step(1)}
        title="Show the next session · double-click the pill to follow the most urgent one again"
        aria-label="{isPinned ? `Session ${index + 1} of ${sessions.length}` : `${sessions.length} open sessions`}{waitingElsewhere
          ? `, ${waitingElsewhere} waiting for you`
          : ''}; show the next one"
      >
        {isPinned ? `${index + 1}/${sessions.length}` : `+${sessions.length - 1}`}{#if waitingElsewhere > 0}<span class="waiting-count">· {waitingElsewhere} waiting</span>{/if}
      </button>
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
    padding: 2px 6px;
    border: 0;
    border-radius: 8px;
    background: var(--border);
    color: var(--text);
    line-height: 1;
    cursor: pointer;
  }
  .more:hover {
    background: #34404f;
  }
  .waiting-count {
    margin-left: 4px;
  }
  .more.alert {
    background: #f2b544;
    color: #10141a;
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
