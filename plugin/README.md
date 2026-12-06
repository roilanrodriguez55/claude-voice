# voice-chat

Mod de Claude Code para conversar por voz en tiempo real. El comando `/voz` activa el micro, transcribe lo que dices y lo envia como prompt; Claude llama a la herramienta `say` (`mcp__voice-chat__say`) con un resumen hablado de 1 o 2 frases, que el motor lee en voz alta sin escribirlo en el chat. `/voz off` apaga. Rutas propias de modelos: `/voz --stt DIR --tts DIR --vad FILE`.

Requiere el motor Rust `claude-voice-engine` (`cd engine && cargo build --release`, o la variable `CLAUDE_VOICE_ENGINE`). Los modelos solo se descargan si pulsas el boton en el panel Voz.
