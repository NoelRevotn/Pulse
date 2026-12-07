<script lang="ts">
  // The setup / uninstall window (Pulse-brand/setup-window.html): says what
  // will change, shows the exact diff, and writes only on confirm.
  import { invoke } from '@tauri-apps/api/core'
  import { getCurrentWindow } from '@tauri-apps/api/window'
  import { followSettings } from './lib/settings.svelte'

  type Plan = {
    settings_path: string
    before: string
    after: string
    done: boolean
    own_statusline: string | null
    installed: boolean
    version: string
  }
  type Outcome = { backup: string | null; deleted: boolean }

  const mode = new URLSearchParams(location.search).get('mode') === 'uninstall' ? 'uninstall' : 'setup'
  const setup = mode === 'setup'

  let plan = $state<Plan | null>(null)
  let error = $state<string | null>(null)
  let outcome = $state<Outcome | null>(null)
  let busy = $state(false)
  let deleteAll = $state(false)

  $effect(() => followSettings())
  invoke<Plan>('setup_plan', { mode }).then(
    (p) => (plan = p),
    (e) => (error = String(e)),
  )

  /** Line diff (LCS): the files are a few hundred lines at most. */
  function diff(a: string, b: string) {
    const x = a.split('\n'), y = b.split('\n')
    const n = x.length, m = y.length
    const L = Array.from({ length: n + 1 }, () => new Uint16Array(m + 1))
    for (let i = n - 1; i >= 0; i--)
      for (let j = m - 1; j >= 0; j--)
        L[i][j] = x[i] === y[j] ? L[i + 1][j + 1] + 1 : Math.max(L[i + 1][j], L[i][j + 1])
    const out: { t: string; k: '' | 'a' | 'r' }[] = []
    let i = 0, j = 0
    while (i < n || j < m) {
      if (i < n && j < m && x[i] === y[j]) out.push({ t: x[i++], k: '' }), j++
      else if (j < m && (i >= n || L[i][j + 1] >= L[i + 1][j])) out.push({ t: y[j++], k: 'a' })
      else out.push({ t: x[i++], k: 'r' })
    }
    return out.filter((l, idx) => l.t !== '' || idx < out.length - 1)
  }
  const lines = $derived(plan ? diff(plan.before, plan.after) : [])
  const added = $derived(lines.filter((l) => l.k === 'a').length)
  const removed = $derived(lines.filter((l) => l.k === 'r').length)
  const esc = (s: string) => s.replaceAll('&', '&amp;').replaceAll('<', '&lt;')
  const home = (p: string) => esc(p).replace(/^[A-Za-z]:[\\/]Users[\\/][^\\/]+|^\/(Users|home)\/[^/]+/, '~').replaceAll('\\', '/')

  async function apply() {
    busy = true
    try {
      outcome = await invoke<Outcome>('setup_apply', { mode, deleteAll })
    } catch (e) {
      error = String(e)
    }
    busy = false
  }
  const close = () => getCurrentWindow().close()
</script>

{#snippet mark(kind: 'logo' | 'ok' | 'bad')}
  <span class="mark {kind}" aria-hidden="true">
    {#if kind === 'logo'}
      <svg viewBox="0 0 64 64"><circle cx="32" cy="32" r="8.5" fill="currentColor" /><circle cx="32" cy="32" r="19" fill="none" stroke="currentColor" stroke-width="5.5" opacity=".6" /></svg>
    {:else if kind === 'ok'}✓{:else}!{/if}
  </span>
{/snippet}

{#snippet step(ic: string, t: string, d = '')}
  <div class="step">
    <span class="ic" class:ok={ic === '✓'} class:rm={ic === '−'}>{ic}</span>
    <div><div class="t">{@html t}</div>{#if d}<div class="d">{@html d}</div>{/if}</div>
  </div>
{/snippet}

<main>
  <div class="body">
    {#if error}
      <div class="hero">
        {@render mark('bad')}
        <div>
          <h1>{setup ? 'settings.json could not be read' : 'Pulse could not be removed'}</h1>
          <p class="sub">{error}. Nothing was changed{setup ? '; once it is fixed, setup can run again' : ''}.</p>
        </div>
      </div>
    {:else if outcome}
      <div class="hero">
        {@render mark('ok')}
        <div>
          {#if setup}
            <h1>Pulse is ready</h1>
            <p class="sub">The bar appears with the next Claude Code session. Sessions already open show it after a restart.</p>
          {:else}
            <h1>Pulse was removed</h1>
            <p class="sub">Claude Code no longer runs it{outcome.deleted ? ', and ~/.pulse is gone' : ''}.</p>
          {/if}
        </div>
      </div>
      {#if setup && plan}
        <div class="steps">
          {@render step('✓', `Pulse ${plan.version} is installed`, 'In <span class="mono">~/.pulse/bin</span>.')}
          {#if outcome.backup}{@render step('✓', 'Your settings were copied', `To <span class="mono">${home(outcome.backup)}</span>.`)}{/if}
          {@render step('✓', 'Pulse was added to Claude Code')}
        </div>
      {/if}
    {:else if plan}
      {#if setup && plan.done}
        <div class="hero">
          {@render mark('ok')}
          <div><h1>Pulse is already connected</h1><p class="sub">Claude Code already uses it, so its settings stay as they are.</p></div>
        </div>
        {#if !plan.installed}
          <div class="steps">{@render step('1', `Pulse ${plan.version} replaces the copy in <span class="mono">~/.pulse/bin</span>`)}</div>
        {/if}
      {:else if !setup && plan.done}
        <div class="hero">
          {@render mark('ok')}
          <div><h1>Pulse is not in Claude Code</h1><p class="sub">Its settings.json has nothing of Pulse to remove.</p></div>
        </div>
      {:else}
        <div class="hero">
          {@render mark('logo')}
          <div>
            <h1>{setup ? 'Connect Pulse to Claude Code' : 'Remove Pulse from Claude Code'}</h1>
            <p class="sub">Here is what {setup ? 'setup' : 'removing'} does. Nothing changes until you confirm.</p>
          </div>
        </div>
        <div class="steps">
          {#if setup}
            {#if plan.installed}
              {@render step('✓', `Pulse ${plan.version} is installed`, 'In <span class="mono">~/.pulse/bin</span>.')}
            {:else}
              {@render step('1', `Pulse ${plan.version} is installed`, 'Copied to <span class="mono">~/.pulse/bin</span>, where Claude Code runs it.')}
            {/if}
            {@render step(plan.installed ? '1' : '2', 'Your current settings are copied first', 'Into <span class="mono">~/.pulse/backups/</span>, untouched.')}
            {@render step(plan.installed ? '2' : '3', 'Pulse is added to Claude Code', `Its hooks and status line go into <span class="mono">${home(plan.settings_path)}</span>. Everything already there stays as it is.`)}
          {:else}
            {@render step('−', 'Pulse is removed from Claude Code', 'Only what Pulse added goes; anything changed since then stays. Untouched since setup, settings.json is restored byte for byte.')}
            {#if plan.own_statusline}{@render step('−', 'Your previous status line comes back', `<span class="mono">${esc(plan.own_statusline)}</span>`)}{/if}
          {/if}
        </div>
        {#if setup && plan.own_statusline}
          <div class="note">
            <span aria-hidden="true">ℹ</span>
            <div><b>Your status line stays.</b> You already use one (<span class="mono">{plan.own_statusline}</span>). Pulse runs it after recording, so it shows exactly as now, and it is restored as it was if Pulse is removed.</div>
          </div>
        {/if}
        <details>
          <summary><b>See the exact change to settings.json</b><span class="n"><span class="a">+{added}</span> <span class="r">−{removed}</span></span></summary>
          <pre>{#each lines as l}<span class={l.k}>{l.k === 'a' ? '+ ' : l.k === 'r' ? '- ' : '  '}{l.t}</span>{/each}</pre>
        </details>
        {#if setup}
          <div class="note">
            <span aria-hidden="true">ℹ</span>
            <div>Pulse adds nothing to your conversations and costs no tokens. <b>Your prompts are never read</b>: Pulse keeps only status, model, tokens and time.</div>
          </div>
        {:else}
          <label class="chk">
            <input type="checkbox" bind:checked={deleteAll} />
            <div>Also delete Pulse's own files<div class="d"><span class="mono">~/.pulse</span>: its settings, themes, the copies of your settings and the app itself. Unticked, they are kept for a later reinstall.</div></div>
          </label>
        {/if}
      {/if}
    {/if}
  </div>

  <footer>
    <button class="link" onclick={() => invoke('open_repo')} title="github.com/NoelRevotn/Pulse">Learn more on GitHub</button>
    {#if error}
      {#if setup}<button class="btn" onclick={() => invoke('open_settings_file')}>Open settings.json</button>{/if}
      <button class="btn pri" onclick={close}>Close</button>
    {:else if outcome || (plan && plan.done && (!setup || plan.installed))}
      <button class="btn pri" onclick={close}>Done</button>
    {:else if plan}
      <button class="btn" onclick={close} disabled={busy}>Cancel</button>
      {#if setup}
        <button class="btn pri" onclick={apply} disabled={busy}>{plan.done ? 'Update' : 'Set up'}</button>
      {:else}
        <button class="btn dan" onclick={apply} disabled={busy}>Remove</button>
      {/if}
    {/if}
  </footer>
</main>

<style>
  :global(html, body) {
    margin: 0;
    height: 100%;
    background: var(--bg);
    color: var(--text);
    font: 13px/1.45 var(--font-ui);
    color-scheme: var(--scheme);
  }
  main { height: 100vh; display: flex; flex-direction: column; }
  .body { flex: 1; overflow-y: auto; padding: 22px 22px 18px; display: flex; flex-direction: column; gap: 14px; }
  .hero { display: flex; gap: 14px; align-items: center; }
  .mark { width: 44px; height: 44px; flex: none; border-radius: 12px; display: grid; place-items: center; background: var(--glass); border: 1px solid var(--border); box-shadow: var(--edge); color: var(--accent); font-size: 22px; }
  .mark svg { width: 26px; height: 26px; }
  .mark.ok { color: var(--green); }
  .mark.bad { color: var(--red); font-weight: 700; }
  h1 { margin: 0; font-size: 18px; font-weight: 600; }
  .sub { color: var(--muted); margin: 2px 0 0; font-size: 12.5px; }
  .steps { display: flex; flex-direction: column; border: 1px solid var(--border); border-radius: 12px; background: var(--glass); box-shadow: var(--edge); }
  .step { display: flex; gap: 12px; padding: 10px 14px; align-items: flex-start; }
  .step + .step { border-top: 1px solid var(--line); }
  .ic { width: 22px; height: 22px; flex: none; border-radius: 50%; display: grid; place-items: center; font-size: 12px; background: var(--raised); color: var(--muted); }
  .ic.ok { background: color-mix(in srgb, var(--green) 18%, transparent); color: var(--green); }
  .ic.rm { background: color-mix(in srgb, var(--red) 16%, transparent); color: var(--red); }
  .t { font-size: 13.5px; font-weight: 600; }
  .d { color: var(--muted); font-size: 12px; }
  .body :global(.mono), .mono { font-family: var(--font-mono); font-size: 11.5px; overflow-wrap: anywhere; }
  details { border: 1px solid var(--border); border-radius: 10px; background: var(--side); }
  summary { padding: 8px 12px; cursor: pointer; color: var(--muted); font-size: 12.5px; list-style: none; display: flex; gap: 6px; border-radius: 10px; }
  summary::-webkit-details-marker { display: none; }
  summary::before { content: '▸'; }
  details[open] summary::before { content: '▾'; }
  summary:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  summary b { color: var(--text); font-weight: 600; margin-right: auto; }
  .n { font-family: var(--font-mono); font-size: 11.5px; }
  .a { color: var(--green); }
  .r { color: var(--red); }
  pre { margin: 0; padding: 6px 0 8px; max-height: 220px; overflow: auto; font: 11.5px/1.55 var(--font-mono); border-top: 1px solid var(--line); }
  pre span { display: block; padding: 0 12px; white-space: pre; color: var(--dim); }
  pre .a { color: var(--green); background: color-mix(in srgb, var(--green) 9%, transparent); }
  pre .r { color: var(--red); background: color-mix(in srgb, var(--red) 9%, transparent); }
  .note { display: flex; gap: 8px; padding: 9px 12px; border-radius: 10px; font-size: 12px; color: var(--muted); background: color-mix(in srgb, var(--accent) 7%, transparent); border: 1px solid color-mix(in srgb, var(--accent) 22%, transparent); }
  .note b { color: var(--text); font-weight: 600; }
  .chk { display: flex; gap: 10px; align-items: flex-start; font-size: 12.5px; cursor: pointer; }
  .chk input { margin: 2px 0 0; accent-color: var(--red); }
  footer { display: flex; justify-content: flex-end; gap: 8px; align-items: center; padding: 12px 22px; border-top: 1px solid var(--border); background: var(--side); }
  .link { margin-right: auto; background: none; border: 0; padding: 0; color: var(--muted); font: inherit; font-size: 12px; cursor: pointer; text-decoration: underline; text-underline-offset: 3px; text-decoration-color: var(--border); }
  .link:hover { color: var(--accent); }
  .btn { height: 32px; padding: 0 16px; border-radius: 8px; border: 1px solid var(--border); background: var(--hover); color: var(--text); font: inherit; font-size: 12.5px; cursor: pointer; }
  .btn:hover:not(:disabled) { border-color: var(--strong); }
  .btn:disabled { opacity: 0.5; cursor: default; }
  .btn.pri { background: var(--accent); border-color: var(--accent); color: var(--bg); font-weight: 600; }
  .btn.dan { background: var(--red); border-color: var(--red); color: var(--bg); font-weight: 600; }
  .btn:focus-visible, .link:focus-visible, .chk input:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
</style>
