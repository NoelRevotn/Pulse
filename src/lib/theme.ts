// The theme's colors, chosen in Rust (src-tauri/src/theme.rs): dark, or with
// System the system's mode. Until they arrive, tokens.css holds the dark ones.
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

type Theme = { name: string; scheme: 'dark' | 'light'; colors: Record<string, string> }

function apply(t: Theme) {
  const root = document.documentElement.style
  for (const [k, v] of Object.entries(t.colors)) root.setProperty(`--${k}`, v)
  root.setProperty('--scheme', t.scheme)
  // The sessions' identity colors: darker on a light background, to stay readable.
  root.setProperty('--id-l', t.scheme === 'light' ? '40%' : '68%')
}

/** For the life of the window. */
export function followTheme() {
  listen<Theme>('theme', (e) => apply(e.payload)).then(() => invoke<Theme>('get_theme').then(apply))
}
