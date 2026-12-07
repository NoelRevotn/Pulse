// The user's settings (~/.pulse/settings.json, see src-tauri/src/settings.rs),
// shared by the bar and Details and kept in step by the "settings" event.
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

export type Sound = 'chord' | 'soft' | 'low' | 'off'
export type Settings = {
  theme: 'dark' | 'system'
  cost: 'limit_pct' | 'usd' | 'hidden'
  text_size: 'small' | 'normal' | 'large'
  card_layout: 'sections' | 'bars' | 'tiles_first'
  card_unfold: 'morph' | 'cascade'
  alerts: { waiting: boolean; done: boolean; over: boolean }
  sound: Sound
  ctx_warn: number
  ctx_high: number
  limit_warn: number
  limit_high: number
  close_after_s: number
  inactive_after_min: number
  shortcut: string
}

const MAC = navigator.userAgent.includes('Mac')

/** Until Rust answers: the same defaults as there. */
export const settings: Settings = $state({
  theme: 'dark',
  cost: 'limit_pct',
  text_size: 'normal',
  card_layout: 'sections',
  card_unfold: 'morph',
  alerts: { waiting: true, done: true, over: true },
  sound: 'chord',
  ctx_warn: 60,
  ctx_high: 85,
  limit_warn: 70,
  limit_high: 90,
  close_after_s: 10,
  inactive_after_min: 15,
  shortcut: MAC ? 'Cmd+Alt+P' : 'Ctrl+Alt+P',
})

/** Text size as a scale on the bar's and Details' font sizes. */
export const ZOOM: Record<Settings['text_size'], number> = { small: 0.92, normal: 1, large: 1.12 }

/** Loads them and follows changes; returns the unlisten. */
export function followSettings() {
  const unlisten = listen<Settings>('settings', (e) => Object.assign(settings, e.payload))
  unlisten.then(() => invoke<Settings>('get_settings')).then((s) => Object.assign(settings, s))
  return () => unlisten.then((f) => f())
}

/** Saves a change. Rejects with the reason when Rust refuses it (a taken shortcut). */
export async function change(patch: Partial<Settings>) {
  const next = { ...$state.snapshot(settings), ...patch }
  Object.assign(settings, await invoke<Settings>('set_settings', { settings: next }))
}

/** "Ctrl+Alt+KeyP" → "Ctrl+Alt+P", with Mac symbols on a Mac. */
export function shortcutLabel(text: string) {
  const parts = text.split('+').map((p) => p.replace(/^Key|^Digit/, ''))
  if (!MAC) return parts.join('+')
  const sym: Record<string, string> = { Cmd: '⌘', Super: '⌘', Alt: '⌥', Ctrl: '⌃', Shift: '⇧' }
  return parts.map((p) => sym[p] ?? p).join('')
}
