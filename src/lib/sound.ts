// Alert sounds, made on the spot (no audio files). Each event has its own
// shape: a wait rises, done falls and resolves, a threshold repeats; the
// bar opening is a quick rising pair, the last session ending a soft fall.
import type { Sound } from './settings.svelte'

export type AlertKind = 'waiting' | 'done' | 'over'
export type Chime = AlertKind | 'open' | 'ended'
type Note = [hz: number, at: number, dur: number, gain: number]
const SOUNDS: Record<Exclude<Sound, 'off'>, Record<Chime, Note[]>> = {
  chord: {
    waiting: [[523, 0, 0.7, 0.06], [659, 0.07, 0.7, 0.06], [784, 0.14, 0.75, 0.06]],
    done: [[784, 0, 0.7, 0.06], [659, 0.07, 0.7, 0.06], [523, 0.14, 0.8, 0.065]],
    over: [[440, 0, 0.5, 0.07], [466, 0, 0.5, 0.05], [440, 0.2, 0.5, 0.07], [466, 0.2, 0.5, 0.05]],
    open: [[659, 0, 0.45, 0.045], [988, 0.09, 0.55, 0.045]],
    ended: [[659, 0, 0.5, 0.045], [440, 0.12, 0.7, 0.045]],
  },
  soft: {
    waiting: [[660, 0, 0.26, 0.12], [880, 0.13, 0.26, 0.12]],
    done: [[784, 0, 0.26, 0.12], [523, 0.14, 0.26, 0.12]],
    over: [[440, 0, 0.26, 0.12], [440, 0.18, 0.26, 0.12]],
    open: [[784, 0, 0.18, 0.08], [1047, 0.1, 0.22, 0.08]],
    ended: [[784, 0, 0.2, 0.08], [587, 0.12, 0.28, 0.08]],
  },
  low: {
    waiting: [[440, 0, 0.26, 0.12], [587, 0.14, 0.26, 0.12]],
    done: [[523, 0, 0.26, 0.12], [349, 0.15, 0.26, 0.12]],
    over: [[294, 0, 0.26, 0.12], [294, 0.2, 0.26, 0.12]],
    open: [[392, 0, 0.18, 0.08], [523, 0.1, 0.22, 0.08]],
    ended: [[392, 0, 0.2, 0.08], [294, 0.12, 0.28, 0.08]],
  },
}

let audio: AudioContext | undefined
export function chime(sound: Sound, kind: Chime) {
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
