<script lang="ts">
  // The snap point's placeholder (src-tauri/src/app/ghost.rs): the pill's
  // outline, lit when a drop would snap here.
  import { listen } from '@tauri-apps/api/event'
  import { onMount } from 'svelte'

  let near = $state(false)
  onMount(() => {
    const unlisten = listen<boolean>('ghost', (e) => (near = e.payload))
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
    border: 1.5px dashed rgba(230, 237, 245, 0.35);
    border-radius: 16px;
    background: rgba(34, 211, 238, 0.04);
    transition:
      border-color 0.12s,
      background 0.12s;
  }
  .near {
    border-style: solid;
    border-color: #22d3ee;
    background: rgba(34, 211, 238, 0.16);
  }
</style>
