<script lang="ts" generics="T extends string | number">
  // A segmented choice: the cyan highlight slides to the picked option.
  let {
    options,
    value,
    label,
    onpick,
  }: { options: [T, string][]; value: T; label: string; onpick: (v: T) => void } = $props()

  let box: HTMLElement
  let hl = $state({ x: 0, w: 0 })
  $effect(() => {
    void value
    const on = box.querySelector<HTMLElement>('[aria-checked="true"]')
    if (on) hl = { x: on.offsetLeft, w: on.offsetWidth }
  })
</script>

<!-- Arrow keys move the choice, as in a radio group; only the picked one is a tab stop. -->
<div
  class="seg"
  role="radiogroup"
  aria-label={label}
  tabindex="-1"
  bind:this={box}
  onkeydown={(e) => {
    const by = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 0
    if (!by) return
    e.preventDefault()
    const i = options.findIndex(([v]) => v === value)
    onpick(options[(i + by + options.length) % options.length][0])
    requestAnimationFrame(() => box?.querySelector<HTMLElement>('[aria-checked="true"]')?.focus())
  }}
>
  <span class="hl" style:transform="translateX({hl.x}px)" style:width="{hl.w}px" class:ready={hl.w > 0}></span>
  {#each options as [v, text] (v)}
    <button role="radio" aria-checked={v === value} tabindex={v === value ? 0 : -1} onclick={() => onpick(v)}
      >{text}</button
    >
  {/each}
</div>

<style>
  .seg {
    position: relative;
    display: flex;
    flex: none;
    padding: 2px;
    border: 1px solid var(--border);
    border-radius: 8px;
  }
  .hl {
    position: absolute;
    top: 2px;
    bottom: 2px;
    left: 0;
    border-radius: 6px;
    background: color-mix(in srgb, var(--accent) 13%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 33%, transparent);
  }
  .hl.ready {
    transition:
      transform 0.25s cubic-bezier(0.2, 0.7, 0.2, 1),
      width 0.25s cubic-bezier(0.2, 0.7, 0.2, 1);
  }
  button {
    position: relative;
    padding: 3px 10px;
    border: 0;
    background: none;
    color: var(--muted);
    font: 500 12.5px Inter, sans-serif;
    cursor: pointer;
    transition: color 0.2s;
  }
  button:hover {
    color: var(--text);
  }
  button[aria-checked='true'] {
    color: var(--accent);
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
    border-radius: 6px;
  }
  @media (prefers-reduced-motion: reduce) {
    .hl.ready {
      transition: none;
    }
  }
</style>
