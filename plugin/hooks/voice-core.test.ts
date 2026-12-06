import { expect, test } from 'claude-code/testing'

import {
  INITIAL, SAY, VOZ_PROMPT, calibratedThreshold, levelBar, createLineBuffer, engineCandidates, missing, parseArgs, parseEvent, reduce, sizeText, statusText,
} from './voice-core'
import type { VoiceState } from './voice-core'

test('VOZ_PROMPT names the say tool and no longer uses the voz tag', async () => {
  expect(VOZ_PROMPT).toContain(SAY)
  expect(VOZ_PROMPT).not.toContain('<voz>')
})

test('line buffer joins split chunks and returns several lines', async () => {
  const push = createLineBuffer()
  expect(push('{"a":1}\n{"b"')).toEqual(['{"a":1}'])
  expect(push(':2}\n\n{"c":3}\n')).toEqual(['{"b":2}', '{"c":3}'])
  expect(push('media')).toEqual([])
})

test('parseEvent validates shapes', async () => {
  expect(parseEvent('{"type":"user","text":"hola"}')).toEqual({ type: 'user', text: 'hola' })
  expect(parseEvent('{"type":"level","v":"x"}')).toBeNull()
  expect(parseEvent('no json')).toBeNull()
  expect(parseEvent('{"type":"raro"}')).toBeNull()
})

test('reduce and statusText follow engine events', async () => {
  let s: VoiceState = { ...INITIAL, phase: 'loading' }
  s = reduce(s, { type: 'ready' })
  expect(statusText(s)).toBe('Voz: escuchando')
  s = reduce(s, { type: 'state', state: 'transcribing' })
  expect(statusText(s)).toBe('Voz: transcribiendo')
  s = reduce(s, { type: 'level', v: 3 })
  expect(s.level).toBe(1)
  s = reduce(s, { type: 'download', id: 'stt', pct: 41.6, mb_done: 1, mb_total: 2, mbps: 0 })
  expect(statusText(s)).toBe('Voz: descargando stt 42%')
})

test('missing sums what is left to download', async () => {
  const item = (id: string, found: boolean, size_mb: number | null) => ({ id, name: id, path: null, found, size_mb, source: null })
  expect(missing([item('stt', false, 650), item('tts', true, 100), item('vad', false, 2)])).toEqual({
    ids: ['stt', 'vad'],
    totalMb: 652,
    approx: false,
  })
})

test('missing estimates a null size with the default and marks it approx', async () => {
  const item = (id: string, size_mb: number | null) => ({ id, name: id, path: null, found: false, size_mb, source: null })
  expect(missing([item('stt', null), item('tts', null)])).toEqual({ ids: ['stt', 'tts'], totalMb: 728, approx: true })
  expect(missing([item('vad', null)]).totalMb).toBe(1)
  expect(sizeText(item('tts', null))).toBe('~78 MB')
  expect(sizeText(item('tts', 80))).toBe('80 MB')
})

test('parseArgs and engineCandidates', async () => {
  expect(parseArgs('')).toEqual({ off: false })
  expect(parseArgs(' off ')).toEqual({ off: true })
  expect(parseArgs('--stt /a --vad /b.onnx')).toEqual({ off: false, stt: '/a', vad: '/b.onnx' })
  expect(parseArgs('--silence 800')).toEqual({ off: false, silence: 800 })
  expect(engineCandidates('/e', '/x:/y', '/r', '/h')).toEqual([
    '/e',
    '/x/claude-voice-engine',
    '/y/claude-voice-engine',
    '/h/.cargo/bin/claude-voice-engine',
    '/h/.local/bin/claude-voice-engine',
    '/r/../engine/target/release/claude-voice-engine',
    '/r/../engine/target/debug/claude-voice-engine',
  ])
})

test('calibratedThreshold sits above the noise and levelBar marks the threshold', async () => {
  expect(calibratedThreshold(0)).toBe(0.02)
  expect(calibratedThreshold(0.1)).toBe(0.17)
  expect(calibratedThreshold(1)).toBe(1)
  expect(levelBar(0, 10, 0.5)).toBe('░░░░░│░░░░')
})
