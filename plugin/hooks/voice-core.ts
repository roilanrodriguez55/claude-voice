// Pure logic of the voice mod: no `$`, no I/O, so it can be tested alone.
import type { ModelItem, Phase, VoiceState } from '../types'

export type { ModelItem, Phase, VoiceState }

export type EngineEvent =
  | { type: 'state'; state: string }
  | { type: 'ready' }
  | { type: 'level'; v: number }
  | { type: 'user'; text: string }
  | { type: 'barge_in' }
  | { type: 'speech_done' }
  | { type: 'error'; message: string }
  | { type: 'download'; id: string; pct: number; mb_done: number; mb_total: number; mbps: number }
  | { type: 'download_done'; id: string; path: string }
  | { type: 'models'; data_dir: string; items: ModelItem[] }

export const INITIAL: VoiceState = {
  phase: 'off',
  level: 0,
  threshold: 0.05,
  lastUser: '',
  models: [],
  dl: null,
  error: '',
}

/** Engine stdout arrives in arbitrary chunks: returns the complete lines, keeps the tail. */
export function createLineBuffer() {
  let rest = ''
  return (chunk: string): string[] => {
    const parts = (rest + chunk).split('\n')
    rest = parts.pop() ?? ''
    return parts.map(l => l.trim()).filter(l => l !== '')
  }
}

const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === 'object' && v !== null

/** One engine line to an event; null when it is not JSON or has no known shape. */
export function parseEvent(line: string): EngineEvent | null {
  let v: unknown
  try {
    v = JSON.parse(line)
  } catch {
    return null
  }
  if (!isObj(v) || typeof v.type !== 'string') return null
  switch (v.type) {
    case 'state':
      return typeof v.state === 'string' ? { type: 'state', state: v.state } : null
    case 'ready':
    case 'barge_in':
    case 'speech_done':
      return { type: v.type }
    case 'level':
      return typeof v.v === 'number' ? { type: 'level', v: v.v } : null
    case 'user':
      return typeof v.text === 'string' ? { type: 'user', text: v.text } : null
    case 'error':
      return { type: 'error', message: String(v.message ?? 'error desconocido') }
    case 'download':
      return {
        type: 'download',
        id: String(v.id),
        pct: Number(v.pct) || 0,
        mb_done: Number(v.mb_done) || 0,
        mb_total: Number(v.mb_total) || 0,
        mbps: Number(v.mbps) || 0,
      }
    case 'download_done':
      return { type: 'download_done', id: String(v.id), path: String(v.path ?? '') }
    case 'models':
      return Array.isArray(v.items)
        ? { type: 'models', data_dir: String(v.data_dir ?? ''), items: v.items as ModelItem[] }
        : null
    default:
      return null
  }
}

const PHASES: Record<string, Phase> = {
  loading: 'loading',
  listening: 'listening',
  transcribing: 'transcribing',
  speaking: 'speaking',
  stopped: 'off',
}

export function reduce(s: VoiceState, e: EngineEvent): VoiceState {
  switch (e.type) {
    case 'state': {
      const phase = PHASES[e.state]
      return phase ? { ...s, phase, dl: null } : s
    }
    case 'ready':
      return s.phase === 'loading' ? { ...s, phase: 'listening' } : s
    case 'level':
      return { ...s, level: Math.min(1, Math.max(0, e.v)) }
    case 'user':
      return { ...s, lastUser: e.text }
    case 'error':
      return { ...s, error: e.message }
    case 'download':
      return {
        ...s,
        phase: 'downloading',
        dl: { id: e.id, pct: e.pct, mbps: e.mbps, mbDone: e.mb_done, mbTotal: e.mb_total },
      }
    default:
      return s
  }
}

export function statusText(s: VoiceState): string {
  switch (s.phase) {
    case 'off':
      return 'Voz: apagada'
    case 'choose':
      return 'Voz: faltan modelos'
    case 'downloading':
      return s.dl
        ? `Voz: descargando ${s.dl.id} ${Math.round(s.dl.pct)}%${s.dl.mbps ? ` (${s.dl.mbps.toFixed(1)} MB/s)` : ''}`
        : 'Voz: descargando'
    case 'loading':
      return 'Voz: cargando modelos'
    case 'listening':
      return 'Voz: escuchando'
    case 'transcribing':
      return 'Voz: transcribiendo'
    case 'speaking':
      return 'Voz: hablando'
  }
}

const DEFAULT_MB: Record<string, number> = { stt: 650, tts: 78, vad: 1 }

/** Size in MB; the default estimate when the engine did not give one. */
export const sizeMb = (i: ModelItem): number => i.size_mb ?? DEFAULT_MB[i.id] ?? 0

export const sizeText = (i: ModelItem): string => `${i.size_mb == null ? '~' : ''}${sizeMb(i)} MB`

/** Models still to download, in order, and their total size (approx when any size is estimated). */
export function missing(items: readonly ModelItem[]) {
  const todo = items.filter(i => !i.found)
  return {
    ids: todo.map(i => i.id),
    totalMb: Math.round(todo.reduce((n, i) => n + sizeMb(i), 0)),
    approx: todo.some(i => i.size_mb == null),
  }
}

export type VozArgs = { off: boolean; stt?: string; tts?: string; vad?: string; silence?: number }

/** `/voz`, `/voz off`, `/voz --stt DIR --tts DIR --vad FILE`, `/voz --silence MS`. shortcut: paths with spaces are not supported, quote support if asked. */
export function parseArgs(args: string): VozArgs {
  const t = args.trim().split(/\s+/).filter(Boolean)
  const out: VozArgs = { off: t[0] === 'off' }
  for (let i = 0; i < t.length; i++) {
    const k = t[i]
    const v = t[i + 1]
    if ((k === '--stt' || k === '--tts' || k === '--vad') && v) {
      out[k.slice(2) as 'stt' | 'tts' | 'vad'] = v
      i++
    } else if (k === '--silence' && Number.isFinite(Number(v))) {
      out.silence = Number(v)
      i++
    }
  }
  return out
}

/** Flags that pass custom model paths to the engine. */
export const modelFlags = (a: VozArgs): string[] =>
  (['stt', 'tts', 'vad'] as const).flatMap(k => (a[k] ? [`--${k}`, a[k] as string] : []))

/** Where to look for the engine, in order. */
export function engineCandidates(
  env: string | undefined,
  path: string | undefined,
  root: string | undefined,
  home?: string,
): string[] {
  return [
    ...(env ? [env] : []),
    ...(path ?? '').split(':').filter(Boolean).map(d => `${d}/claude-voice-engine`),
    // `cargo install` puts the binary in ~/.cargo/bin, which a GUI-launched PATH may lack
    ...(home ? [`${home}/.cargo/bin/claude-voice-engine`, `${home}/.local/bin/claude-voice-engine`] : []),
    ...(root
      ? ['release', 'debug'].map(p => `${root}/../engine/target/${p}/claude-voice-engine`)
      : []),
  ]
}

export const clampThreshold = (v: number): number => Math.min(1, Math.max(0, Math.round(v * 100) / 100))

/** Level bar; `mark` (0..1) puts a │ where the threshold is, so the gate line is visible. */
export const levelBar = (v: number, width = 20, mark?: number): string => {
  const n = Math.round(Math.min(1, Math.max(0, v)) * width)
  const bar = ('█'.repeat(n) + '░'.repeat(width - n)).split('')
  if (mark !== undefined) bar[Math.min(width - 1, Math.round(Math.min(1, Math.max(0, mark)) * width))] = '│'
  return bar.join('')
}

/** Threshold just above the loudest background level heard while calibrating. */
export const calibratedThreshold = (noiseMax: number): number => clampThreshold(noiseMax * 1.5 + 0.02)

/** Full name the model calls: the tool `say` registered by this mod. */
export const SAY = 'mcp__voice-chat__say'

export const VOZ_PROMPT =
  `La conversacion es por voz. Al final de CADA respuesta llama a la herramienta ${SAY} con un resumen hablado de 1 o 2 frases en español, sin codigo, rutas ni markdown. No repitas ese resumen en el texto de la respuesta.`
