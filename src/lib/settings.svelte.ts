// The user's settings (~/.pulse/settings.json, see src-tauri/src/settings.rs),
// shared by the bar and Details and kept in step by the "settings" event.
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

export type Sound = 'chord' | 'soft' | 'low' | 'off'
export type Settings = {
  theme: 'dark' | 'light' | 'system'
  font: 'inter' | 'geist' | 'plex' | 'system'
  cost: 'limit_pct' | 'usd' | 'hidden'
  text_size: 'small' | 'normal' | 'large'
  card_layout: 'sections' | 'bars' | 'tiles_first'
  card_unfold: 'morph' | 'cascade'
  alerts: { waiting: boolean; done: boolean; over: boolean }
  sound: Sound
  presence_sound: boolean
  ctx_warn: number
  ctx_high: number
  limit_warn: number
  limit_high: number
  close_after_s: number
  inactive_after_min: number
  shortcut: string
  low_end: boolean
}

const MAC = navigator.userAgent.includes('Mac')
/** Opens the settings from any app: SETTINGS_SHORTCUT in src-tauri/src/settings.rs. */
export const SETTINGS_SHORTCUT = MAC ? 'Cmd+Alt+Shift+P' : 'Ctrl+Alt+Shift+P'

/** Until Rust answers: the same defaults as there. */
export const settings: Settings = $state({
  theme: 'dark',
  font: 'inter',
  cost: 'limit_pct',
  text_size: 'normal',
  card_layout: 'sections',
  card_unfold: 'morph',
  alerts: { waiting: true, done: true, over: true },
  sound: 'chord',
  presence_sound: true,
  ctx_warn: 60,
  ctx_high: 85,
  limit_warn: 70,
  limit_high: 90,
  close_after_s: 10,
  inactive_after_min: 15,
  shortcut: MAC ? 'Cmd+Alt+P' : 'Ctrl+Alt+P',
  low_end: false,
})

/** Text size as a scale on the bar's and Details' font sizes. */
export const ZOOM: Record<Settings['text_size'], number> = { small: 0.92, normal: 1, large: 1.12 }

/** Text and number fonts per choice; all bundled but the system's. */
const FONTS: Record<Settings['font'], [string, string]> = {
  inter: ['Inter', "'JetBrains Mono'"],
  geist: ["'Geist Sans'", "'Geist Mono'"],
  plex: ["'IBM Plex Sans'", "'IBM Plex Mono'"],
  system: ["'Segoe UI Variable Text', 'Segoe UI', -apple-system, system-ui", "'Cascadia Code', 'SF Mono', Menlo, Consolas"],
}
function update(s: Settings) {
  Object.assign(settings, s)
  const [ui, mono] = FONTS[settings.font] ?? FONTS.inter
  document.documentElement.style.setProperty('--font-ui', `${ui}, sans-serif`)
  document.documentElement.style.setProperty('--font-mono', `${mono}, monospace`)
}

let markLoaded: () => void
/** Resolves once Rust's settings are in, not the defaults above. */
export const loaded = new Promise<void>((r) => (markLoaded = r))

/** Loads them and follows changes; returns the unlisten. */
export function followSettings() {
  const unlisten = listen<Settings>('settings', (e) => update(e.payload))
  unlisten
    .then(() => invoke<Settings>('get_settings'))
    .then(update)
    .then(() => markLoaded())
  return () => unlisten.then((f) => f())
}

/** Saves a change. Rejects with the reason when Rust refuses it (a taken shortcut). */
export async function change(patch: Partial<Settings>) {
  const next = { ...$state.snapshot(settings), ...patch }
  update(await invoke<Settings>('set_settings', { settings: next }))
}

/** "Ctrl+Alt+KeyP" → "Ctrl+Alt+P", with Mac symbols on a Mac. */
export function shortcutLabel(text: string) {
  const parts = text.split('+').map((p) => p.replace(/^Key|^Digit/, ''))
  if (!MAC) return parts.join('+')
  const sym: Record<string, string> = { Cmd: '⌘', Super: '⌘', Alt: '⌥', Ctrl: '⌃', Shift: '⇧' }
  return parts.map((p) => sym[p] ?? p).join('')
}
