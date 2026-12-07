<script lang="ts">
  import { invoke } from '@tauri-apps/api/core'
  import { listen } from '@tauri-apps/api/event'
  import { getCurrentWindow } from '@tauri-apps/api/window'
  import { onMount } from 'svelte'
  import { ZOOM, followSettings, loaded, settings, shortcutLabel } from './lib/settings.svelte'
  import { chime, type AlertKind } from './lib/sound'
  import {
    LABELS,
    WORKING,
    count,
    currentLimit,
    elapsed,
    resetText,
    shortModel,
    statusLabel,
    INTERRUPTED,
    usd,
    type Limit,
    type Session,
    type Status,
  } from './lib/session'
  // Wheel steps at most this often: a trackpad sends dozens of events per gesture.
  const WHEEL_EVERY_MS = 200

  /** The global show/hide shortcut, registered in src-tauri/src/app/visibility.rs. */
  const SHORTCUT = $derived(shortcutLabel(settings.shortcut))
  // The hover card's layout and unfold come from settings (chosen in
  // hover-card-c2.html and hover-card-deploy.html).
  /** Hover this long before the card opens, so passing over the pill does not open it. */
  const OPEN_AFTER_MS = 350
  const CLOSE_AFTER_MS = 300
  /** The fold back, then the window shrinks to the pill. */
  const FOLD_MS = 320
  const CARD_MIN_WIDTH = 400
  // The window is a canvas with room for the card above and below the pill,
  // cut to what shows (`canvas` in src-tauri/src/app/mod.rs). Enough for any
  // pill and card it usually holds, so it never needs to grow (logical px at
  // normal text size).
  const CANVAS_MIN_WIDTH = 780
  const CARD_ROOM = 400
  // Alerts (chosen in alerts-options.html and alert-sounds.html): the pill
  // beats and says why; which ones and their sound come from settings.
  const ALERT_MS = 2800

  let sessions: Session[] = $state([])

  type Alert = { id: number; kind: AlertKind; label: string; msg: string }
  let alert: Alert | null = $state(null)
  let alertTimer: ReturnType<typeof setTimeout> | undefined
  /** The alert folding away, then the figures unfolding back (CSS). */
  let ending = $state(false)
  let returning = $state(false)
  /** Ends the alert: at once (`fold` false) or with its exit animation. */
  function endAlert(fold: boolean) {
    clearTimeout(alertTimer)
    ending = returning = false
    // With reduced motion there is nothing to wait for: it goes at once.
    if (!fold || matchMedia('(prefers-reduced-motion: reduce)').matches) return void (alert = null)
    ending = true
    alertTimer = setTimeout(() => {
      alert = null
      ending = false
      returning = true
      alertTimer = setTimeout(() => (returning = false), 500)
    }, 300)
  }
  /** What each session looked like at the last update, to see what changed. */
  const seen = new Map<string, { status: Status }>()
  const RANK: Record<AlertKind, number> = { waiting: 0, over: 1, done: 2 }
  /** Threshold alerts, armed while below the red line; re-armed only 5 points
   *  under it, so a value wobbling around the line alerts once. Limits are
   *  account-wide. */
  const armed = new Map<string, boolean>()
  // A new red line: start over, so moving it below a value is not a crossing.
  $effect(() => {
    void [settings.ctx_high, settings.limit_high]
    armed.clear()
  })

  /** A session the user just cut short: its pill glows red a moment (no message or sound). */
  const CUT_MS = 3000
  let cutId: string | null = $state(null)
  /** Its glow: off first, so it fades before the pill goes back to the top session. */
  let cutGlow = $state(false)
  let cutTimer: ReturnType<typeof setTimeout> | undefined

  /** Takes a new session list and raises the most important alert in it. */
  function update(list: Session[]) {
    let next: Omit<Alert, 'id'> | null = null
    const raise = (a: Omit<Alert, 'id'>) => {
      // Turned off in settings: still tracked, never shown.
      if (!settings.alerts[a.kind]) return
      if (!next || RANK[a.kind] < RANK[next.kind]) next = a
    }
    const check = (key: string, name: string, pct: number | null | undefined, msg: string, at: number) => {
      if (pct == null) return
      // First seen already high: no alert (it did not just cross).
      if (!armed.has(key)) armed.set(key, pct < at)
      else if (armed.get(key) && pct >= at) {
        armed.set(key, false)
        raise({ kind: 'over', label: `${name} ${Math.round(pct)}%`, msg })
      } else if (pct < at - 5) armed.set(key, true)
    }
    for (const s of list) {
      const before = seen.get(s.session_id)
      seen.set(s.session_id, { status: s.status })
      if (s.inactive) continue
      const where = s.project ?? s.cwd?.split(/[\\/]/).filter(Boolean).pop()
      // A wait seen at launch counts: it is often what started the bar.
      if (s.status === 'waiting' && before?.status !== 'waiting')
        raise({ kind: 'waiting', label: LABELS.waiting, msg: where ? `in ${where}` : 'Claude needs you' })
      if (!before) continue
      check(`ctx:${s.session_id}`, 'Context', s.ctx_pct, 'compacts soon', settings.ctx_high)
      // Cut short by the user: they know, no "finished"; a red glow says it took.
      if (s.status === 'done' && WORKING.includes(before.status) && s.status_detail === INTERRUPTED) {
        clearTimeout(cutTimer)
        cutId = s.session_id
        cutGlow = true
        cutTimer = setTimeout(() => {
          cutGlow = false
          // After the glow's fade (::before's 0.3 s); the figures unfold back, as after an alert.
          cutTimer = setTimeout(() => {
            cutId = null
            returning = !matchMedia('(prefers-reduced-motion: reduce)').matches
            cutTimer = setTimeout(() => (returning = false), 500)
          }, 300)
        }, CUT_MS)
      }
      if (s.status === 'done' && WORKING.includes(before.status) && s.status_detail !== INTERRUPTED)
        raise({
          kind: 'done',
          label: LABELS.done,
          msg: [list.length > 1 && where, s.turn_started_at && `finished in ${elapsed(s.updated_at - s.turn_started_at)}`]
            .filter(Boolean)
            .join(' · '),
        })
    }
    // Limits are the account's, but each session reports them when it last
    // ran: the highest current value is the latest, so stale ones never re-arm.
    const highest = (pick: (s: Session) => Limit | null | undefined) => {
      const pcts = list.flatMap((s) => (s.inactive ? [] : (current(pick(s))?.pct ?? [])))
      return pcts.length ? Math.max(...pcts) : null
    }
    check('5h', '5h limit', highest((s) => s.limits?.five_h), 'is almost used', settings.limit_high)
    check('7d', '7d limit', highest((s) => s.limits?.seven_d), 'is almost used', settings.limit_high)
    // The last session just went: "All sessions ended".
    if (hadSessions && sessions.length && !list.length && !leaving && settings.presence_sound)
      chime(settings.sound, 'ended')
    for (const id of seen.keys())
      if (!list.some((s) => s.session_id === id)) {
        seen.delete(id)
        armed.delete(`ctx:${id}`)
      }
    sessions = list
    if (next) {
      endAlert(false)
      alert = { ...(next as Omit<Alert, 'id'>), id: (alert?.id ?? 0) + 1 }
      alertTimer = setTimeout(() => endAlert(true), ALERT_MS)
      if (!leaving) chime(settings.sound, alert.kind)
    }
  }

  /** The app is about to quit: play the exit animation. */
  let leaving = $state(false)
  /** First data is in and painted: play the entrance (started earlier, it ran unseen). */
  let entered = $state(false)
  /** The entrance (0.9 s, kept 1 s so the class outlasts it): figures made later (after an alert, a timer) must not replay it. */
  let arriving = $state(false)
  $effect(() => {
    arriving = entered
    if (!entered) return
    const t = setTimeout(() => (arriving = false), 1000)
    return () => clearTimeout(t)
  })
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
  // One just cut short shows a moment, wherever it sorts (a Done one may sort
  // behind another): its red glow is the answer to the Esc.
  const top = $derived(
    anyActive
      ? (sessions.find((s) => s.session_id === pinned) ??
          sessions.find((s) => s.session_id === cutId && !s.inactive) ??
          sessions[0])
      : undefined,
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
  const label = $derived(top && statusLabel(top))
  const since = $derived(top && (top.turn_started_at ?? top.updated_at))
  const current = (l: Limit | null | undefined) => currentLimit(l, now)
  const resets = (l: Limit) => resetText(l, now)
  const five = $derived(current(top?.limits?.five_h)?.pct)

  // Card: `open` puts it on screen (the window grows to it); `unfolded` then
  // runs the unfold, so the window is already big enough when it starts.
  let open = $state(false)
  let unfolded = $state(false)
  let hoverTimer: ReturnType<typeof setTimeout> | undefined
  /** The card opens upward: the pill is in the lower half of its screen. */
  let cardUp = $state(false)
  /** How far the window's center is from the pill's: an open card by a screen
   *  edge is shifted to stay on it, and the pill is moved back by this. */
  let shift = $state(0)
  /** From the canvas's top to the pill's frame: the room for an upward card. */
  let room = $state(0)
  /** The OS is moving the window: no hide button under the pill. */
  let dragging = $state(false)
  let pillWidth = $state(0)
  let bodyHeight = $state(0)
  const cardWidth = $derived(Math.max(CARD_MIN_WIDTH, pillWidth))
  const cardHeight = $derived(32 + bodyHeight)
  let hovering = false
  /** Between the fold's start and the card's close. */
  let folding = false
  function hoverIn() {
    hovering = true
    // Already folding: let it close; resting on the pill opens it again.
    if (folding) return
    clearTimeout(hoverTimer)
    // Back within the grace period (a slip): it stays open.
    if (open) return
    armOpen()
  }
  function armOpen() {
    hoverTimer = setTimeout(() => {
      // Never mid-drag: the window would resize while the OS moves it.
      if (!top || top.inactive || leaving || press) return
      invoke<boolean>('card_up')
        .catch(() => false)
        .then((u) => {
          if (!hovering || open) return // left while asking
          cardUp = u
          open = true
          unfold()
        })
    }, OPEN_AFTER_MS)
  }
  function hoverOut() {
    hovering = false
    if (folding) return
    clearTimeout(hoverTimer)
    if (!open) return
    hoverTimer = setTimeout(() => {
      unfolded = false
      folding = true
      hoverTimer = setTimeout(() => {
        open = false
        folding = false
        // Still on the pill itself (the card the pointer was on is gone now).
        hovering = !!frame.querySelector('.pill:hover')
        if (hovering) armOpen()
      }, FOLD_MS)
    }, CLOSE_AFTER_MS)
  }
  // Nothing to show any more, or the bar is going away: no card.
  $effect(() => {
    if (leaving || !top || top.inactive) {
      hovering = false
      clearTimeout(hoverTimer)
      if (!open) return
      unfolded = false
      folding = true
      hoverTimer = setTimeout(() => {
        open = false
        folding = false
      }, FOLD_MS)
    }
  })

  /** Shows the next (+1) or previous (-1) session and keeps it. */
  function step(by: number) {
    if (sessions.length < 2) return
    const n = sessions.length
    pinned = sessions[(index + by + n) % n].session_id
    // From an inactive session the card was dropped: still on the pill, arm it again.
    if (!open && frame.querySelector('.pill:hover')) hoverIn()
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
    dragging = false
    press = e.button === 0 ? { x: e.screenX, y: e.screenY } : null
    if (press && !open) clearTimeout(hoverTimer)
    // The snap placeholder's window, ready before a drag nears a snap point.
    if (press) invoke('snap_ghost', { on: true })
  }
  function up(e: MouseEvent) {
    // A click, not a drag: the pointer is still over the pill, so the card still opens.
    if (press && !open && (e.target as Element).closest('.pill')) hoverIn()
    // A click, not a drag: no placeholder needed (a drop closes it itself).
    if (press && !dragging) invoke('snap_ghost', { on: false })
    press = null
  }
  function move(e: MouseEvent) {
    // Back with no button held: any drag is over (also when Rust saw none).
    if (e.buttons === 0) dragging = false
    // Released outside the pill: no button held any more, so no drag.
    if (e.buttons !== 1) press = null
    if (press && Math.hypot(e.screenX - press.x, e.screenY - press.y) > 3) {
      press = null
      dragging = true
      getCurrentWindow().startDragging()
    }
  }

  /** Tells the window the room the card needs and the part that shows: the
   *  pill and its frame, and the open card with room for its shadow. */
  function refit() {
    // Before mount (the effect's first run): the frame comes with onMount's call.
    if (!frame) return Promise.resolve()
    const z = ZOOM[settings.text_size]
    const ch = Math.max(CARD_ROOM * z, cardHeight)
    const f = frame.getBoundingClientRect()
    let [l, t, r, b] = [f.left, f.top, f.right, f.bottom]
    const card = open && frame.querySelector('.card')?.getBoundingClientRect()
    if (card) [l, t, r, b] = [Math.min(l, card.left - 22), Math.min(t, card.top - 16), Math.max(r, card.right + 22), Math.max(b, card.bottom + 16)]
    return invoke<[number, number]>('canvas', {
      // The pill at the center, the card shifted off it by up to half their difference.
      width: Math.max(CANVAS_MIN_WIDTH * z, 2 * cardWidth - pillWidth + 44, pillWidth + 44),
      // An upward card's frame (16 + ch + 34) ends where the pill's (82) does;
      // a downward one starts with it and keeps 16 below for its shadow.
      above: ch - 32,
      below: ch + 32,
      pill: pillWidth,
      card: cardWidth + 44,
      open,
      region: [Math.floor(l), Math.floor(t), Math.ceil(r), Math.ceil(b)],
    }).then(([s, rm]) => {
      shift = s
      room = rm
    })
  }
  /** After `open`: once the card is laid out and the window shows it, it unfolds. */
  function unfold() {
    requestAnimationFrame(() =>
      refit()
        .catch(() => {})
        .finally(() => requestAnimationFrame(() => (unfolded = open))),
    )
  }
  // Anything that moves or resizes what shows; laid out first ($effect runs after).
  $effect(() => {
    void [open, cardUp, cardWidth, cardHeight, pillWidth, shift, room, settings.text_size]
    refit().catch(() => {})
  })

  /** After a drop in the other half: the side an open card turns to, once
   *  it has folded and the pill is in place. */
  let turning: boolean | null = null
  let landed = false
  function turnOver() {
    if (!landed || turning == null || folding) return
    turning = null
    // The window moved under a still mouse: ask where the pointer really is.
    invoke<boolean>('pointer_on')
      .then((on) => {
        hovering = on
        if (!on || open || leaving || !top || top.inactive) return
        open = true
        unfold()
      })
      .catch(() => {})
  }

  onMount(() => {
    const unfollow = followSettings()
    // Listen first: a snapshot fetched before that could overwrite a newer event.
    const unlisten = listen<Session[]>('sessions', (e) => update(e.payload))
    unlisten
      .then(() => invoke<Session[]>('sessions'))
      .then(update)
      // Two frames: the pill is laid out and the window has painted once.
      // Even if the snapshot failed, so the pill never stays invisible.
      // And laid out in its canvas, so the entrance never meets a resize.
      .finally(() => refit().catch(() => {}))
      .finally(() =>
        requestAnimationFrame(() =>
          requestAnimationFrame(() => {
            entered = true
            // Only at launch, not when shown again; a launch alert has its own sound.
            // After the user's settings, so Off is never overridden by the defaults.
            loaded.then(() => {
              if (settings.presence_sound && !alert && !leaving) chime(settings.sound, 'open')
            })
          }),
        ),
      )
    const unlistenClose = listen('closing', () => {
      leaving = true
      endAlert(false)
    })
    // Hidden (button, shortcut, fullscreen app) and shown again: same exit
    // and entrance as closing and opening.
    const unlistenHide = listen('hiding', () => {
      leaving = true
      endAlert(false)
    })
    const unlistenShow = listen('showing', () => {
      leaving = false
      entered = false
      requestAnimationFrame(() => requestAnimationFrame(() => (entered = true)))
    })
    const tick = setInterval(() => (now = Date.now()), 1000)
    // The frame's own size (an alert, the text size): the part that shows changes.
    const fit = new ResizeObserver(() => refit().catch(() => {}))
    fit.observe(frame)
    // The drag ended (Rust sees the button released): the hide button may show
    // again, and an open card dropped by an edge lines up again.
    // Dropped where an open card no longer fits its way: it folds at once,
    // and opens toward the side with room once the pill is in place.
    const unlistenLand = listen<boolean>('landing', ({ payload: up }) => {
      landed = false
      if (!open || folding || up === cardUp) return
      turning = up
      unfolded = false
      folding = true
      clearTimeout(hoverTimer)
      hoverTimer = setTimeout(() => {
        open = false
        folding = false
        cardUp = up
        turnOver()
      }, FOLD_MS)
    })
    const unlistenDrop = listen('dropped', () => {
      dragging = false
      landed = true
      refit().catch(() => {})
      turnOver()
    })
    return () => {
      unlisten.then((f) => f())
      unlistenClose.then((f) => f())
      unlistenHide.then((f) => f())
      unlistenShow.then((f) => f())
      unlistenDrop.then((f) => f())
      unlistenLand.then((f) => f())
      clearInterval(tick)
      unfollow()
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
  onmouseup={up}
  onwheel={wheel}
  ondblclick={() => (pinned = null)}
  class:open
  class:up={cardUp}
  class:dragging
  style:--shift="{shift}px"
  style:--room="{room}px"
  style:--z={ZOOM[settings.text_size]}
>
  <div
    class="pill {alert ? alert.kind : top && !top.inactive ? top.status : 'idle'}"
    class:working={top && !top.inactive && WORKING.includes(top.status)}
    class:empty={!top}
    class:entered
    class:arriving
    class:leaving
    class:open
    class:alerting={alert != null && !ending}
    class:interrupted={!alert && top != null && top.session_id === cutId}
    class:glowing={cutGlow}
    class:ending
    class:returning
    bind:offsetWidth={pillWidth}
    onmouseenter={hoverIn}
    onmouseleave={hoverOut}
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
      <span class="lbl" role="status">{alert
          ? alert.label
          : top
          ? label
          : sessions.length
            ? 'All sessions inactive'
            : hadSessions
              ? 'All sessions ended'
              : 'No active sessions'}</span>
    </span>
    {#if alert}
      {#key alert.id}<span class="msg" role="status">{alert.msg}</span>{/key}
    {/if}
    {#if top}
      {#if !alert}
      <span class="stats">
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
          class:warn={top.ctx_pct >= settings.ctx_warn}
          class:high={top.ctx_pct >= settings.ctx_high}
          aria-hidden="true"><i style="width: {Math.max(0, Math.min(100, top.ctx_pct))}%"></i></span
        >
        <span class="muted mono">{Math.round(top.ctx_pct)}% ctx</span>
      {/if}
      {#if settings.cost === 'limit_pct' && five != null}
        <span class="div" aria-hidden="true"></span>
        <span class="muted mono">5h {Math.round(five)}%</span>
      {:else if settings.cost !== 'hidden' && usd(top)}
        <!-- Limits % with no limits (an API key) falls back to dollars. -->
        <span class="div" aria-hidden="true"></span>
        <span class="muted mono">{usd(top)}{top.limits ? ' API' : ''}</span>
      {/if}
      </span>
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
  {#if open && top}
    {@render card(top)}
  {/if}
  {#if !leaving && !open}
    <!-- Under the pill, in the frame's transparent margin: shown on hover
         without moving the pill or resizing the window. With no active
         session it closes Pulse now instead of after the countdown. -->
    <button
      class="hide"
      onmousedown={(e) => e.stopPropagation()}
      ondblclick={(e) => e.stopPropagation()}
      onclick={() => invoke(top ? 'hide' : 'quit')}
      title={top ? `Hide · ${SHORTCUT} shows it again` : 'Close Pulse · the next session opens it again'}
      aria-label={top ? `Hide the bar; ${SHORTCUT} shows it again` : 'Close Pulse; the next session opens it again'}
    >
      <svg viewBox="0 0 10 10" aria-hidden="true"><path d="M2 6.5 5 3.5 8 6.5" /></svg>
    </button>
  {/if}
</div>

{#snippet bar(pct: number, limit = false)}
  {@const [warn, high] = limit ? [settings.limit_warn, settings.limit_high] : [settings.ctx_warn, settings.ctx_high]}
  <span class="bar" class:warn={pct >= warn} class:high={pct >= high} aria-hidden="true"
    ><i style="width: {Math.max(0, Math.min(100, pct))}%"></i></span
  >
{/snippet}

{#snippet context(s: Session)}
  {@const t = s.tokens}
  {#if s.ctx_pct != null}
    <div class="line">
      {@render bar(s.ctx_pct)}<span class="val mono">{Math.round(s.ctx_pct)}%</span>
      <span class="sub mono dim">{t ? `${count(t.in + t.cache_read + t.cache_write)} tokens` : ''}</span>
    </div>
  {:else}
    <span class="dim">Not known yet</span>
  {/if}
{/snippet}

{#snippet limits(s: Session)}
  {#each [['5h', current(s.limits?.five_h)], ['7d', current(s.limits?.seven_d)]] as const as [name, l] (name)}
    {#if l}
      <div class="line">
        <span class="lab k">{name}</span>{@render bar(l.pct, true)}<span class="val mono">{Math.round(l.pct)}%</span>
        <span class="sub dim">{resets(l) ?? ''}</span>
      </div>
    {/if}
  {/each}
{/snippet}

<!-- C2's bars: the detail sits next to the name. -->
{#snippet bars(s: Session)}
  {@const t = s.tokens}
  {#each [['Context', s.ctx_pct, t ? `${count(t.in + t.cache_read + t.cache_write)} tokens` : null], ['5-hour limit', current(s.limits?.five_h)?.pct, s.limits?.five_h && resets(s.limits.five_h)], ['7-day limit', current(s.limits?.seven_d)?.pct, s.limits?.seven_d && resets(s.limits.seven_d)]] as const as [name, pct, detail] (name)}
    {#if pct != null}
      <div class="c2b">
        <div class="top">
          <span class="k">{name}{#if detail}<span class="dim"> · {detail}</span>{/if}</span>
          <span class="mono">{Math.round(pct)}%</span>
        </div>
        {@render bar(pct, name !== 'Context')}
      </div>
    {/if}
  {/each}
{/snippet}

{#snippet tiles(s: Session)}
  {@const t = s.tokens}
  <div class="tiles">
    <div class="tile">
      <span class="K">MODEL</span><span class="v">{shortModel(s) ?? '—'}</span>
      <span class="s">{s.effort ? `${s.effort} effort` : ''}</span>
    </div>
    <div class="tile" title="The latest reply">
      <span class="K">LAST REPLY</span><span class="v mono">{t ? `${count(t.in)} in` : '—'}</span>
      <span class="s mono">{t ? `${count(t.out)} out` : ''}</span>
    </div>
    <div class="tile">
      <span class="K">CACHE</span><span class="v mono">{t ? count(t.cache_read) : '—'}</span>
      <span class="s mono">{t ? `${count(t.cache_write)} written` : ''}</span>
    </div>
    <div class="tile" title={s.limits ? 'What this usage would cost on the API' : 'Session cost'}>
      <span class="K">TIME</span><span class="v mono">{elapsed(now - s.started_at)}</span>
      <span class="s mono">{usd(s) ? `${usd(s)}${s.limits ? ' API' : ''}` : ''}</span>
    </div>
  </div>
{/snippet}

{#snippet card(s: Session)}
  {@const hasLimits = !!(current(s.limits?.five_h) || current(s.limits?.seven_d))}
  <!-- svelte-ignore a11y_no_static_element_interactions: only keeps the pill's mouse shortcuts off the card -->
  <div
    class="card {settings.card_unfold}"
    class:unfolded
    ondblclick={(e) => e.stopPropagation()}
    onwheel={(e) => e.stopPropagation()}
    onmouseenter={hoverIn}
    onmouseleave={hoverOut}
    style:--pw="{pillWidth}px"
    style:--cw="{cardWidth}px"
    style:--ch="{cardHeight}px"
  >
    <div class="surf"></div>
    <div class="body" bind:offsetHeight={bodyHeight}>
      {#if settings.card_layout === 'bars'}
        <div class="blk" style:--i="0">{@render bars(s)}</div>
        <div class="blk" style:--i="1">{@render tiles(s)}</div>
      {:else}
        {#if settings.card_layout === 'tiles_first'}
          <div class="blk" style:--i="0">{@render tiles(s)}</div>
        {/if}
        <div class="sec" style:--i="1"><span class="K">CONTEXT</span>{@render context(s)}</div>
        {#if hasLimits}
          <div class="sec" style:--i="2"><span class="K">USAGE LIMITS</span>{@render limits(s)}</div>
        {/if}
        {#if settings.card_layout === 'sections'}
          <div class="sec" style:--i="3"><span class="K">THIS SESSION</span>{@render tiles(s)}</div>
        {/if}
      {/if}
      <div class="foot" style:--i="4">
        <span class="loc mono" title={s.cwd ?? undefined}>
          <span class="muted">{s.project ?? s.cwd?.split(/[\\/]/).filter(Boolean).pop() ?? ''}</span>
          {#if s.branch}<span class="branch muted">{s.branch}</span>{/if}
        </span>
        <span class="sp"></span>
        <button
          class="btn icon"
          onmousedown={(e) => e.stopPropagation()}
          ondblclick={(e) => e.stopPropagation()}
          onclick={() => invoke('hide')}
          title="Hide · {SHORTCUT} shows it again"
          aria-label="Hide the bar; {SHORTCUT} shows it again"
        >
          <svg viewBox="0 0 10 10" aria-hidden="true"><path d="M2 6.5 5 3.5 8 6.5" /></svg>
        </button>
        <button
          class="btn icon gear"
          onmousedown={(e) => e.stopPropagation()}
          ondblclick={(e) => e.stopPropagation()}
          onclick={() => invoke('open_details', { sessionId: s.session_id, settings: true })}
          title="Settings"
          aria-label="Settings"
        >
          <svg viewBox="0 0 16 16" aria-hidden="true"
            ><circle cx="8" cy="8" r="2.2" /><path
              d="M8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M3.4 12.6l1.4-1.4M11.2 4.8l1.4-1.4"
            /></svg
          >
        </button>
        <button
          class="btn"
          onmousedown={(e) => e.stopPropagation()}
          onclick={() => invoke('open_details', { sessionId: s.session_id })}
          title="All sessions, tools and tokens">Details</button
        >
      </div>
    </div>
  </div>
{/snippet}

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
    /* Shared by the pill, the card and the hide button, which sits outside both.
       Held where the pill is in the canvas: `--room` from its top, centered. */
    position: absolute;
    top: var(--room);
    left: 50%;
    translate: -50% 0;
    display: inline-block;
    /* Room below for the hide button, 14 px clear of the pill; above and to
       the sides, for the alert's glow and beat (FRAME_* in app/mod.rs). */
    padding: 16px 22px 34px;
    /* Centers the pill over a wider card. */
    text-align: center;
  }
  /* Card upward: it ends where the pill does and grows above it. */
  .up .card {
    top: auto;
    bottom: 34px;
  }
  .up .card .surf {
    top: auto;
    bottom: 0;
  }
  .up .card .body {
    top: 0;
  }

  .pill {
    --c: var(--grey); /* the status color */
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
    font: 500 calc(12.5px * var(--z, 1))/1 var(--font-ui);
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
    background: var(--glass);
    box-shadow:
      inset 0 1px 0 var(--edge-color),
      0 4px 14px var(--shade);
    /* Also when an alert ends, so its glow fades rather than snaps off. */
    transition:
      border-color 0.3s,
      box-shadow 0.3s;
  }
  .pill:hover::before {
    border-color: var(--strong);
    transition: border-color 0.15s;
  }
  .thinking,
  .compacting {
    --c: var(--accent);
  }
  .running {
    --c: var(--violet);
  }
  .waiting {
    --c: var(--amber);
  }
  .done {
    --c: var(--green);
  }
  .over,
  .pill.interrupted {
    --c: var(--red);
  }

  /* Alert: the border lights in its color, the message unfolds, and (with
     motion) the pill beats twice. */
  .pill.alerting::before,
  .pill.interrupted.glowing::before {
    border-color: var(--c);
    box-shadow:
      inset 0 1px 0 var(--edge-color),
      0 0 0 1px color-mix(in srgb, var(--c) 45%, transparent),
      0 0 10px color-mix(in srgb, var(--c) 50%, transparent);
  }
  .msg {
    display: inline-block;
    overflow: hidden;
    color: var(--text);
    animation:
      say 0.5s cubic-bezier(0.3, 0.8, 0.3, 1) both,
      fade-in 0.2s linear both;
  }
  @keyframes say {
    from {
      max-width: 0;
    }
    to {
      max-width: 320px;
    }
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
    font-size: calc(13px * var(--z, 1));
  }
  .pill.ready,
  .pill.idle {
    --glow: var(--accent);
  }
  .ready .lbl,
  .idle .lbl {
    color: var(--text);
  }

  .mono {
    font-family: var(--font-mono);
    font-size: calc(11.5px * var(--z, 1));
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
    background: var(--accent);
  }
  .meter.warn i {
    background: var(--fill-amber);
  }
  .meter.high i {
    background: var(--fill-red);
  }
  /* The figures: laid out as the pill's own items, but one box to unfold
     while coming back after an alert. */
  .stats {
    display: contents;
  }
  .pill.returning .stats {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    overflow: hidden;
  }

  /* Hover card: the pill stays as its header; a surface grows from the
     pill's own to the card, and the content shows on it. */
  .pill.open::before {
    opacity: 0;
  }
  .card {
    position: absolute;
    z-index: 0;
    top: 16px;
    left: 50%;
    width: var(--cw);
    height: var(--ch);
    /* On the pill, or by an edge shifted off it to stay on the screen. */
    translate: calc(-50% + var(--shift)) 0;
    color: var(--text);
    font: 500 calc(12.5px * var(--z, 1))/1.3 var(--font-ui);
    text-align: left;
  }
  .card .surf {
    position: absolute;
    top: 0;
    /* From the pill, which is off center when the card is shifted by an edge. */
    left: calc(50% - var(--shift, 0px));
    width: var(--pw);
    height: 32px;
    transform: translateX(-50%);
    box-sizing: border-box;
    border: 1px solid var(--border);
    border-radius: 16px;
    background: var(--glass);
    box-shadow:
      inset 0 1px 0 var(--edge-color),
      0 4px 14px var(--shade);
  }
  .card.unfolded .surf {
    left: 50%;
    width: var(--cw);
    height: var(--ch);
  }
  .card .body {
    position: absolute;
    top: 32px;
    left: 0;
    right: 0;
    padding: 4px 14px 10px;
    box-sizing: border-box;
    opacity: 0;
  }
  .card.unfolded .body {
    opacity: 1;
  }
  /* Morph: the surface grows; the content comes in as it settles. */
  .morph .surf {
    transition:
      left 0.3s cubic-bezier(0.4, 0, 0.6, 1),
      width 0.3s cubic-bezier(0.4, 0, 0.6, 1),
      height 0.3s cubic-bezier(0.4, 0, 0.6, 1);
  }
  .morph.unfolded .surf {
    transition:
      left 0.42s cubic-bezier(0.2, 0.9, 0.25, 1),
      width 0.42s cubic-bezier(0.2, 0.9, 0.25, 1),
      height 0.42s cubic-bezier(0.2, 0.9, 0.25, 1);
  }
  .morph .body {
    transition: opacity 0.12s;
  }
  .morph.unfolded .body {
    transition: opacity 0.19s 0.23s;
  }
  /* Cascade: the surface opens quickly, then each block drops in. */
  .cascade .surf {
    transition:
      left 0.2s cubic-bezier(0.4, 0, 0.6, 1) 0.08s,
      width 0.2s cubic-bezier(0.4, 0, 0.6, 1) 0.08s,
      height 0.2s cubic-bezier(0.4, 0, 0.6, 1) 0.08s;
  }
  .cascade.unfolded .surf {
    transition:
      left 0.2s cubic-bezier(0.3, 0.7, 0.4, 1),
      width 0.2s cubic-bezier(0.3, 0.7, 0.4, 1),
      height 0.2s cubic-bezier(0.3, 0.7, 0.4, 1);
  }
  .cascade .body {
    opacity: 1;
  }
  .cascade .body > * {
    opacity: 0;
    transform: translateY(-14px);
    transition:
      opacity 0.1s,
      transform 0.1s;
  }
  .cascade.unfolded .body > * {
    opacity: 1;
    transform: none;
    transition:
      opacity 0.26s calc(0.17s + var(--i) * 70ms),
      transform 0.26s cubic-bezier(0.34, 1.45, 0.5, 1) calc(0.17s + var(--i) * 70ms);
  }
  @media (prefers-reduced-motion: reduce) {
    .card .surf,
    .card .body,
    .card .body > * {
      transition: opacity 0.15s !important;
      transform: translateX(-50%);
    }
    .card .body,
    .card .body > * {
      transform: none;
    }
  }
  .K {
    display: block;
    margin-bottom: 6px;
    color: var(--dim);
    font: 600 calc(10px * var(--z, 1)) var(--font-ui);
    letter-spacing: 0.08em;
  }
  .k {
    color: var(--muted);
    font-size: calc(11px * var(--z, 1));
  }
  .dim {
    color: var(--dim);
  }
  .sec,
  .blk {
    padding: 8px 0;
  }
  .body > * + :is(.sec, .blk) {
    border-top: 1px solid color-mix(in srgb, var(--border) 60%, transparent);
  }
  .bar {
    display: block;
    flex: 1;
    height: 6px;
    border-radius: 3px;
    background: var(--border);
    overflow: hidden;
  }
  .bar i {
    display: block;
    height: 100%;
    border-radius: 3px;
    background: var(--accent);
  }
  .bar.warn i {
    background: var(--fill-amber);
  }
  .bar.high i {
    background: var(--fill-red);
  }
  .line {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .line + .line {
    margin-top: 6px;
  }
  .line .lab {
    width: 18px;
  }
  .line .val {
    width: 34px;
    text-align: right;
  }
  .line .sub {
    width: 124px;
    text-align: right;
    white-space: nowrap;
  }
  .c2b + .c2b {
    margin-top: 9px;
  }
  .c2b .top {
    display: flex;
    justify-content: space-between;
    margin-bottom: 4px;
  }
  .tiles {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 6px;
  }
  .tile {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
    padding: 7px 8px;
    border-radius: 9px;
    background: var(--raised);
  }
  .tile .K {
    margin: 0;
  }
  .tile .v,
  .tile .s {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tile .s {
    min-height: 1.3em;
    color: var(--dim);
    font-size: calc(10.5px * var(--z, 1));
  }
  .foot {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0 -14px;
    padding: 9px 14px 0;
    border-top: 1px solid var(--border);
  }
  .loc {
    display: flex;
    gap: 6px;
    min-width: 0;
  }
  .loc span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .branch::before {
    content: '⎇ ';
    color: var(--dim);
  }
  .sp {
    flex: 1;
  }
  .btn {
    padding: 5px 10px;
    border: 0;
    border-radius: 8px;
    background: var(--border);
    color: var(--text);
    font: 600 calc(12px * var(--z, 1)) var(--font-ui);
    cursor: pointer;
  }
  .btn:disabled {
    color: var(--muted);
    cursor: default;
  }
  .btn.icon {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 50%;
    background: none;
    color: var(--muted);
  }
  .btn.icon:hover {
    color: var(--text);
  }
  .btn.icon svg {
    width: 10px;
    height: 10px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.9;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .btn.icon.gear svg {
    width: 12px;
    height: 12px;
    stroke-width: 1.6;
  }
  .btn.icon.gear circle {
    fill: none;
  }

  /* Drops out from behind the pill's bottom center on hover, into its own
     spot under a gap: hovering it never opens the card (chosen in
     hide-button-options.html, option E). */
  .hide {
    position: absolute;
    z-index: 0;
    left: 50%;
    top: 62px;
    box-sizing: border-box;
    width: 18px;
    height: 18px;
    margin-left: -9px;
    display: grid;
    place-items: center;
    padding: 0;
    /* Lighter than the pill's edge: alone below it, it must stand out on dark apps. */
    border: 1px solid var(--strong);
    border-radius: 50%;
    background: var(--glass);
    /* Small enough to end inside the window's bottom edge. */
    box-shadow:
      inset 0 1px 0 var(--edge-color),
      0 1px 2px var(--shade-strong);
    color: var(--muted);
    cursor: pointer;
    opacity: 0;
    pointer-events: none;
    transform: translateY(-24px) scale(0.6);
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
  .frame.dragging .hide {
    visibility: hidden;
    opacity: 0;
    pointer-events: none;
    transform: translateY(-24px) scale(0.6);
  }
  .hide:hover {
    color: var(--text);
    border-color: var(--stronger);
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
    background: var(--strong);
  }
  .waiting-count {
    margin-left: 4px;
  }
  .more.alert {
    background: var(--fill-amber);
    color: var(--on-amber);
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
    .pill.entered > :not(.seed),
    /* `.stats` has no box (display: contents), so its opacity never reaches the figures. */
    .pill.arriving > .stats > * {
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
    .pill.leaving > :not(.seed),
    .pill.leaving > .stats > * {
      animation: content-out 0.6s linear both;
    }
    /* An alert going, the other way round: its glow fades (::before's
       transition), the message folds, then the figures unfold. */
    .pill.ending .msg {
      animation: unsay 0.3s ease-in both;
    }
    .pill.returning .stats {
      animation:
        say 0.5s cubic-bezier(0.3, 0.8, 0.3, 1) both,
        fade-in 0.2s linear both;
    }
    .pill.entered.alerting:not(.leaving) {
      animation:
        pop 0.9s linear both,
        beat 1.1s cubic-bezier(0.3, 0.7, 0.4, 1) 2;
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
        inset 0 1px 0 var(--edge-color),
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

  @keyframes unsay {
    from {
      max-width: 320px;
      opacity: 1;
    }
    to {
      max-width: 0;
      opacity: 0;
    }
  }
  /* Small enough that a wide pill and its glow stay inside the frame. */
  @keyframes beat {
    14% {
      transform: scale(1.04);
    }
    28% {
      transform: none;
    }
    42% {
      transform: scale(1.02);
    }
    70%,
    100% {
      transform: none;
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
