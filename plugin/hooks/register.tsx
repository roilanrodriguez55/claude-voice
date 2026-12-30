import { atom, read, update } from 'claude-code'
import type { EngineInterface, Register } from 'claude-code'

import {
  INITIAL,
  SAY,
  calibratedThreshold,
  VOZ_PROMPT,
  clampThreshold,
  createLineBuffer,
  engineCandidates,
  levelBar,
  missing,
  modelFlags,
  parseArgs,
  parseEvent,
  reduce,
  sizeText,
  statusText,
} from './voice-core'
import type { EngineEvent, VoiceState, VozArgs } from './voice-core'

type $ = EngineInterface

// Registered by /voz only, so the model never sees it while voice was never turned on.
const SAY_TOOL = {
  name: 'say',
  description:
    'SOLO para una conversacion de voz activa (/voz): habla en voz alta un resumen de 1 o 2 frases en español, sin codigo ni rutas. Si la voz no esta activa no la llames, aunque aparezca disponible.',
  inputSchema: {
    type: 'object',
    properties: { text: { type: 'string', description: 'Resumen hablado de 1 o 2 frases en español' } },
    required: ['text'],
  },
  isDeferred: false,
}

const PANE = 'voz'
const ui = atom({ plugin: 'voice-chat', key: 'ui' } as const, INITIAL)

// shortcut: one voice session per process, state lives at module level.
let cur: VoiceState = INITIAL
let engine = ''
let socket = ''
let serving: ReturnType<$['process']['spawn']> | null = null
let exited: Promise<void> = Promise.resolve() // settles when the serve loop ends
let dl: ReturnType<$['process']['spawn']> | null = null // model download in progress
let mainTurn: string | undefined
let flags: string[] = []
let lastArgs: VozArgs = { off: false }
let isActive = false // serve child alive: speak, compose and events apply
let spoke = false // the main turn called say
let silenceMs = 500 // quiet time that ends a phrase; kept outside the state, like lastArgs
let noiseMax: number | null = null // loudest level heard while calibrating, null when not calibrating

function set($: $, next: VoiceState) {
  cur = next
  $.ui.status(cur.phase === 'off' ? undefined : statusText(cur))
  void update($, ui, () => cur)
}

const errText = (err: unknown) => (err instanceof Error ? err.message : String(err))

function fail($: $, message: string) {
  $.ui.toast(`Voz: ${message}`, { timeoutMs: 8000 })
  set($, { ...INITIAL, threshold: cur.threshold, error: message })
}

async function send($: $, msg: object) {
  const r = await $.process.run([engine, 'send', JSON.stringify(msg), '--socket', socket])
  let reply: { ok?: boolean; error?: string } | null = null
  try {
    reply = JSON.parse(r.stdout.trim().split('\n').pop() ?? '')
  } catch {}
  if (r.exitCode !== 0 || reply?.ok === false) {
    throw new Error(reply?.error ?? (r.stderr.trim() || `send fallo (codigo ${r.exitCode})`))
  }
}

async function findEngine($: $): Promise<string | null> {
  const list = engineCandidates(
    await $.env.get('CLAUDE_VOICE_ENGINE'),
    await $.env.get('PATH'),
    $.plugin.root, // CLAUDE_PLUGIN_ROOT is not in the mod's own env, only in hookEnv
    await $.env.get('HOME'),
  )
  for (const p of list) if (await $.fs.exists(p)) return p
  return null
}

async function stop($: $) {
  const wasActive = isActive
  isActive = false
  void dl?.return({ code: null, signal: null })
  dl = null
  if (wasActive) {
    await send($, { cmd: 'shutdown' }).catch(() => {})
    await Promise.race([exited, $.clock.sleep(3000)])
  }
  void serving?.return({ code: null, signal: null })
  serving = null
  set($, { ...INITIAL, threshold: cur.threshold })
  void $.ui.close({ id: PANE }).catch(() => {})
}

async function status($: $) {
  const r = await $.process.run([engine, 'models', 'status', '--json', ...flags])
  const ev = parseEvent(r.stdout.trim().split('\n').pop() ?? '')
  if (r.exitCode !== 0 || ev?.type !== 'models') throw new Error(r.stderr.trim() || 'models status fallo')
  return ev.items
}

/** Threshold and pause survive between sessions in the plugin's own store. */
const save = ($: $) => $.store.set('settings', { threshold: cur.threshold, silence: silenceMs }).catch(() => {})

async function start($: $, args: VozArgs) {
  lastArgs = args
  const saved = (await $.store.get('settings').catch(() => undefined)) as { threshold?: number; silence?: number } | undefined
  if (typeof saved?.threshold === 'number') cur = { ...cur, threshold: clampThreshold(saved.threshold) }
  if (typeof saved?.silence === 'number') silenceMs = Math.min(5000, Math.max(100, saved.silence))
  if (args.silence) silenceMs = Math.min(5000, Math.max(100, args.silence))
  flags = modelFlags(args)
  set($, { ...INITIAL, threshold: cur.threshold, phase: 'loading' })
  const items = await status($)
  if (cur.phase !== 'loading') return // /voz off pulsado mientras se consultaban los modelos
  if (missing(items).ids.length > 0) {
    set($, { ...cur, phase: 'choose', models: items })
    await $.ui.open({ id: PANE, title: 'Voz' })
    return
  }
  const path = (id: string) => items.find(i => i.id === id)?.path ?? ''
  const sock = `${(await $.env.get('XDG_RUNTIME_DIR')) ?? '/tmp'}/claude-voice-${await $.session.id()}.sock`
  socket = sock
  const argv = [
    engine, 'serve', '--socket', sock,
    '--stt', path('stt'), '--tts', path('tts'), '--vad', path('vad'),
    '--threshold', String(cur.threshold),
    '--silence', String(silenceMs),
  ]
  isActive = true
  set($, { ...cur, models: items, phase: 'loading' })
  void $.ui.open({ id: PANE, title: 'Voz' })
  exited = run($, argv)
}

async function run($: $, argv: string[]) {
  const lines = createLineBuffer()
  const child = $.process.spawn({ argv })
  serving = child
  let code: number | null = null
  try {
    for (;;) {
      const n = await child.next()
      if (n.done) {
        code = n.value.code
        break
      }
      if (n.value.stream === 'stderr') continue
      for (const line of lines(n.value.text)) {
        const ev = parseEvent(line)
        if (ev) await onEvent($, ev).catch(err => $.ui.toast(`Voz: ${errText(err)}`, { timeoutMs: 8000 }))
      }
    }
  } catch (err) {
    code = -1
    $.ui.log(String(err), { to: 'debug' })
  }
  if (isActive) {
    isActive = false
    await send($, { cmd: 'shutdown' }).catch(() => {})
    void serving?.return({ code: null, signal: null })
    serving = null
    const reason = cur.error ? `${cur.error} (codigo ${code})` : `el motor termino inesperadamente (codigo ${code})`
    fail($, reason)
  }
}

async function onEvent($: $, ev: EngineEvent) {
  if (ev.type === 'level' && noiseMax !== null) noiseMax = Math.max(noiseMax, ev.v)
  set($, reduce(cur, ev))
  if (ev.type === 'error') $.ui.toast(`Voz: ${ev.message}`, { timeoutMs: 8000 })
  if (ev.type === 'barge_in' && mainTurn) await $.turn.abort({ turnId: mainTurn })
  if (ev.type === 'user' && ev.text.trim()) {
    if (mainTurn) await $.turn.abort({ turnId: mainTurn }).catch(() => {})
    await $.prompt.submit({ text: ev.text, asUser: true })
  }
}

async function download($: $) {
  if (dl) return // ya descargando: la segunda pulsacion no hace nada
  const ids = missing(cur.models).ids
  set($, { ...cur, phase: 'downloading' })
  for (const id of ids) {
    const lines = createLineBuffer()
    let ok = false
    let errMsg = ''
    const job = $.process.spawn({ argv: [engine, 'models', 'download', id] })
    dl = job
    for await (const { stream, text } of job) {
      if (stream === 'stderr') continue
      for (const line of lines(text)) {
        const ev = parseEvent(line)
        if (ev?.type === 'download') set($, reduce(cur, ev))
        if (ev?.type === 'download_done') ok = true
        if (ev?.type === 'error') errMsg = ev.message
      }
    }
    if (dl !== job || cur.phase !== 'downloading') return // cancelada con stop()
    dl = null
    if (!ok) return fail($, `descarga de ${id} fallida: ${errMsg || 'sin detalle'}`)
  }
  await start($, lastArgs)
}


export const register: Register = on => {
  on('session.start', async ($, e, next) => {
    await $.command.register({
      name: 'voz',
      description: 'Conversacion de voz con Claude (/voz off apaga)',
      argumentHint: '[off] [--stt DIR --tts DIR --vad FILE]',
    })
    return next(e)
  })

  // tool.call answers before the permission check: speaking is harmless and a dialog per turn would break the voice flow.
  on('tool.call', { tool: SAY }, async ($, e) => {
    spoke = true
    if (!isActive) return { result: 'La voz esta apagada, no se hablo nada. No vuelvas a llamar say.' }
    try {
      await send($, { cmd: 'speak', text: String(e.text ?? '') })
      return { result: 'ok' }
    } catch (err) {
      $.ui.toast(`Voz: ${errText(err)}`)
      return { result: `No se pudo hablar: ${errText(err)}` }
    }
  }).catch(() => ({ result: 'No se pudo hablar.' }))

  on('command.run', { command: 'voz' }, async ($, e) => {
    const args = parseArgs(e.args)
    if (args.off) {
      await stop($)
      return { text: 'Voz apagada.' }
    }
    if (cur.phase !== 'off') {
      $.ui.toast('Voz: ya esta en curso', { timeoutMs: 8000 })
      return { text: 'La voz ya esta en curso. /voz off la apaga.' }
    }
    const found = await findEngine($)
    if (!found) {
      $.ui.toast('Voz: no encuentro claude-voice-engine', { timeoutMs: 8000 })
      return {
        text: 'No encuentro el motor claude-voice-engine. Compilalo con: cd engine && cargo build --release (o define CLAUDE_VOICE_ENGINE).',
      }
    }
    engine = found
    await $.tool.register(SAY_TOOL)
    start($, args).catch(err => fail($, errText(err)))
    return { text: 'Voz: activando...' }
  })

  on('turn.start', ($, e, next) => {
    if (e.agentId === undefined) {
      mainTurn = e.turnId
      spoke = false
    }
    return next(e)
  })

  on('turn.complete', async ($, e, next) => {
    if (e.agentId !== undefined) return next(e)
    if (mainTurn === e.turnId) mainTurn = undefined
    if (isActive && !spoke && !e.isAborted) $.ui.toast('Voz: Claude no llamo a say; no hay resumen hablado', { timeoutMs: 8000 })
    return next(e)
  })

  on('prompt.compose', async ($, e, next) => {
    const r = await next(e)
    if (!isActive) return r
    return {
      ...r,
      sections: [...r.sections, { id: 'claude-voice:voz', text: VOZ_PROMPT, scope: 'session' as const }],
    }
  })

  on('session.end', async ($, e, next) => {
    await stop($)
    return next(e)
  })

  on('ui.render', { component: 'AbovePrompt' }, async ($, e, next) => {
    const s = await read($, ui)
    if (s.phase === 'off' || e.props.hasSurvey) return next(e)
    const { Box, Text } = $.ui.resolve(e)
    const live = s.phase === 'listening' || s.phase === 'transcribing' || s.phase === 'speaking'
    return (
      <Box>
        <Text dimColor>
          {live ? '● Micro abierto · ' : 'Voz · '}
          {statusText(s).replace('Voz: ', '')}
        </Text>
      </Box>
    )
  })

  on('ui.render', { component: 'Pane', requestId: PANE }, async ($, e) => {
    const s = await read($, ui)
    const { Box, Text, Button } = $.ui.resolve(e)
    const bump = async (d: number) => {
      const v = clampThreshold(cur.threshold + d)
      set($, { ...cur, threshold: v })
      void save($)
      if (isActive) await send($, { cmd: 'set_threshold', v }).catch(() => {})
    }
    const bumpSilence = async (d: number) => {
      silenceMs = Math.min(5000, Math.max(100, silenceMs + d))
      set($, { ...cur }) // redraw the panel
      void save($)
      if (isActive) await send($, { cmd: 'set_silence', v: silenceMs }).catch(() => {})
    }
    const calibrate = async () => {
      $.ui.toast('Calibrando: quedate en silencio 2 segundos', { timeoutMs: 2500 })
      noiseMax = 0
      await $.clock.sleep(2000)
      const v = calibratedThreshold(noiseMax ?? 0)
      noiseMax = null
      set($, { ...cur, threshold: v })
      void save($)
      if (isActive) await send($, { cmd: 'set_threshold', v }).catch(() => {})
    }
    const todo = missing(s.models)
    return (
      <Box flexDirection="column">
        <Text>{statusText(s)}</Text>
        {s.error !== '' && <Text color="red">Error: {s.error}</Text>}
        {s.models.map(m => (
          <Text dimColor={m.found}>
            {m.name}  {sizeText(m)}  {m.found ? `ok (${m.source ?? '?'})` : 'falta'}
          </Text>
        ))}
        {s.phase === 'choose' && (
          <Box flexDirection="column">
            <Button
              key="download"
              label={`Descargar lo que falta (${todo.approx ? '~' : ''}${todo.totalMb} MB en total)`}
              onPress={() => download($).catch(err => fail($, errText(err)))}
            />
            <Button
              key="path"
              label="Usar otra ruta"
              onPress={() => $.ui.toast('Escribe: /voz --stt DIR --tts DIR --vad FILE', { timeoutMs: 10000 })}
            />
            <Button key="cancel" label="Cancelar" onPress={() => stop($)} />
          </Box>
        )}
        {s.phase === 'downloading' && s.dl && (
          <Text>
            {s.dl.id}: {Math.round(s.dl.pct)}% ({s.dl.mbDone.toFixed(0)}/{s.dl.mbTotal.toFixed(0)} MB, {s.dl.mbps.toFixed(1)} MB/s)
          </Text>
        )}
        {s.phase === 'downloading' && <Button key="cancel-dl" label="Cancelar descarga" onPress={() => stop($)} />}
        {isActive && (
          <Box flexDirection="column">
            <Text>Nivel {levelBar(s.level, 20, s.threshold)} {s.level.toFixed(2)}</Text>
            <Box>
              <Button key="down" label="-" onPress={() => bump(-0.01)} />
              <Text> umbral {s.threshold.toFixed(2)} </Text>
              <Button key="up" label="+" onPress={() => bump(0.01)} />
              <Text> </Text>
              <Button key="calibrate" label="Calibrar" onPress={() => calibrate().catch(err => fail($, errText(err)))} />
            </Box>
            <Box>
              <Button key="silence-down" label="-" onPress={() => bumpSilence(-100)} />
              <Text> pausa {silenceMs} ms </Text>
              <Button key="silence-up" label="+" onPress={() => bumpSilence(100)} />
            </Box>
            {s.lastUser !== '' && <Text dimColor>Ultima frase: {s.lastUser}</Text>}
          </Box>
        )}
      </Box>
    )
  })
}
