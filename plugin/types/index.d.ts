export type ModelItem = {
  id: string
  name: string
  path: string | null
  found: boolean
  size_mb: number | null
  url?: string
  source: string | null
}

export type Phase =
  | 'off'
  | 'choose' // models missing, waiting for the person's decision
  | 'downloading'
  | 'loading'
  | 'listening'
  | 'transcribing'
  | 'speaking'

export type VoiceState = {
  phase: Phase
  level: number
  threshold: number
  lastUser: string
  models: ModelItem[]
  dl: { id: string; pct: number; mbps: number; mbDone: number; mbTotal: number } | null
  error: string
}


declare module 'claude-code' {
  interface PluginState {
    'voice-chat': { ui: VoiceState }
  }
}
