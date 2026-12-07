// Alert sounds, made on the spot (no audio files). Each event has its own
// shape: a wait rises, done falls and resolves, a threshold repeats.
import type { Sound } from './settings.svelte'

export type AlertKind = 'waiting' | 'done' | 'over'
type Note = [hz: number, at: number, dur: number, gain: number]
const SOUNDS: Record<Exclude<Sound, 'off'>, Record<AlertKind, Note[]>> = {
  chord: {
    waiting: [[523, 0, 0.7, 0.06], [659, 0.07, 0.7, 0.06], [784, 0.14, 0.75, 0.06]],
    done: [[784, 0, 0.7, 0.06], [659, 0.07, 0.7, 0.06], [523, 0.14, 0.8, 0.065]],
    over: [[440, 0, 0.5, 0.07], [466, 0, 0.5, 0.05], [440, 0.2, 0.5, 0.07], [466, 0.2, 0.5, 0.05]],
  },
  soft: {
    waiting: [[660, 0, 0.26, 0.12], [880, 0.13, 0.26, 0.12]],
    done: [[784, 0, 0.26, 0.12], [523, 0.14, 0.26, 0.12]],
    over: [[440, 0, 0.26, 0.12], [440, 0.18, 0.26, 0.12]],
  },
  low: {
    waiting: [[440, 0, 0.26, 0.12], [587, 0.14, 0.26, 0.12]],
    done: [[523, 0, 0.26, 0.12], [349, 0.15, 0.26, 0.12]],
    over: [[294, 0, 0.26, 0.12], [294, 0.2, 0.26, 0.12]],
  },
}

let audio: AudioContext | undefined
export function chime(sound: Sound, kind: AlertKind) {
  if (sound === 'off') return
  audio ??= new AudioContext()
  // Suspended (after sleep or a device change): notes would play silently.
  if (audio.state === 'suspended') audio.resume()
  const t0 = audio.currentTime + 0.03
  for (const [hz, at, dur, gain] of SOUNDS[sound][kind]) {
    const o = audio.createOscillator()
    const g = audio.createGain()
    const t = t0 + at
    o.frequency.value = hz
    g.gain.setValueAtTime(0, t)
    g.gain.linearRampToValueAtTime(gain, t + 0.012)
    g.gain.exponentialRampToValueAtTime(0.0001, t + dur)
    o.connect(g).connect(audio.destination)
    o.start(t)
    o.stop(t + dur + 0.05)
  }
}
