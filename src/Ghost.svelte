<script lang="ts">
  // The snap point's placeholder (src-tauri/src/app/ghost.rs): the pill's
  // outline, lit when a drop would snap here.
  import { emit, listen } from '@tauri-apps/api/event'
  import { onMount } from 'svelte'

  let near = $state(false)
  onMount(() => {
    const unlisten = listen<boolean>('ghost', (e) => (near = e.payload))
    // Made at the press: Rust tells again whether it is lit, now that this listens.
    unlisten.then(() => emit('ghost-ready'))
    return () => unlisten.then((f) => f())
  })
</script>

<div class="ghost" class:near></div>

<style>
  :global(html, body) {
    margin: 0;
    height: 100%;
    background: transparent;
    overflow: hidden;
  }
  .ghost {
    position: fixed;
    inset: 1px;
    box-sizing: border-box;
    border: 1.5px dashed color-mix(in srgb, var(--text) 35%, transparent);
    border-radius: 16px;
    background: color-mix(in srgb, var(--accent) 4%, transparent);
    transition:
      border-color 0.12s,
      background 0.12s;
  }
  .near {
    border-style: solid;
    border-color: var(--accent);
    background: color-mix(in srgb, var(--accent) 16%, transparent);
  }
</style>
