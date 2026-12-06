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
  /** The global show/hide shortcut, registered in src-tauri/src/app/visibility.rs. */
  const SHORTCUT = navigator.userAgent.includes('Mac') ? '⌥⌘P' : 'Ctrl+Alt+P'
  const WORKING: Status[] = ['thinking', 'running', 'waiting', 'compacting']

  let sessions: Session[] = $state([])
  /** The app is about to quit: play the exit animation. */
  let leaving = $state(false)
  /** First data is in and painted: play the entrance (started earlier, it ran unseen). */
  let entered = $state(false)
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
    unlisten
      .then(() => invoke<Session[]>('sessions'))
      .then((s) => (sessions = s))
      // Two frames: the pill is laid out and the window has painted once.
      // Even if the snapshot failed, so the pill never stays invisible.
      .finally(() => requestAnimationFrame(() => requestAnimationFrame(() => (entered = true))))
    const unlistenClose = listen('closing', () => (leaving = true))
    // Hidden (button, shortcut, fullscreen app) and shown again: same exit
    // and entrance as closing and opening.
    const unlistenHide = listen('hiding', () => (leaving = true))
    const unlistenShow = listen('showing', () => {
      leaving = false
      entered = false
      requestAnimationFrame(() => requestAnimationFrame(() => (entered = true)))
    })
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
      unlistenHide.then((f) => f())
      unlistenShow.then((f) => f())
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
    class:entered
    class:leaving
  >
    <!-- The brand rings alone, before the pill stretches out from them. -->
    <svg class="seed" viewBox="0 0 64 64" aria-hidden="true">
      <circle cx="32" cy="32" r="8.5" fill="currentColor" />
      <circle cx="32" cy="32" r="19" fill="none" stroke="currentColor" stroke-width="5.5" opacity=".6" />
    </svg>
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
  {#if top && !leaving}
    <!-- Under the pill, in the frame's transparent margin: shown on hover
         without moving the pill or resizing the window. -->
    <button
      class="hide"
      onmousedown={(e) => e.stopPropagation()}
      ondblclick={(e) => e.stopPropagation()}
      onclick={() => invoke('hide')}
      title="Hide · {SHORTCUT} shows it again"
      aria-label="Hide the bar; {SHORTCUT} shows it again"
    >
      <svg viewBox="0 0 10 10" aria-hidden="true"><path d="M2 6.5 5 3.5 8 6.5" /></svg>
    </button>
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

  .frame {
    position: relative;
    display: inline-block;
    padding: 4px 12px 16px;
  }

  .pill {
    --border: #283240;
    --text: #e6edf5;
    --muted: #8fa0b3;
    --c: #8494a6; /* the status color */
    /* The entrance's rings and flash: the status color, or the brand cyan
       where the status is a grey that would barely show. */
    --glow: var(--c);
    z-index: 1;
    display: inline-flex;
    align-items: center;
    position: relative;
    isolation: isolate;
    gap: 8px;
    height: 32px;
    padding: 0 14px 0 4px;
    box-sizing: border-box;
    color: var(--text);
    font: 500 12.5px/1 Inter, sans-serif;
    white-space: nowrap;
  }
  /* The surface is its own layer, so the entrance can stretch it from a
     circle while the pill (and so the window) keeps its size. */
  .pill::before {
    content: '';
    position: absolute;
    z-index: -1;
    inset: 0;
    border: 1px solid var(--border);
    border-radius: 16px;
    background: linear-gradient(180deg, #1b222c, #151a21);
    box-shadow:
      inset 0 1px 0 rgba(255, 255, 255, 0.06),
      0 4px 14px rgba(0, 0, 0, 0.35);
    transition: border-color 0.15s;
  }
  .pill:hover::before {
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
  .pill.ready,
  .pill.idle {
    --glow: #38c8f0;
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

  /* Drops out from behind the pill's bottom center on hover. */
  .hide {
    position: absolute;
    z-index: 0;
    left: 50%;
    top: 31px;
    box-sizing: border-box;
    width: 18px;
    height: 18px;
    margin-left: -9px;
    display: grid;
    place-items: center;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 50%;
    background: linear-gradient(180deg, #1b222c, #151a21);
    /* Small enough to end inside the window's bottom edge. */
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.4);
    color: var(--muted);
    cursor: pointer;
    opacity: 0;
    pointer-events: none;
    transform: translateY(-10px) scale(0.6);
    transition:
      opacity 0.15s,
      transform 0.25s cubic-bezier(0.34, 1.56, 0.64, 1),
      color 0.15s,
      border-color 0.15s;
  }
  .frame:hover .hide,
  .hide:focus-visible {
    opacity: 1;
    pointer-events: auto;
    transform: none;
  }
  .hide:hover {
    color: var(--text);
    border-color: #34404f;
  }
  .hide svg {
    width: 10px;
    height: 10px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.9;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  @media (prefers-reduced-motion: reduce) {
    .hide {
      transform: none;
    }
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

  /* Enter and exit, so the bar is noticed when it comes and goes ("island
     + pulse", chosen from pill-animations.html). Reduced motion: a fade. */
  .seed {
    position: absolute;
    left: 50%;
    top: 50%;
    width: 14px;
    height: 14px;
    margin: -7px 0 0 -7px;
    color: var(--glow);
    overflow: visible;
    opacity: 0;
    pointer-events: none;
  }
  .pill {
    opacity: 0;
  }
  .pill.entered {
    animation: fade-in 0.2s ease-out both;
  }
  .pill.leaving {
    animation: fade-out 0.3s ease-in both;
  }

  @media (prefers-reduced-motion: no-preference) {
    /* In, 0.9 s: the rings pop up and beat, the surface stretches out, the
       content appears, then the border flashes cyan and fades. */
    .pill.entered {
      animation: pop 0.9s linear both;
    }
    .pill.entered::before {
      animation:
        stretch 0.9s cubic-bezier(0.3, 0.7, 0.2, 1) both,
        flash 1.4s ease-out 0.75s forwards;
    }
    .pill.entered .seed {
      animation: seed 0.9s linear both;
    }
    .pill.entered > :not(.seed) {
      animation: content-in 0.9s linear both;
    }
    /* Out, 0.6 s: the content fades, the surface draws back to the rings,
       which stay a moment, then shrink away. */
    .pill.leaving {
      animation: gone 0.6s linear both;
    }
    .pill.leaving::before {
      animation: shrink 0.6s cubic-bezier(0.45, 0, 0.55, 1) both;
    }
    .pill.leaving .seed {
      animation: seed-out 0.6s linear both;
    }
    .pill.leaving > :not(.seed) {
      animation: content-out 0.6s linear both;
    }
    .working .ring {
      transform-origin: 32px 32px;
      animation: ring 1.8s ease-out infinite;
    }
  }

  @keyframes pop {
    0% {
      transform: scale(0.4);
      opacity: 0;
    }
    16% {
      transform: scale(1.15);
      opacity: 1;
    }
    26%,
    100% {
      transform: none;
      opacity: 1;
    }
  }
  @keyframes stretch {
    0%,
    42% {
      left: calc(50% - 16px);
      right: calc(50% - 16px);
    }
    80% {
      left: -3px;
      right: -3px;
    }
    100% {
      left: 0;
      right: 0;
    }
  }
  @keyframes seed {
    0%,
    48% {
      opacity: 1;
      transform: none;
    }
    30% {
      transform: scale(1.4);
    }
    64%,
    100% {
      opacity: 0;
      transform: none;
    }
  }
  @keyframes content-in {
    0%,
    60% {
      opacity: 0;
    }
    100% {
      opacity: 1;
    }
  }
  @keyframes flash {
    0%,
    15% {
      border-color: var(--glow);
      box-shadow:
        inset 0 1px 0 rgba(255, 255, 255, 0.06),
        0 0 0 1px color-mix(in srgb, var(--glow) 50%, transparent),
        0 0 9px color-mix(in srgb, var(--glow) 55%, transparent);
    }
  }
  @keyframes content-out {
    0% {
      opacity: 1;
    }
    25%,
    100% {
      opacity: 0;
    }
  }
  @keyframes shrink {
    0% {
      left: 0;
      right: 0;
    }
    60%,
    100% {
      left: calc(50% - 16px);
      right: calc(50% - 16px);
    }
  }
  @keyframes seed-out {
    0%,
    45% {
      opacity: 0;
    }
    60%,
    100% {
      opacity: 1;
    }
  }
  @keyframes gone {
    0%,
    75% {
      transform: none;
      opacity: 1;
    }
    100% {
      transform: scale(0.4);
      opacity: 0;
    }
  }
  @keyframes fade-in {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }
  @keyframes fade-out {
    from {
      opacity: 1;
    }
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
