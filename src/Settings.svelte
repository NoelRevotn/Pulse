<script lang="ts">
  // The settings pane in Details (option A of settings-options.html). Each
  // change is saved at once and the bar follows it live.
  import { invoke } from '@tauri-apps/api/core'
  import Seg from './lib/Seg.svelte'
  import { SETTINGS_SHORTCUT, change, settings, shortcutLabel, type Settings } from './lib/settings.svelte'
  import { chime } from './lib/sound'

  let { section }: { section: 'bar' | 'alerts' | 'general' } = $props()

  let error: string | null = $state(null)
  async function set(patch: Partial<Settings>) {
    error = null
    try {
      await change(patch)
    } catch (e) {
      error = String(e)
    }
  }

  // Unfold preview: restarts the mini card's animation.
  let unfoldRun = $state(0)
  // Reset position: the mini screen's pill goes home.
  let resetRun = $state(0)
  async function resetPosition() {
    error = null
    try {
      await invoke('reset_position')
      resetRun++
    } catch (e) {
      error = `Could not reset the position: ${e}`
    }
  }

  // Low-end mode: WebView2 only (Windows). It applies when the bar starts, so
  // a restart is offered while the setting differs from the running bar.
  const WIN = navigator.userAgent.includes('Windows')
  let lowEndRunning: boolean | null = $state(null)
  if (WIN) invoke<boolean>('low_end_running').then((v) => (lowEndRunning = v))
  async function restart() {
    error = null
    try {
      await invoke('restart')
    } catch (e) {
      error = `Could not restart Pulse: ${e}`
    }
  }

  // Thresholds: typed values, saved once the pair makes sense.
  type Pair = 'ctx' | 'limit'
  let draft = $state({
    ctx: [settings.ctx_warn, settings.ctx_high],
    limit: [settings.limit_warn, settings.limit_high],
  })
  let pairError: Pair | null = $state(null)
  // Saved values (here or from elsewhere) replace what was typed.
  $effect(() => {
    draft = {
      ctx: [settings.ctx_warn, settings.ctx_high],
      limit: [settings.limit_warn, settings.limit_high],
    }
    pairError = null
  })
  function saveThresholds(p: Pair) {
    const [warn, high] = draft[p].map(Number)
    if (!(Number.isInteger(warn) && Number.isInteger(high) && warn >= 1 && high <= 100 && warn < high)) {
      pairError = p
      return
    }
    pairError = null
    set(p === 'ctx' ? { ctx_warn: warn, ctx_high: high } : { limit_warn: warn, limit_high: high })
  }

  // Shortcut: the next key press with a modifier becomes it.
  let capturing = $state(false)
  function capture(e: KeyboardEvent) {
    if (!capturing) return
    e.preventDefault()
    if (e.key === 'Escape') return void (capturing = false)
    if (['Control', 'Alt', 'Shift', 'Meta', 'OS'].includes(e.key)) return
    const mods = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && 'Cmd'].filter(Boolean)
    // The physical key ("KeyP"); some keyboards and tools send none, then the
    // character, which Ctrl+Alt can turn into another one.
    const key = e.code || (e.key.length === 1 ? e.key.toUpperCase() : '')
    if (!key) return
    capturing = false
    set({ shortcut: [...mods, key].join('+') })
  }

  const SECTIONS = {
    bar: ['Bar', 'What the pill and its card show.'],
    alerts: ['Alerts', "The pill's glow and sound."],
    general: ['General', 'When it shows up and goes away.'],
  }
</script>

<svelte:window onkeydown={capture} />

{#snippet sw(on: boolean, label: string, flip: () => void)}
  <button class="sw" class:on role="switch" aria-checked={on} aria-label={label} onclick={flip}></button>
{/snippet}

{#snippet thresholds(p: Pair, label: string)}
  {@const [warn, high] = draft[p].map(Number)}
  <div class="thr">
    <div class="nums">
      <input
        type="number"
        min="1"
        max="99"
        aria-label="{label}: amber from"
        bind:value={draft[p][0]}
        onchange={() => saveThresholds(p)}
      />
      <span>% ·</span>
      <input
        type="number"
        min="2"
        max="100"
        aria-label="{label}: red and alert from"
        bind:value={draft[p][1]}
        onchange={() => saveThresholds(p)}
      />
      <span>%</span>
    </div>
    <div class="zones" class:bad={pairError === p} aria-hidden="true">
      <i style:width="{Math.min(warn, 100)}%" style:background="var(--fill-green)"></i>
      <i style:width="{Math.max(0, Math.min(high, 100) - warn)}%" style:background="var(--fill-amber)"></i>
      <i style:width="{Math.max(0, 100 - high)}%" style:background="var(--fill-red)"></i>
    </div>
    {#if pairError === p}<span class="bad-text">Whole numbers, amber below red.</span>{/if}
  </div>
{/snippet}

<h2>{SECTIONS[section][0]}</h2>
<p class="sub">{SECTIONS[section][1]}</p>

{#if section === 'bar'}
  <div class="group" data-g="Look">
    <div class="gh"><span class="K">Look</span><span class="gd">All windows.</span></div>
    <div class="row">
      <div><div class="t">Theme</div><div class="d">System follows your system's light or dark mode.</div></div>
      <Seg
        label="Theme"
        value={settings.theme}
        options={[['dark', 'Dark'], ['light', 'Light'], ['system', 'System']]}
        onpick={(v) => set({ theme: v })}
      />
    </div>
    <div class="row">
      <div><div class="t">Font</div><div class="d">Text and numbers. All built in, or your system's.</div></div>
      <Seg
        label="Font"
        value={settings.font}
        options={[['inter', 'Inter'], ['geist', 'Geist'], ['plex', 'Plex'], ['system', 'System']]}
        onpick={(v) => set({ font: v })}
      />
    </div>
    <div class="row">
      <div><div class="t">Text size</div><div class="d">The pill and its card.</div></div>
      <Seg
        label="Text size"
        value={settings.text_size}
        options={[['small', 'Small'], ['normal', 'Normal'], ['large', 'Large']]}
        onpick={(v) => set({ text_size: v })}
      />
    </div>
  </div>

  <div class="group" data-g="Pill">
    <div class="gh"><span class="K">Pill</span><span class="gd">Always on screen.</span></div>
    <div class="row">
      <div>
        <div class="t">Cost</div>
        <div class="d">Usage limits, dollars, or nothing. With a subscription, dollars are what the same use would cost on the API.</div>
      </div>
      <Seg
        label="Cost"
        value={settings.cost}
        options={[['limit_pct', 'Limits %'], ['usd', 'USD'], ['hidden', 'Hidden']]}
        onpick={(v) => set({ cost: v })}
      />
    </div>
  </div>

  <div class="group" data-g="Card">
    <div class="gh"><span class="K">Card</span><span class="gd">When you hover the pill.</span></div>
    <div class="row col">
      <div><div class="t">Layout</div><div class="d">What shows when you hover the pill.</div></div>
      <div class="thumbs" role="radiogroup" aria-label="Card layout">
        {#each [['sections', 'Sections'], ['bars', 'Bars'], ['tiles_first', 'Tiles first']] as const as [v, text] (v)}
          <button
            class="th"
            role="radio"
            aria-checked={settings.card_layout === v}
            onclick={() => set({ card_layout: v })}
          >
            <span class="mini-card {v}" aria-hidden="true">
              {#if v === 'tiles_first'}<span class="tiles"><i></i><i></i><i></i></span>{/if}
              {#if v === 'bars'}
                <span class="bar" style:--w="38%"></span><span class="bar" style:--w="42%"></span><span class="bar" style:--w="18%"></span>
              {:else}
                <span class="ln" style:width="40%"></span><span class="bar" style:--w="38%"></span>
                <span class="ln" style:width="30%"></span><span class="bar" style:--w="42%"></span>
              {/if}
              {#if v !== 'tiles_first'}<span class="tiles"><i></i><i></i><i></i></span>{/if}
            </span>
            <span>{text}</span>
          </button>
        {/each}
      </div>
    </div>
    <div class="row">
      <div><div class="t">Unfold</div><div class="d">How the card opens. ▶ plays it.</div></div>
      <div class="inline">
        {#key unfoldRun}
          <span class="unfold {unfoldRun ? settings.card_unfold : ''}" aria-hidden="true">
            <span class="p"></span>
            <span class="c"><i style:width="50%"></i><i></i><i style:width="70%"></i><i style:width="40%"></i></span>
          </span>
        {/key}
        <Seg
          label="Unfold"
          value={settings.card_unfold}
          options={[['morph', 'Morph'], ['cascade', 'Cascade']]}
          onpick={(v) => set({ card_unfold: v }).then(() => unfoldRun++)}
        />
        <button class="btn play" onclick={() => unfoldRun++} aria-label="Play the unfold">▶</button>
      </div>
    </div>
  </div>

  <div class="group" data-g="Position">
    <div class="gh"><span class="K">Position</span><span class="gd">Where the pill sits.</span></div>
    <div class="row">
      <div>
        <div class="t">Reset position</div>
        <div class="d">Back to the top center of the main screen, 48 px down.</div>
      </div>
      <div class="inline">
        {#key resetRun}
          <span class="scr" class:reset={resetRun > 0} aria-hidden="true"><span class="pp"></span></span>
        {/key}
        <button class="btn" onclick={resetPosition}>Reset</button>
      </div>
    </div>
  </div>

  {#if WIN}
    <div class="group" data-g="Performance">
      <div class="gh"><span class="K">Performance</span><span class="gd">For older or low-memory computers.</span></div>
      <div class="row">
        <div>
          <div class="t">Low-end mode</div>
          <div class="d">About 17 MB less memory: the processor draws instead of the graphics card. Applies when Pulse restarts.</div>
        </div>
        <div class="inline">
          {#if lowEndRunning !== null && lowEndRunning !== settings.low_end}
            <button class="btn" onclick={restart}>Restart now</button>
          {/if}
          {@render sw(settings.low_end, 'Low-end mode', () => set({ low_end: !settings.low_end }))}
        </div>
      </div>
    </div>
  {/if}
{:else if section === 'alerts'}
  <div class="group" data-g="When">
    <div class="gh"><span class="K">When</span><span class="gd">Each one on or off.</span></div>
    <div class="row">
      <div><div class="t">Waiting for you</div><div class="d">A permission or a question.</div></div>
      {@render sw(settings.alerts.waiting, 'Alert when waiting for you', () =>
        set({ alerts: { ...settings.alerts, waiting: !settings.alerts.waiting } }),
      )}
    </div>
    <div class="row">
      <div><div class="t">Task done</div></div>
      {@render sw(settings.alerts.done, 'Alert when a task is done', () =>
        set({ alerts: { ...settings.alerts, done: !settings.alerts.done } }),
      )}
    </div>
    <div class="row">
      <div><div class="t">Context or limit high</div><div class="d">On crossing the red line below.</div></div>
      {@render sw(settings.alerts.over, 'Alert when context or a limit is high', () =>
        set({ alerts: { ...settings.alerts, over: !settings.alerts.over } }),
      )}
    </div>
  </div>
  <div class="group" data-g="Sound">
    <div class="gh"><span class="K">Sound</span><span class="gd">Made on the spot.</span></div>
    <div class="row">
      <div><div class="t">Sound</div><div class="d">▶ plays it.</div></div>
      <div class="inline">
        <Seg
          label="Sound"
          value={settings.sound}
          options={[['chord', 'Chord'], ['soft', 'Soft'], ['low', 'Low'], ['off', 'Off']]}
          onpick={(v) => set({ sound: v }).then(() => chime(v, 'waiting'))}
        />
        <button
          class="btn play"
          disabled={settings.sound === 'off'}
          onclick={() => chime(settings.sound, 'waiting')}
          aria-label="Play the sound">▶</button
        >
      </div>
    </div>
    <div class="row">
      <div><div class="t">Open and close</div><div class="d">When Pulse appears and when all sessions end.</div></div>
      {@render sw(settings.presence_sound, 'Sound when Pulse opens and when all sessions end', () =>
        set({ presence_sound: !settings.presence_sound }).then(() => settings.presence_sound && chime(settings.sound, 'open')),
      )}
    </div>
  </div>
  <div class="group" data-g="Thresholds">
    <div class="gh"><span class="K">Thresholds</span><span class="gd">Amber from · red and alert from.</span></div>
    <div class="row">
      <div><div class="t">Context</div><div class="d">Amber from · red and alert from.</div></div>
      {@render thresholds('ctx', 'Context')}
    </div>
    <div class="row">
      <div><div class="t">Usage limits</div><div class="d">5 h and 7 d. Amber from · red and alert from.</div></div>
      {@render thresholds('limit', 'Usage limits')}
    </div>
  </div>
{:else}
  <div class="group" data-g="Timing">
    <div class="gh"><span class="K">Timing</span><span class="gd">When the bar leaves.</span></div>
    <div class="row">
      <div><div class="t">Close after the last session</div><div class="d">The bar leaves on its own when none is left.</div></div>
      <Seg
        label="Close after the last session"
        value={settings.close_after_s}
        options={[[5, '5 s'], [10, '10 s'], [30, '30 s'], [60, '1 min']]}
        onpick={(v) => set({ close_after_s: v })}
      />
    </div>
    <div class="row">
      <div><div class="t">Inactive after</div><div class="d">A quiet session dims and stops counting as open.</div></div>
      <Seg
        label="Inactive after"
        value={settings.inactive_after_min}
        options={[[5, '5 min'], [15, '15 min'], [30, '30 min'], [60, '1 h']]}
        onpick={(v) => set({ inactive_after_min: v })}
      />
    </div>
  </div>
  <div class="group" data-g="Shortcut">
    <div class="gh"><span class="K">Shortcut</span><span class="gd">Works from any app.</span></div>
    <div class="row">
      <div>
        <div class="t">Show / hide</div>
        <div class="d">Brings the pill back if it is off the screen. Click, then press the new keys. Esc cancels.</div>
      </div>
      <button
        class="key mono"
        class:capturing
        onclick={() => (capturing = !capturing)}
        onblur={() => (capturing = false)}
        aria-label="Change the shortcut"
      >
        {capturing ? 'Press keys…' : shortcutLabel(settings.shortcut)}
      </button>
    </div>
    <div class="row">
      <div><div class="t">Open settings</div><div class="d">Opens this page, also with the pill out of sight. Fixed.</div></div>
      <span class="key mono">{shortcutLabel(SETTINGS_SHORTCUT)}</span>
    </div>
  </div>
  <div class="group" data-g="All">
    <div class="gh"><span class="K">All</span><span class="gd">Everything at once.</span></div>
    <div class="row">
      <div>
        <div class="t">Reset all settings</div>
        <div class="d">Back to the defaults. They live in <span class="mono">~/.pulse/settings.json</span>.</div>
      </div>
      <button class="btn" onclick={() => invoke('set_settings', { settings: {} }).catch((e) => (error = String(e)))}
        >Reset all</button
      >
    </div>
  </div>
{/if}

{#if error}<p class="error" role="alert">{error}</p>{/if}

<style>
  h2 {
    margin: 0 0 2px;
    font-size: 18px;
  }
  .sub {
    margin: 0 0 8px;
    color: var(--muted);
    font-size: 12.5px;
  }
  .group {
    margin: 0 0 20px;
  }
  /* A group's title stays on top while its rows scroll under it. */
  .gh {
    position: sticky;
    top: -20px;
    z-index: 1;
    display: flex;
    align-items: baseline;
    gap: 8px;
    padding: 12px 0 8px;
    border-bottom: 1px solid var(--border);
    background: var(--bg);
  }
  .K {
    color: var(--text);
    font: 600 12.5px var(--font-ui);
  }
  .gd {
    color: var(--dim);
    font-size: 11.5px;
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 18px;
    min-height: 56px;
    box-sizing: border-box;
    padding: 10px 0;
  }
  .row + .row {
    border-top: 1px solid var(--line);
  }
  .row.col {
    display: block;
  }
  .t {
    font-size: 13.5px;
  }
  .d {
    max-width: 340px;
    color: var(--dim);
    font-size: 12px;
  }
  .inline {
    display: flex;
    flex: none;
    align-items: center;
    gap: 10px;
  }
  .btn {
    flex: none;
    padding: 5px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--hover);
    font-size: 12.5px;
    cursor: pointer;
  }
  .btn:hover:not(:disabled) {
    border-color: var(--accent);
  }
  .btn:disabled {
    color: var(--dim);
    cursor: default;
  }
  .btn.play {
    color: var(--accent);
  }
  .btn.play:disabled {
    color: var(--dim);
  }
  button:focus-visible,
  input:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .sw {
    position: relative;
    flex: none;
    width: 34px;
    height: 20px;
    border: 0;
    border-radius: 10px;
    background: var(--strong);
    cursor: pointer;
    transition: background 0.2s;
  }
  .sw::after {
    content: '';
    position: absolute;
    top: 3px;
    left: 3px;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: var(--muted);
    transition:
      transform 0.22s cubic-bezier(0.2, 0.7, 0.2, 1),
      background 0.2s;
  }
  .sw.on {
    background: color-mix(in srgb, var(--accent) 33%, transparent);
  }
  .sw.on::after {
    transform: translateX(14px);
    background: var(--accent);
  }

  .thumbs {
    display: flex;
    gap: 10px;
    margin: 8px 0 2px;
  }
  .th {
    width: 150px;
    padding: 8px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--hover);
    color: var(--muted);
    font-size: 12px;
    text-align: left;
    cursor: pointer;
    transition:
      border-color 0.2s,
      background 0.2s;
  }
  .th[aria-checked='true'] {
    border-color: var(--accent);
    background: color-mix(in srgb, var(--accent) 6%, transparent);
    color: var(--text);
  }
  .mini-card {
    display: flex;
    flex-direction: column;
    gap: 4px;
    height: 84px;
    margin-bottom: 6px;
    padding: 6px;
    border: 1px solid var(--line);
    border-radius: 7px;
    background: var(--surface);
  }
  .mini-card.bars .tiles {
    margin-top: auto;
  }
  .ln,
  .bar {
    display: block;
    height: 5px;
    border-radius: 3px;
    background: var(--track);
  }
  .bar {
    background: linear-gradient(90deg, var(--accent) var(--w, 50%), var(--track) 0);
  }
  .tiles {
    display: flex;
    gap: 3px;
  }
  .tiles i {
    flex: 1;
    height: 16px;
    border-radius: 3px;
    background: var(--track);
  }

  .unfold {
    position: relative;
    width: 96px;
    height: 54px;
  }
  .unfold .p {
    position: absolute;
    top: 0;
    left: 12px;
    width: 72px;
    height: 12px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--glass);
  }
  .unfold .c {
    position: absolute;
    top: 15px;
    left: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
    width: 96px;
    height: 39px;
    padding: 5px;
    box-sizing: border-box;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--surface);
    transform-origin: 50% 0;
  }
  .unfold .c i {
    height: 4px;
    border-radius: 2px;
    background: var(--track);
  }
  .unfold.morph .c {
    animation: morph 0.45s cubic-bezier(0.2, 0.7, 0.2, 1) both;
  }
  .unfold.cascade .c {
    animation: card 0.35s both;
  }
  .unfold.cascade .c i {
    animation: rise 0.25s cubic-bezier(0.2, 0.7, 0.2, 1) both;
  }
  .unfold.cascade .c i:nth-child(2) {
    animation-delay: 0.08s;
  }
  .unfold.cascade .c i:nth-child(3) {
    animation-delay: 0.16s;
  }
  .unfold.cascade .c i:nth-child(4) {
    animation-delay: 0.24s;
  }
  @keyframes morph {
    from {
      opacity: 0.3;
      transform: scale(0.8, 0.3);
    }
  }
  @keyframes card {
    from {
      background: transparent;
      border-color: transparent;
    }
  }
  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(-4px);
    }
  }

  .scr {
    position: relative;
    flex: none;
    width: 96px;
    height: 54px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--desk);
  }
  .pp {
    position: absolute;
    top: 6px;
    left: 34px;
    width: 26px;
    height: 6px;
    border-radius: 3px;
    background: var(--accent);
  }
  .scr.reset .pp {
    animation: home 0.6s cubic-bezier(0.2, 0.7, 0.2, 1) both;
  }
  @keyframes home {
    from {
      top: 38px;
      left: 62px;
    }
  }

  .thr {
    flex: none;
    width: 220px;
  }
  .nums {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 6px;
    margin-bottom: 6px;
    color: var(--muted);
    font-size: 12px;
  }
  input {
    width: 52px;
    padding: 2px 6px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--hover);
    color: var(--text);
    font: inherit;
    text-align: right;
  }
  .zones {
    display: flex;
    height: 7px;
    overflow: hidden;
    border-radius: 4px;
  }
  .zones i {
    transition: width 0.3s cubic-bezier(0.2, 0.7, 0.2, 1);
  }
  .zones.bad {
    outline: 1px solid var(--red);
  }
  .bad-text,
  .error {
    color: var(--red);
    font-size: 12px;
  }
  .error {
    margin: 0;
  }

  .key {
    flex: none;
    min-width: 96px;
    padding: 4px 10px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--hover);
    cursor: pointer;
  }
  /* The fixed one: shown, not a button. */
  span.key {
    box-sizing: border-box;
    text-align: center;
    cursor: default;
  }
  .key.capturing {
    border-color: var(--accent);
    color: var(--accent);
  }

  @media (prefers-reduced-motion: reduce) {
    * {
      transition: none !important;
      animation: none !important;
    }
  }
</style>
