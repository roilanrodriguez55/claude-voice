import { expect, test } from 'claude-code/testing'

const BAND = { plugin: 'voice-chat', component: 'AbovePrompt', props: { hasSurvey: false, isCollapsed: false, isWorking: false, maxRows: 5, bodyColumns: 80, scroll: { offset: 0, bodyRows: 5 }, view: {} } } as const

test('the band stays quiet while the voice is off', async $ => {
  const ui = await $.ui.mount({ ...BAND, surface: 'terminal' })

  expect(await ui.find({ type: 'Text', text: /Micro/ })).toBeUndefined()
  await ui.unmount()
})

test('/voz without the engine answers with the build command', async ($, on) => {
  on('command.register', () => ({ value: { command: 'voz' } }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('env.get', () => ({ value: undefined }))
  on('fs.exists', () => ({ value: false }))
  await $.session.start({ cwd: '/', surface: 'terminal', isInteractive: true })

  const r = await $.command.run({ command: 'voz', args: '', origin: { kind: 'composer' }, presentation: { isFullscreen: false, columns: 80 } })

  expect(r.text).toMatch(/cargo build --release/)
})

test('say is registered by /voz, not at session start', async ($, on) => {
  const tools: string[] = []
  on('tool.register', (_, e) => {
    tools.push(e.name)
    return { value: { tool: `mcp__voice-chat__${e.name}` } }
  })
  on('command.register', () => ({ value: { command: 'voz' } }))
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('env.get', () => ({ value: undefined }))
  on('fs.exists', () => ({ value: true }))
  // /voz starts the engine in the background; hold it at the model check so the test can let it settle.
  let reached = () => {}
  const checking = new Promise<void>(r => (reached = r))
  on('process.run', () => {
    reached()
    return new Promise<never>(() => {})
  })
  await $.session.start({ cwd: '/', surface: 'terminal', isInteractive: true })
  expect(tools).toEqual([])

  await $.command.run({ command: 'voz', args: '', origin: { kind: 'composer' }, presentation: { isFullscreen: false, columns: 80 } })

  expect(tools).toEqual(['say'])
  await checking
  await new Promise(r => setTimeout(r, 50))
})
