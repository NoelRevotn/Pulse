<script lang="ts">
  import { invoke } from '@tauri-apps/api/core'
  import { listen } from '@tauri-apps/api/event'
  import { getVersion } from '@tauri-apps/api/app'
  import { onMount } from 'svelte'
  import { fade } from 'svelte/transition'
  import { flip } from 'svelte/animate'
  import Settings from './Settings.svelte'
  import { followSettings, settings } from './lib/settings.svelte'
  import {
    LABELS,
    WORKING,
    count,
    currentLimit,
    elapsed,
    resetText,
    shortModel,
    usd,
    type Session,
  } from './lib/session'

  // Option A of details-options.html: sessions on the left, the picked one on the right.
  let sessions: Session[] = $state([])
  let picked: string | null = $state(new URLSearchParams(location.search).get('session'))
  let now = $state(Date.now())
  let copied = $state(false)
  let error: string | null = $state(null)

  const selected = $derived(sessions.find((s) => s.session_id === picked) ?? sessions[0])

  /** A color per session, from its id: the same session always looks the same. */
  function hue(id: string): string {
    let h = 0
    for (const c of id) h = (h * 31 + c.charCodeAt(0)) % 360
    return `hsl(${h} 70% var(--id-l, 68%))`
  }
  const name = (s: Session) =>
    s.project ?? s.cwd?.split(/[\\/]/).filter(Boolean).pop() ?? s.session_id.slice(0, 8)
  const label = (s: Session) =>
    s.inactive
      ? 'Inactive'
      : s.status === 'running' && s.status_detail
        ? `Running: ${s.status_detail}`
        : LABELS[s.status]
  const time = (ms: number) =>
    new Date(ms).toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit', second: '2-digit' })
  const level = (pct: number) => (pct >= settings.ctx_high ? 'high' : pct >= settings.ctx_warn ? 'warn' : '')

  // The ⚙ turns the left column into the settings sections (option A of
  // settings-options.html); «‹ Sessions» turns it back.
  const SECTIONS = [
    ['bar', 'Bar'],
    ['alerts', 'Alerts'],
    ['general', 'General'],
  ] as const
  type Section = (typeof SECTIONS)[number][0]
  let page: 'sessions' | 'settings' = $state(
    new URLSearchParams(location.search).get('page') === 'settings' ? 'settings' : 'sessions',
  )
  let section: Section = $state('bar')
  const sectionIndex = $derived(SECTIONS.findIndex(([v]) => v === section))
  let version = $state('')
  // No motion asked of the system: the panes swap at once.
  const motion = !matchMedia('(prefers-reduced-motion: reduce)').matches
  // A fade only: a slide pushed the content past the pane and flashed a scrollbar.
  const enter = { duration: motion ? 150 : 0 }

  // The section's groups, in the sidebar to jump to; the one in view is lit.
  let pane: HTMLElement | undefined = $state()
  let groups: string[] = $state([])
  let inView = $state(0)
  const groupEls = () => [...(pane?.querySelectorAll<HTMLElement>('[data-g]') ?? [])]
  $effect(() => {
    void section
    groups = groupEls().map((g) => g.dataset.g!)
    inView = 0
    room()
  })
  // Room after the last group, so every group can scroll up to the top: each
  // one is lit in turn, and a jump puts it at the top.
  function room() {
    const last = groupEls().at(-1)
    if (!pane || !last) return
    pane.style.paddingBottom = `${Math.max(20, pane.clientHeight - last.offsetHeight - 20)}px`
  }
  // The group whose title has reached the top.
  function spy() {
    if (!pane) return
    const top = pane.getBoundingClientRect().top
    inView = Math.max(0, groupEls().findLastIndex((g) => g.getBoundingClientRect().top - top <= 24))
  }
  const jump = (i: number) => groupEls()[i]?.scrollIntoView({ block: 'start', behavior: motion ? 'smooth' : 'auto' })

  async function reveal(what: 'transcript' | 'folder') {
    if (!selected) return
    error = null
    try {
      await invoke('reveal', { sessionId: selected.session_id, what })
    } catch (e) {
      error = `Could not open the ${what}: ${e}`
    }
  }
  // Remove asks once more on the same button, so a stray click hides nothing.
  /** The session whose Remove was clicked once: only that one is asked again. */
  let removing: string | null = $state(null)
  const confirmRemove = $derived(removing != null && removing === selected?.session_id)
  let confirmTimer: ReturnType<typeof setTimeout> | undefined
  async function remove() {
    if (!selected) return
    clearTimeout(confirmTimer)
    if (!confirmRemove) {
      removing = selected.session_id
      confirmTimer = setTimeout(() => (removing = null), 3000)
      return
    }
    removing = null
    error = null
    try {
      await invoke('dismiss_session', { agent: selected.agent, sessionId: selected.session_id })
    } catch (e) {
      error = `Could not remove the session: ${e}`
    }
  }

  /** The bar sorts by this first (state::active_sessions); the user's order
   *  only decides inside a group, so a row never moves out of its own. */
  const group = (s: Session) =>
    (s.inactive ? 4 : 0) +
    (s.status === 'waiting' ? 0 : WORKING.includes(s.status) ? 1 : s.status === 'done' ? 2 : 3)
  /** The places (between rows) a session can move to: inside its group. */
  function places(id: string): [number, number] {
    const me = sessions.find((s) => s.session_id === id)
    // Gone mid-drag (ended or removed): nowhere to go.
    if (!me) return [-1, -1]
    const g = group(me)
    const first = sessions.findIndex((s) => group(s) === g)
    return [first, sessions.findLastIndex((s) => group(s) === g) + 1]
  }

  /** Moves a session to `to`, a place between rows (0 = first), and saves the order. */
  async function place(id: string, to: number) {
    const from = sessions.findIndex((s) => s.session_id === id)
    if (from < 0 || to === from || to === from + 1) return
    const moved = sessions.filter((s) => s.session_id !== id)
    moved.splice(to > from ? to - 1 : to, 0, sessions[from])
    // Shown at once; urgency still wins when the next list comes in.
    sessions = moved
    try {
      await invoke('set_order', { ids: moved.map((s) => s.session_id) })
    } catch (e) {
      error = `Could not save the order: ${e}`
    }
  }

  // Dragging a row with the pointer (not HTML5 drag and drop, which the
  // webview can take over for files). It starts once the pointer moves a little.
  let list: HTMLElement
  let press: { id: string; y: number } | null = null
  let dragged: string | null = $state(null)
  /** Where the dragged row would land: a place between rows. */
  let target: number | null = $state(null)
  let justDragged = false
  function rowDown(e: PointerEvent, id: string) {
    if (e.button !== 0) return
    press = { id, y: e.clientY }
    ;(e.currentTarget as Element).setPointerCapture(e.pointerId)
  }
  function rowMove(e: PointerEvent) {
    if (!press || (!dragged && Math.abs(e.clientY - press.y) < 4)) return
    dragged = press.id
    const [lo, hi] = places(dragged)
    if (lo < 0) return void (target = null)
    const at = [...list.querySelectorAll('.si')].filter((r) => {
      const b = r.getBoundingClientRect()
      return b.top + b.height / 2 < e.clientY
    }).length
    target = Math.min(hi, Math.max(lo, at))
  }
  function rowUp() {
    if (dragged && target != null) place(dragged, target)
    justDragged = dragged != null
    // The click that ends a drag comes right after; if none comes, forget it.
    setTimeout(() => (justDragged = false), 0)
    press = null
    dragged = null
    target = null
  }
  function rowKey(e: KeyboardEvent, i: number) {
    if (!e.altKey || (e.key !== 'ArrowUp' && e.key !== 'ArrowDown')) return
    e.preventDefault()
    const id = sessions[i].session_id
    const [lo, hi] = places(id)
    if (e.key === 'ArrowUp' && i > lo) place(id, i - 1)
    if (e.key === 'ArrowDown' && i < hi - 1) place(id, i + 2)
  }

  async function copyId() {
    if (!selected) return
    try {
      await navigator.clipboard.writeText(selected.session_id)
    } catch (e) {
      error = `Could not copy: ${e}`
      return
    }
    copied = true
    setTimeout(() => (copied = false), 1500)
  }

  onMount(() => {
    const unfollow = followSettings()
    getVersion().then((v) => (version = v))
    const unlistenSettings = listen('details-settings', () => (page = 'settings'))
    const unlisten = listen<Session[]>('sessions', (e) => (sessions = e.payload))
    unlisten.then(() => invoke<Session[]>('sessions')).then((s) => (sessions = s))
    // The card's Details button: that session, even if settings were open.
    const unlistenSelect = listen<string>('details-select', (e) => {
      picked = e.payload
      page = 'sessions'
    })
    const tick = setInterval(() => (now = Date.now()), 1000)
    return () => {
      unlisten.then((f) => f())
      unlistenSelect.then((f) => f())
      unlistenSettings.then((f) => f())
      unfollow()
      clearInterval(tick)
    }
  })
</script>

{#snippet ring()}
  <svg viewBox="0 0 64 64" aria-hidden="true">
    <circle cx="32" cy="32" r="8.5" fill="currentColor" />
    <circle cx="32" cy="32" r="19" fill="none" stroke="currentColor" stroke-width="5.5" opacity=".6" />
  </svg>
{/snippet}

{#snippet status(s: Session)}
  <span class="stat {s.inactive ? 'idle' : s.status}">{@render ring()}{label(s)}</span>
{/snippet}

<svelte:window onresize={room} />

<main>
  <nav>
    <div class="view" class:away={page === 'settings'} inert={page === 'settings'}>
    <div class="navhead">
      <span class="K">Sessions · {sessions.length}</span>
      <button class="gear" onclick={() => (page = 'settings')} title="Settings" aria-label="Settings">⚙</button>
    </div>
    <div class="list" role="navigation" aria-label="Sessions" bind:this={list}>
      {#each sessions as s, i (s.session_id)}
        <button
          class="si"
          class:sel={s === selected}
          class:inactive={s.inactive}
          class:dragged={s.session_id === dragged}
          class:drop-before={target === i}
          class:drop-after={target === sessions.length && i === sessions.length - 1}
          style:--h={hue(s.session_id)}
          animate:flip={{ duration: motion ? 180 : 0 }}
          onclick={() => {
            if (justDragged) return void (justDragged = false)
            picked = s.session_id
          }}
          onpointerdown={(e) => rowDown(e, s.session_id)}
          onpointermove={rowMove}
          onpointerup={rowUp}
          onpointercancel={rowUp}
          onkeydown={(e) => rowKey(e, i)}
          title="Drag, or Alt+↑/↓, to order sessions of the same status"
          aria-current={s === selected ? 'true' : undefined}
        >
          <span class="l1"><span class="id" aria-hidden="true"></span>{name(s)}</span>
          {#if s.branch}<span class="l2 branch mono">{s.branch}</span>{/if}
          <span class="l3">{@render status(s)}</span>
        </button>
      {:else}
        <p class="empty">No sessions.</p>
      {/each}
    </div>
    </div>
    <div class="view settings" class:away={page !== 'settings'} inert={page !== 'settings'}>
      <div class="navhead"><button class="back" onclick={() => (page = 'sessions')}>‹ Sessions</button></div>
      <span class="K sk">Settings</span>
      <div
        class="items"
        role="tablist"
        aria-label="Settings"
        aria-orientation="vertical"
        tabindex="-1"
        onkeydown={(e) => {
          const by = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0
          if (!by) return
          e.preventDefault()
          section = SECTIONS[(sectionIndex + by + SECTIONS.length) % SECTIONS.length][0]
          requestAnimationFrame(() => document.querySelector<HTMLElement>('.ni[aria-selected="true"]')?.focus())
        }}
      >
        <span class="ind" style:transform="translateY({sectionIndex * 36}px)" aria-hidden="true"></span>
        {#each SECTIONS as [v, text] (v)}
          <button
            class="ni"
            role="tab"
            id="tab-{v}"
            aria-selected={section === v}
            aria-controls="settings-panel"
            tabindex={section === v ? 0 : -1}
            onclick={() => (section = v)}>{text}</button
          >
        {/each}
      </div>
      {#if groups.length > 1}
        <nav class="toc" aria-label="In {SECTIONS[sectionIndex][1]}">
          <span class="K">In {SECTIONS[sectionIndex][1]}</span>
          {#each groups as g, i (g)}
            <button class:on={i === inView} aria-current={i === inView ? 'location' : undefined} onclick={() => jump(i)}
              >{g}</button
            >
          {/each}
        </nav>
      {/if}
      <div class="brand">
        <span class="logo">
          <svg viewBox="0 0 64 64" aria-hidden="true">
            <circle cx="32" cy="32" r="8.5" fill="currentColor" />
            <circle cx="32" cy="32" r="19" fill="none" stroke="currentColor" stroke-width="5.5" opacity=".6" />
          </svg>Pulse
        </span>
        <span class="by">{version ? `v${version} · ` : ''}by <button class="link" onclick={() => invoke('open_repo')} title="github.com/NoelRevotn/Pulse">NoelRevotn</button></span>
      </div>
    </div>
  </nav>

  {#if page === 'settings'}
    {#key section}
      <div
        class="det set"
        id="settings-panel"
        role="tabpanel"
        aria-labelledby="tab-{section}"
        bind:this={pane}
        onscroll={spy}
        in:fade={enter}
      >
        <Settings {section} />
      </div>
    {/key}
  {:else if selected}
    {@const s = selected}
    {@const t = s.tokens}
    {@const five = currentLimit(s.limits?.five_h, now)}
    {@const seven = currentLimit(s.limits?.seven_d, now)}
    <section class="det" style:--h={hue(s.session_id)}>
      <header>
        <span class="id" aria-hidden="true"></span>
        <h1>{name(s)}</h1>
        {#if s.branch}<span class="branch mono muted">{s.branch}</span>{/if}
        <span class="sp"></span>
        {@render status(s)}
        {#if !s.inactive && WORKING.includes(s.status) && s.turn_started_at}
          <span class="muted mono">{elapsed(now - s.turn_started_at)}</span>
        {/if}
      </header>

      <div class="metrics">
        <div class="m">
          <span class="K">Context</span>
          {#if s.ctx_pct != null}
            <span class="v mono">{Math.round(s.ctx_pct)}%</span>
            <span class="bar {level(s.ctx_pct)}"><i style="width: {Math.min(100, s.ctx_pct)}%"></i></span>
          {:else}
            <span class="v muted">Not known yet</span>
          {/if}
        </div>
        <div class="m">
          <span class="K">5h · 7d limits</span>
          <span class="v mono">{five ? `${Math.round(five.pct)}%` : '—'} · {seven ? `${Math.round(seven.pct)}%` : '—'}</span>
          <span class="s">{five ? (resetText(five, now) ?? '') : ''}</span>
        </div>
        <div class="m">
          <span class="K">Model</span>
          <span class="v">{shortModel(s) ?? '—'}{s.effort ? ` ${s.effort}` : ''}</span>
          <span class="s">{usd(s) ? `${usd(s)}${s.limits ? ' API equiv.' : ''}` : ''}</span>
        </div>
        <div class="m">
          <span class="K">Session</span>
          <span class="v mono">{elapsed(now - s.started_at)}</span>
          <span class="s mono">{s.tools.length} tools</span>
        </div>
      </div>

      <div class="cols">
        <div class="panel">
          <span class="K">Tool timeline · last {s.tools.length}</span>
          <ol class="tl">
            {#each s.tools.toReversed() as tool, i (tool.at + tool.name + i)}
              <li class:now={i === 0 && s.status === 'running' && !s.inactive}>
                <span class="t mono">{time(tool.at)}</span>
                <span class="dot" aria-hidden="true"></span>
                <span class="what"><b>{tool.name}</b>{#if tool.detail}<span class="mono">{tool.detail}</span>{/if}</span>
              </li>
            {:else}
              <li class="empty">No tools yet.</li>
            {/each}
          </ol>
        </div>
        <div class="panel tok">
          <span class="K">Tokens · last reply</span>
          {#if t}
            {@const ctx = t.in + t.cache_read + t.cache_write}
            {@const parts = [
              ['Cache read', t.cache_read, 'var(--accent)'],
              ['Cache written', t.cache_write, 'var(--violet)'],
              ['Input', t.in, 'var(--fill-green)'],
            ] as const}
            <span class="bar stack" aria-hidden="true">
              {#each parts as [, v, c] (c)}<i style="width: {ctx ? (v / ctx) * 100 : 0}%; background: {c}"></i>{/each}
            </span>
            {#each parts as [n, v, c] (n)}
              <span class="row"><span><span class="sw" style:background={c}></span>{n}</span><span class="mono">{count(v)}</span></span>
            {/each}
            <span class="row sum"><span>In context</span><span class="mono">{count(ctx)}</span></span>
            <span class="row muted"><span>Output</span><span class="mono">{count(t.out)}</span></span>
          {:else}
            <span class="muted">No reply yet.</span>
          {/if}
        </div>
      </div>

      <footer>
        <button class="btn" disabled={!s.transcript_path} onclick={() => reveal('transcript')} title="Show the transcript file">
          <svg viewBox="0 0 12 12" aria-hidden="true"><path d="M3 1.5h4l2 2v7H3z M7 1.5v2h2" /></svg>Transcript
        </button>
        <button class="btn" onclick={copyId} title={s.session_id}>
          <svg viewBox="0 0 12 12" aria-hidden="true"
            ><rect x="4" y="4" width="6.5" height="6.5" rx="1" /><path d="M8 4V2H1.5v6.5H4" /></svg
          >{copied ? 'Copied' : 'Copy ID'}
        </button>
        <button class="btn" disabled={!s.cwd} onclick={() => reveal('folder')} title={s.cwd ?? undefined}>
          <svg viewBox="0 0 12 12" aria-hidden="true"><path d="M1.5 3h3l1 1.2h5V10h-9z" /></svg>Folder
        </button>
        <button class="btn" class:danger={confirmRemove} onclick={remove} title="Hide this session until it shows new activity">
          <svg viewBox="0 0 12 12" aria-hidden="true"><path d="M3 3l6 6M9 3l-6 6" /></svg>{confirmRemove ? 'Remove?' : 'Remove'}
        </button>
        <span class="sp"></span>
        {#if error}<span class="err" role="alert">{error}</span>{:else}<span class="dim mono">{s.session_id.slice(0, 8)}…</span>{/if}
      </footer>
    </section>
  {/if}
</main>

<style>
  :global(html) {
    /* Dark scrollbars and native controls. */
    color-scheme: var(--scheme, dark);
  }
  :global(html, body) {
    height: 100%;
    margin: 0;
    background: var(--bg);
    color: var(--text);
    font: 500 13px/1.35 var(--font-ui);
  }
  :global(#app) {
    height: 100%;
  }
  main {
    display: flex;
    height: 100%;
  }
  .mono {
    font-family: var(--font-mono);
    font-size: 11.5px;
    font-variant-numeric: tabular-nums;
  }
  .muted {
    color: var(--muted);
  }
  .dim {
    color: var(--dim);
  }
  .sp {
    flex: 1;
  }
  .K {
    color: var(--dim);
    font: 600 10px var(--font-ui);
    letter-spacing: 0.08em;
    text-transform: uppercase;
  }
  .empty {
    color: var(--dim);
    padding: 8px;
    margin: 0;
  }
  .branch::before {
    content: '⎇ ';
    color: var(--dim);
  }
  button {
    font: inherit;
    color: inherit;
  }

  /* Identity: a dot in the session's own color. */
  .id {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--h);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--h) 22%, transparent);
  }
  .stat {
    --c: var(--grey);
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 20px;
    padding: 0 8px;
    border-radius: 10px;
    color: var(--c);
    background: color-mix(in srgb, var(--c) 14%, transparent);
    font: 600 11.5px var(--font-ui);
    white-space: nowrap;
  }
  .stat svg {
    width: 10px;
    height: 10px;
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

  /* Sessions: their own scroll. */
  nav {
    position: relative;
    flex: none;
    width: 232px;
    overflow: hidden;
    border-right: 1px solid var(--border);
    background: var(--side);
  }
  /* Sessions or settings: one slides and fades out as the other comes in. */
  .view {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    transition:
      opacity 0.22s cubic-bezier(0.2, 0.7, 0.2, 1),
      transform 0.22s cubic-bezier(0.2, 0.7, 0.2, 1);
  }
  .view.away {
    opacity: 0;
    transform: translateX(-10px);
  }
  .view.settings.away {
    transform: translateX(10px);
  }
  .back {
    padding: 4px 6px;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--muted);
    cursor: pointer;
  }
  .back:hover {
    background: var(--hover);
    color: var(--text);
  }
  .sk {
    padding: 4px 16px 6px;
  }
  .items {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 0 8px;
  }
  .ind {
    position: absolute;
    top: 0;
    left: 8px;
    right: 8px;
    height: 34px;
    border-radius: 8px;
    background: var(--surface);
    box-shadow: inset 2px 0 0 var(--accent);
    transition: transform 0.25s cubic-bezier(0.2, 0.7, 0.2, 1);
  }
  .ni {
    position: relative;
    height: 34px;
    padding: 0 12px;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--muted);
    text-align: left;
    cursor: pointer;
    transition: color 0.2s;
  }
  .ni:hover,
  .ni[aria-selected='true'] {
    color: var(--text);
  }
  .ni:focus-visible,
  .gear:focus-visible,
  .back:focus-visible,
  .link:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  /* Only here: the brand, quiet, at the foot of the settings. */
  .brand {
    display: flex;
    flex-direction: column;
    gap: 3px;
    margin-top: auto;
    padding: 12px 16px 14px;
    border-top: 1px solid var(--line);
  }
  .logo {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 15px;
    font-weight: 650;
  }
  .logo svg {
    width: 20px;
    height: 20px;
    color: var(--accent);
  }
  .by {
    color: var(--dim);
    font-size: 11.5px;
  }
  .link {
    padding: 0;
    border: 0;
    border-bottom: 1px dotted var(--dim);
    background: none;
    color: var(--muted);
    font-size: inherit;
    cursor: pointer;
  }
  .link:hover {
    color: var(--text);
  }
  .det.set {
    display: block;
    overflow-y: auto;
    /* Room for the scrollbar kept, so the width never jumps. */
    scrollbar-gutter: stable;
    padding: 20px 26px;
  }
  .toc {
    display: flex;
    flex-direction: column;
    margin: 14px 8px 0 20px;
    padding-left: 10px;
    border-left: 1px solid var(--border);
  }
  .toc .K {
    padding: 2px 0 4px;
  }
  .toc button {
    padding: 3px 0;
    border: 0;
    background: none;
    color: var(--muted);
    font-size: 12px;
    text-align: left;
    cursor: pointer;
    transition: color 0.2s;
  }
  .toc button:hover {
    color: var(--text);
  }
  .toc button.on {
    color: var(--accent);
  }
  .toc button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  @media (prefers-reduced-motion: reduce) {
    .view,
    .ind {
      transition: none;
    }
  }
  .navhead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 10px 10px 6px 16px;
  }
  .gear {
    width: 26px;
    height: 26px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: none;
    color: var(--muted);
    cursor: pointer;
    transition:
      color 0.2s,
      border-color 0.2s;
  }
  .gear:hover {
    color: var(--accent);
    border-color: var(--accent);
  }
  .list {
    flex: 1;
    overflow-y: auto;
    padding: 0 8px 10px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .si {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 4px;
    padding: 9px 10px;
    border: 1px solid transparent;
    border-radius: 9px;
    background: none;
    text-align: left;
    cursor: pointer;
  }
  .si:hover {
    background: var(--surface);
  }
  .si.sel {
    background: var(--surface);
    border-color: var(--border);
    box-shadow: inset 3px 0 0 var(--h);
  }
  .si.dragged {
    opacity: 0.5;
  }
  .si.drop-before {
    box-shadow: inset 0 2px 0 var(--accent);
  }
  .si.drop-after {
    box-shadow: inset 0 -2px 0 var(--accent);
  }
  .si.inactive {
    opacity: 0.6;
  }
  .si .l1 {
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 600;
  }
  .si .l2,
  .si .l3 {
    padding-left: 16px;
  }
  .si .l2 {
    color: var(--muted);
  }

  /* The picked session. */
  .det {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 14px 16px;
  }
  header {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  h1 {
    margin: 0;
    font-size: 16px;
    white-space: nowrap;
  }
  header .branch {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .metrics {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 8px;
  }
  .m {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    padding: 8px 10px;
    border-radius: 9px;
    background: var(--raised);
  }
  .m .v {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .m .s {
    min-height: 1.3em;
    color: var(--dim);
    font-size: 11px;
  }
  .bar {
    display: flex;
    height: 4px;
    border-radius: 3px;
    background: var(--border);
    overflow: hidden;
  }
  .bar i {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  .bar.warn i {
    background: var(--fill-amber);
  }
  .bar.high i {
    background: var(--fill-red);
  }
  .bar.stack {
    height: 8px;
  }

  .cols {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 1.25fr 1fr;
    gap: 14px;
  }
  .panel {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-height: 0;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--glass);
    box-shadow: var(--edge);
  }
  /* The timeline: its own scroll, newest first. */
  .tl {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .tl li {
    display: grid;
    grid-template-columns: 58px 14px 1fr;
    gap: 6px;
    align-items: start;
    padding: 4px 0;
  }
  .tl .t {
    color: var(--dim);
    text-align: right;
  }
  .tl .dot {
    position: relative;
    width: 8px;
    height: 8px;
    margin: 4px 3px;
    border-radius: 50%;
    background: var(--border);
  }
  .tl li:not(:last-child) .dot::after {
    content: '';
    position: absolute;
    left: 3px;
    top: 10px;
    width: 2px;
    height: 24px;
    background: var(--border);
  }
  .tl li.now .dot {
    background: var(--violet);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--violet) 20%, transparent);
  }
  .what {
    min-width: 0;
  }
  .what b {
    font-weight: 600;
  }
  .what span {
    display: block;
    overflow: hidden;
    color: var(--muted);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tok .row {
    display: flex;
    justify-content: space-between;
    gap: 8px;
  }
  .tok .sum {
    padding-top: 6px;
    border-top: 1px solid var(--border);
  }
  .sw {
    display: inline-block;
    width: 8px;
    height: 8px;
    margin-right: 6px;
    border-radius: 2px;
  }

  footer {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 11px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--raised);
    font-weight: 600;
    font-size: 12px;
    cursor: pointer;
  }
  .btn.danger {
    border-color: var(--red);
    color: var(--red);
  }
  .btn:hover:not(:disabled) {
    border-color: var(--stronger);
  }
  .btn:disabled {
    color: var(--dim);
    cursor: default;
  }
  .btn svg {
    width: 12px;
    height: 12px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .err {
    color: var(--red);
    font-size: 12px;
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
</style>
