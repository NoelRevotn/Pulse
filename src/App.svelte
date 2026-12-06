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
    /** No activity for 15 min: shown last and greyed, and it does not keep the bar open. */
    inactive: boolean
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
  // Context meter thresholds (the plan's defaults; configurable in #16).
  const CTX_WARN = 60
  const CTX_HIGH = 85
  const WORKING: Status[] = ['thinking', 'running', 'waiting', 'compacting']

  let sessions: Session[] = $state([])
  /** The app is about to quit: play the exit animation. */
  let leaving = $state(false)
  let now = $state(Date.now())
  let frame: HTMLElement
  /** A session the user picked; null follows the one that most needs them. */
  let pinned: string | null = $state(null)

  /** Some session is active; with none, the bar closes after a grace period. */
  const anyActive = $derived(sessions.some((s) => !s.inactive))
  /** Sessions were shown before: "All sessions ended" rather than "No active sessions". */
  let hadSessions = $state(false)
  $effect(() => {
    if (anyActive) hadSessions = true
  })
  // A picked session that has ended falls back to automatic.
  const top = $derived(
    anyActive ? (sessions.find((s) => s.session_id === pinned) ?? sessions[0]) : undefined,
  )
  const index = $derived(top ? sessions.indexOf(top) : -1)
  const isPinned = $derived(pinned != null && top?.session_id === pinned)
  // Forget a pick once its session has ended, so a later resume is not picked silently.
  $effect(() => {
    if (pinned && !sessions.some((s) => s.session_id === pinned)) pinned = null
  })
  // Shown while the user looks at another session, so nothing urgent is hidden.
  const waitingElsewhere = $derived(
    sessions.filter((s) => s.status === 'waiting' && !s.inactive && s !== top).length,
  )
  const label = $derived(
    top?.inactive
      ? 'Inactive'
      : top?.status === 'running' && top.status_detail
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
    const unlistenClose = listen('closing', () => (leaving = true))
    const tick = setInterval(() => (now = Date.now()), 1000)
    // The window is as big as the pill, so it never covers anything else.
    const fit = new ResizeObserver(() => {
      const r = frame.getBoundingClientRect()
      invoke('fit', { width: Math.ceil(r.width), height: Math.ceil(r.height) })
    })
    fit.observe(frame)
    return () => {
      unlisten.then((f) => f())
      unlistenClose.then((f) => f())
      clearInterval(tick)
      fit.disconnect()
    }
  })
</script>

<!-- Room around the pill for its shadow; the window is sized to this frame,
     which also takes drags, so its edges are not dead space. -->
<!-- svelte-ignore a11y_no_static_element_interactions: drag, wheel and double click are mouse shortcuts; the button below does the same -->
<div
  class="frame"
  bind:this={frame}
  onmousedown={down}
  onmousemove={move}
  onmouseup={() => (press = null)}
  onwheel={wheel}
  ondblclick={() => (pinned = null)}
>
  <div
    class="pill {top && !top.inactive ? top.status : 'idle'}"
    class:working={top && !top.inactive && WORKING.includes(top.status)}
    class:empty={!top}
    class:leaving
  >
    <span class="cap">
      <!-- The brand's pulse rings (assets/logo-small.svg), in the status color. -->
      <svg class="ind" viewBox="0 0 64 64" aria-hidden="true">
        <circle cx="32" cy="32" r="8.5" fill="currentColor" />
        <circle class="ring" cx="32" cy="32" r="19" fill="none" stroke="currentColor" stroke-width="5.5" opacity=".6" />
      </svg>
      <!-- Only the status is announced; the ticking timer would repeat every second. -->
      <span class="lbl" role="status">{top
          ? label
          : sessions.length
            ? 'All sessions inactive'
            : hadSessions
              ? 'All sessions ended'
              : 'No active sessions'}</span>
    </span>
    {#if top}
      {#if !top.inactive && WORKING.includes(top.status) && since}
        <span class="muted mono">{elapsed(now - since)}</span>
      {/if}
      {#if shortModel(top)}
        <span class="div" aria-hidden="true"></span>
        <span class="muted">{shortModel(top)}{top.effort ? ` ${top.effort}` : ''}</span>
      {/if}
      {#if top.ctx_pct != null}
        <span class="div" aria-hidden="true"></span>
        <span
          class="meter"
          class:warn={top.ctx_pct >= CTX_WARN}
          class:high={top.ctx_pct >= CTX_HIGH}
          aria-hidden="true"><i style="width: {Math.max(0, Math.min(100, top.ctx_pct))}%"></i></span
        >
        <span class="muted mono">{Math.round(top.ctx_pct)}% ctx</span>
      {/if}
      {#if five != null}
        <span class="div" aria-hidden="true"></span>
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
          {isPinned ? `${index + 1}/${sessions.length}` : `+${sessions.length - 1}`}{#if waitingElsewhere > 0}<span
              class="waiting-count">· {waitingElsewhere} waiting</span
            >{/if}
        </button>
      {/if}
    {/if}
  </div>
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

  .frame {
    display: inline-block;
    padding: 4px 12px 16px;
  }

  .pill {
    --border: #283240;
    --text: #e6edf5;
    --muted: #8fa0b3;
    --c: #8494a6; /* the status color */
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 14px 0 4px;
    box-sizing: border-box;
    border: 1px solid var(--border);
    border-radius: 16px;
    background: linear-gradient(180deg, #1b222c, #151a21);
    box-shadow:
      inset 0 1px 0 rgba(255, 255, 255, 0.06),
      0 4px 14px rgba(0, 0, 0, 0.35);
    color: var(--text);
    font: 500 12.5px/1 Inter, sans-serif;
    white-space: nowrap;
    transition: border-color 0.15s;
  }
  .pill:hover {
    border-color: #34404f;
  }
  .thinking,
  .compacting {
    --c: #38c8f0;
  }
  .running {
    --c: #a08cff;
  }
  .waiting {
    --c: #f2b544;
  }
  .done {
    --c: #5ccb8a;
  }

  /* The status capsule: tinted with the status color. */
  .cap {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 24px;
    padding: 0 10px 0 7px;
    border-radius: 12px;
    background: color-mix(in srgb, var(--c) 14%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--c) 22%, transparent);
  }
  .ind {
    width: 12px;
    height: 12px;
    color: var(--c);
    overflow: visible;
    flex: none;
  }
  .lbl {
    color: var(--c);
    font-weight: 600;
    font-size: 13px;
  }
  .ready .lbl,
  .idle .lbl {
    color: var(--text);
  }

  .mono {
    font-family: 'JetBrains Mono', monospace;
    font-size: 11.5px;
    font-variant-numeric: tabular-nums;
  }
  .muted {
    color: var(--muted);
  }
  .div {
    width: 1px;
    height: 12px;
    background: var(--border);
  }

  /* Context meter; the % is always written next to it. */
  .meter {
    width: 24px;
    height: 3px;
    border-radius: 2px;
    background: var(--border);
    overflow: hidden;
  }
  .meter i {
    display: block;
    height: 100%;
    background: #38c8f0;
  }
  .meter.warn i {
    background: #f2b544;
  }
  .meter.high i {
    background: #ff6b6b;
  }

  .more {
    padding: 3px 6px;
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

  /* Only the capsule is shown: the right padding meant for the metrics would off-center it. */
  .pill.empty {
    padding-right: 4px;
  }

  /* Enter and exit, so the bar is noticed when it comes and goes. Reduced
     motion keeps a plain fade. */
  .pill {
    transform-origin: 50% 0;
    animation: fade-in 0.2s ease-out both;
  }
  .pill.leaving {
    animation: fade-out 0.2s ease-in forwards;
  }

  @media (prefers-reduced-motion: no-preference) {
    .pill {
      animation: pop-in 0.42s cubic-bezier(0.34, 1.56, 0.64, 1) both;
    }
    .pill.leaving {
      animation: pop-out 0.22s cubic-bezier(0.4, 0, 1, 1) forwards;
    }
    .working .ring {
      transform-origin: 32px 32px;
      animation: ring 1.8s ease-out infinite;
    }
  }

  @keyframes pop-in {
    from {
      opacity: 0;
      transform: translateY(-14px) scale(0.9);
    }
  }
  @keyframes pop-out {
    to {
      opacity: 0;
      transform: translateY(-10px) scale(0.92);
    }
  }
  @keyframes fade-in {
    from {
      opacity: 0;
    }
  }
  @keyframes fade-out {
    to {
      opacity: 0;
    }
  }

  @keyframes ring {
    0% {
      transform: scale(0.7);
      opacity: 0.9;
    }
    100% {
      transform: scale(1.35);
      opacity: 0;
    }
  }
</style>
